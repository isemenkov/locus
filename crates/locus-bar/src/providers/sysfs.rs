//! Batteries from `/sys/class/power_supply`, re-read on a timer and on
//! the kernel's `power_supply` uevents.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction};
use rustix::net::netlink::{self, SocketAddrNetlink};
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use tracing::{debug, info};

use crate::BarError;
use crate::model::{BatteryState, BatteryStatus, SystemUpdate};

pub const ROOT: &str = "/sys/class/power_supply";

/// Many batteries send no uevent when only their charge moves.
pub const PERIOD: Duration = Duration::from_secs(30);

/// One battery's numbers in µWh and µW.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    now: f64,
    full: f64,
    /// Draw or charge rate; `0` when unknown.
    rate: f64,
    status: BatteryStatus,
}

fn read_value(dir: &Path, name: &str) -> io::Result<String> {
    Ok(std::fs::read_to_string(dir.join(name))?.trim().to_owned())
}

fn read_number(dir: &Path, name: &str) -> Option<f64> {
    read_value(dir, name).ok()?.parse::<f64>().ok()
}

fn status(text: &str) -> BatteryStatus {
    match text {
        "Charging" => BatteryStatus::Charging,
        "Discharging" => BatteryStatus::Discharging,
        "Full" => BatteryStatus::Full,
        "Not charging" => BatteryStatus::NotCharging,
        _ => BatteryStatus::Unknown,
    }
}

fn reading(dir: &Path) -> io::Result<Reading> {
    let status = status(&read_value(dir, "status")?);
    let energy = || {
        Some((
            read_number(dir, "energy_now")?,
            read_number(dir, "energy_full")?,
            read_number(dir, "power_now").unwrap_or(0.0),
        ))
    };
    let charge = || {
        let volts = read_number(dir, "voltage_now")? / 1e6;
        Some((
            read_number(dir, "charge_now")? * volts,
            read_number(dir, "charge_full")? * volts,
            read_number(dir, "current_now").unwrap_or(0.0) * volts,
        ))
    };
    let capacity = || Some((read_number(dir, "capacity")?, 100.0, 0.0));
    let (now, full, rate) = energy()
        .or_else(charge)
        .or_else(capacity)
        .ok_or_else(|| io::Error::other(format!("{} reports no charge", dir.display())))?;
    Ok(Reading {
        now,
        full,
        rate: rate.abs(),
        status,
    })
}

/// The battery to show: `device` alone, else every system battery
/// (`type = Battery`, `scope` not `Device`) combined by energy. `None`
/// without a battery.
///
/// # Errors
///
/// When the directory or a battery's `status` or charge cannot be read.
pub fn read(root: &Path, device: Option<&str>) -> io::Result<Option<BatteryState>> {
    let mut names: Vec<String> = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut readings = Vec::new();
    let mut mains = false;
    for name in names {
        let dir = root.join(&name);
        let kind = read_value(&dir, "type").unwrap_or_default();
        if kind == "Mains" {
            mains |= read_value(&dir, "online").is_ok_and(|v| v == "1");
            continue;
        }
        if kind != "Battery" || device.is_some_and(|d| d != name) {
            continue;
        }
        if device.is_none() && read_value(&dir, "scope").is_ok_and(|s| s == "Device") {
            continue;
        }
        readings.push(reading(&dir)?);
    }
    Ok(combine(&readings, mains))
}

fn combine(readings: &[Reading], mains: bool) -> Option<BatteryState> {
    if readings.is_empty() {
        return None;
    }
    let now: f64 = readings.iter().map(|r| r.now).sum();
    let full: f64 = readings.iter().map(|r| r.full).sum();
    let rate: f64 = readings.iter().map(|r| r.rate).sum();
    let any = |status| readings.iter().any(|r| r.status == status);
    let mut status = if any(BatteryStatus::Charging) {
        BatteryStatus::Charging
    } else if any(BatteryStatus::Discharging) {
        BatteryStatus::Discharging
    } else if readings.iter().all(|r| r.status == BatteryStatus::Full) {
        BatteryStatus::Full
    } else if any(BatteryStatus::NotCharging) {
        BatteryStatus::NotCharging
    } else {
        BatteryStatus::Unknown
    };
    if status == BatteryStatus::Unknown && mains {
        status = BatteryStatus::NotCharging;
    }
    let percent = if full > 0.0 {
        (now / full * 100.0).round().clamp(0.0, 100.0)
    } else {
        0.0
    };
    let hours = match status {
        BatteryStatus::Discharging if rate > 0.0 => Some(now / rate),
        BatteryStatus::Charging if rate > 0.0 => Some((full - now).max(0.0) / rate),
        _ => None,
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=100, and minutes of battery life"
    )]
    let state = BatteryState {
        percent: percent as u8,
        status,
        minutes: hours
            .filter(|h| h.is_finite())
            .map(|h| (h * 60.0).round().clamp(0.0, f64::from(u32::MAX)) as u32),
    };
    Some(state)
}

/// Reads the battery, keeping the last good value when a read fails.
#[derive(Debug)]
pub struct BatteryReader {
    root: PathBuf,
    device: Option<String>,
    last: Option<BatteryState>,
}

impl BatteryReader {
    #[must_use]
    pub fn new(root: PathBuf, device: Option<String>) -> Self {
        Self {
            root,
            device,
            last: None,
        }
    }

    pub fn refresh(&mut self) -> Option<BatteryState> {
        match read(&self.root, self.device.as_deref()) {
            Ok(state) => self.last = state,
            Err(err) => {
                debug!(%err, root = %self.root.display(), "battery read; keeping the last value");
            }
        }
        self.last
    }
}

/// Whether a `NETLINK_KOBJECT_UEVENT` datagram is about a power supply.
#[must_use]
pub fn is_power_supply_event(datagram: &[u8]) -> bool {
    datagram
        .split(|&b| b == 0)
        .any(|field| field == b"SUBSYSTEM=power_supply")
}

/// The kernel's uevent multicast group.
const KERNEL_GROUP: u32 = 1;

fn uevent_socket() -> io::Result<OwnedFd> {
    let fd = rustix::net::socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        Some(netlink::KOBJECT_UEVENT),
    )?;
    rustix::net::bind(&fd, &SocketAddrNetlink::new(0, KERNEL_GROUP))?;
    Ok(fd)
}

/// Applies battery widget `index`'s state every [`PERIOD`] and after each
/// power-supply uevent. Without a uevent socket only the timer runs.
///
/// # Errors
///
/// When the timer cannot be registered.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    reader: BatteryReader,
    index: usize,
    apply: fn(&mut D, SystemUpdate),
) -> Result<Option<BatteryState>, BarError> {
    let reader = std::rc::Rc::new(std::cell::RefCell::new(reader));
    let first = reader.borrow_mut().refresh();
    let timer_reader = reader.clone();
    handle
        .insert_source(Timer::from_duration(PERIOD), move |_, (), data| {
            let state = timer_reader.borrow_mut().refresh();
            apply(data, SystemUpdate::Battery(index, state));
            TimeoutAction::ToDuration(PERIOD)
        })
        .map_err(|err| BarError::io("battery timer", io::Error::other(err.to_string())))?;
    let socket = match uevent_socket() {
        Ok(socket) => socket,
        Err(err) => {
            info!(%err, "no uevent socket; the battery is read every 30 s only");
            return Ok(first);
        }
    };
    let source = Generic::new(socket, Interest::READ, Mode::Level);
    let inserted = handle.insert_source(source, move |_, socket, data| {
        let mut buffer = [0u8; 8192];
        let mut relevant = false;
        loop {
            match rustix::net::recv(socket.as_fd(), &mut buffer, rustix::net::RecvFlags::empty()) {
                Ok((n, _)) => relevant |= is_power_supply_event(&buffer[..n.min(buffer.len())]),
                Err(rustix::io::Errno::AGAIN) => break,
                Err(rustix::io::Errno::INTR) => {}
                Err(err) => {
                    debug!(%err, "uevent socket");
                    break;
                }
            }
        }
        if relevant {
            let state = reader.borrow_mut().refresh();
            apply(data, SystemUpdate::Battery(index, state));
        }
        Ok(PostAction::Continue)
    });
    if let Err(err) = inserted {
        info!(%err, "uevent socket not watched; the battery is read every 30 s only");
    }
    Ok(first)
}
