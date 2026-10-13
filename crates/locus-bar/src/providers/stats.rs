//! CPU, memory, temperatures and network speed, read from `/proc` and
//! `/sys` on a timer per widget kind.
//!
//! The readers take their roots as paths, so tests point them at a
//! temporary directory. A failed read keeps the last value shown.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use calloop::LoopHandle;
use calloop::timer::{TimeoutAction, Timer};
use tracing::debug;

use crate::BarError;
use crate::model::{MemoryState, NetSpeed, SystemUpdate};

pub const PROC: &str = "/proc";
pub const HWMON: &str = "/sys/class/hwmon";
pub const NET: &str = "/sys/class/net";

/// Busy and total jiffies of every CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuTimes {
    busy: u64,
    total: u64,
}

/// The aggregate `cpu` line of `/proc/stat`: idle and iowait count as
/// idle; guest time is already inside user time.
fn cpu_times(stat: &str) -> Option<CpuTimes> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let idle = fields.get(3)? + fields.get(4).unwrap_or(&0);
    let total: u64 = fields.iter().sum();
    Some(CpuTimes {
        busy: total.saturating_sub(idle),
        total,
    })
}

/// Percent busy between two `/proc/stat` samples.
#[derive(Debug)]
pub struct CpuReader {
    stat: PathBuf,
    last: Option<CpuTimes>,
}

impl CpuReader {
    #[must_use]
    pub fn new(proc: &Path) -> Self {
        Self {
            stat: proc.join("stat"),
            last: None,
        }
    }

    /// `None` on the first sample, and when no time passed.
    ///
    /// # Errors
    ///
    /// When `/proc/stat` cannot be read or has no `cpu` line.
    pub fn sample(&mut self) -> io::Result<Option<f64>> {
        let text = std::fs::read_to_string(&self.stat)?;
        let now = cpu_times(&text)
            .ok_or_else(|| io::Error::other(format!("{} has no cpu line", self.stat.display())))?;
        let usage = self.last.and_then(|last| {
            let total = now.total.checked_sub(last.total)?;
            let busy = now.busy.checked_sub(last.busy)?;
            #[expect(clippy::cast_precision_loss, reason = "a percentage")]
            let usage = (total > 0).then(|| (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0));
            usage
        });
        self.last = Some(now);
        Ok(usage)
    }
}

/// Memory and swap from `/proc/meminfo`; used is total minus available.
#[must_use]
pub fn parse_meminfo(text: &str) -> Option<MemoryState> {
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(name)?.strip_prefix(':')?;
            let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
            Some(kib * 1024)
        })
    };
    let total = field("MemTotal")?;
    let available = field("MemAvailable")?;
    let swap_total = field("SwapTotal").unwrap_or(0);
    let swap_free = field("SwapFree").unwrap_or(swap_total);
    Some(MemoryState {
        used: total.saturating_sub(available),
        total,
        swap_used: swap_total.saturating_sub(swap_free),
        swap_total,
    })
}

/// # Errors
///
/// When `/proc/meminfo` cannot be read or lacks its totals.
pub fn read_memory(proc: &Path) -> io::Result<MemoryState> {
    let path = proc.join("meminfo");
    let text = std::fs::read_to_string(&path)?;
    parse_meminfo(&text)
        .ok_or_else(|| io::Error::other(format!("{} lacks MemTotal", path.display())))
}

/// One `temp*_input` of a hwmon chip.
#[derive(Clone, Debug, PartialEq)]
struct Sensor {
    chip: String,
    label: Option<String>,
    celsius: f64,
}

/// The number after `prefix`, for ordering `hwmon10` after `hwmon2`.
fn index(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn sorted_entries(dir: &Path, prefix: &str) -> io::Result<Vec<(u32, String)>> {
    let mut names: Vec<(u32, String)> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter_map(|name| Some((index(&name, prefix)?, name)))
        .collect();
    names.sort();
    Ok(names)
}

fn read_trimmed(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.trim().to_owned())
}

/// Every readable sensor, by chip number then sensor number.
fn sensors(root: &Path) -> io::Result<Vec<Sensor>> {
    let mut found = Vec::new();
    for (_, chip_dir) in sorted_entries(root, "hwmon")? {
        let dir = root.join(chip_dir);
        let chip = read_trimmed(&dir.join("name")).unwrap_or_default();
        let Ok(files) = sorted_entries(&dir, "temp") else {
            continue;
        };
        for (n, file) in files {
            if !file.ends_with("_input") {
                continue;
            }
            let Some(millis) = read_trimmed(&dir.join(&file)).and_then(|v| v.parse::<f64>().ok())
            else {
                continue;
            };
            found.push(Sensor {
                chip: chip.clone(),
                label: read_trimmed(&dir.join(format!("temp{n}_label"))),
                celsius: millis / 1000.0,
            });
        }
    }
    Ok(found)
}

/// °C of each sensor `wanted` names by label or chip name, in that
/// order; with `wanted` empty, the first sensor. `None` when none
/// matches.
///
/// # Errors
///
/// When `root` cannot be listed.
pub fn read_temperatures(root: &Path, wanted: &[String]) -> io::Result<Option<Vec<f64>>> {
    let all = sensors(root)?;
    let picked: Vec<f64> = if wanted.is_empty() {
        all.first().map(|s| s.celsius).into_iter().collect()
    } else {
        wanted
            .iter()
            .filter_map(|name| {
                all.iter()
                    .find(|s| s.label.as_deref() == Some(name.as_str()) || s.chip == *name)
                    .map(|s| s.celsius)
            })
            .collect()
    };
    Ok((!picked.is_empty()).then_some(picked))
}

/// `RTF_UP`.
const ROUTE_UP: u32 = 0x1;

/// The interface of the up default route with the lowest metric, from
/// `/proc/net/route`.
#[must_use]
pub fn default_interface(route: &str) -> Option<String> {
    route
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (iface, destination, flags, metric) = (
                fields.first()?,
                fields.get(1)?,
                fields.get(3)?,
                fields.get(6)?,
            );
            let flags = u32::from_str_radix(flags, 16).ok()?;
            let up = *destination == "00000000" && flags & ROUTE_UP != 0;
            up.then(|| Some((metric.parse::<u32>().ok()?, (*iface).to_owned())))
                .flatten()
        })
        .min()
        .map(|(_, iface)| iface)
}

#[derive(Clone, Debug)]
struct Counters {
    interface: String,
    rx: u64,
    tx: u64,
    at: Instant,
}

/// Bytes per second through the configured or default-route interface.
#[derive(Debug)]
pub struct NetSpeedReader {
    proc: PathBuf,
    net: PathBuf,
    interface: Option<String>,
    last: Option<Counters>,
}

impl NetSpeedReader {
    #[must_use]
    pub fn new(proc: PathBuf, net: PathBuf, interface: Option<String>) -> Self {
        Self {
            proc,
            net,
            interface,
            last: None,
        }
    }

    fn counter(&self, interface: &str, name: &str) -> io::Result<u64> {
        let path = self.net.join(interface).join("statistics").join(name);
        read_trimmed(&path)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| io::Error::other(format!("{} unreadable", path.display())))
    }

    /// `None` without an interface, on the first sample of one, and after
    /// its counters went back.
    ///
    /// # Errors
    ///
    /// When the interface's counters cannot be read.
    pub fn sample(&mut self, now: Instant) -> io::Result<Option<NetSpeed>> {
        let interface = match &self.interface {
            Some(name) => Some(name.clone()),
            None => std::fs::read_to_string(self.proc.join("net/route"))
                .ok()
                .and_then(|route| default_interface(&route)),
        };
        let Some(interface) = interface else {
            self.last = None;
            return Ok(None);
        };
        let counters = Counters {
            rx: self.counter(&interface, "rx_bytes")?,
            tx: self.counter(&interface, "tx_bytes")?,
            interface,
            at: now,
        };
        let speed = self.last.as_ref().and_then(|last| {
            if last.interface != counters.interface {
                return None;
            }
            let seconds = counters.at.checked_duration_since(last.at)?.as_secs_f64();
            let rx = counters.rx.checked_sub(last.rx)?;
            let tx = counters.tx.checked_sub(last.tx)?;
            #[expect(clippy::cast_precision_loss, reason = "bytes per second")]
            let speed = (seconds > 0.0).then(|| NetSpeed {
                down: rx as f64 / seconds,
                up: tx as f64 / seconds,
            });
            speed
        });
        self.last = Some(counters);
        Ok(speed)
    }
}

/// Applies `sample` every `interval`; a failed sample keeps the last
/// value. Returns the first sample's update, or `None` when it failed.
///
/// # Errors
///
/// When the timer cannot be registered.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    what: &'static str,
    interval: Duration,
    mut sample: impl FnMut() -> io::Result<SystemUpdate> + 'static,
    apply: fn(&mut D, SystemUpdate),
) -> Result<Option<SystemUpdate>, BarError> {
    let first = sample()
        .inspect_err(|err| debug!(%err, what, "first sample failed"))
        .ok();
    handle
        .insert_source(Timer::from_duration(interval), move |_, (), data| {
            match sample() {
                Ok(update) => apply(data, update),
                Err(err) => debug!(%err, what, "sample failed; keeping the last value"),
            }
            TimeoutAction::ToDuration(interval)
        })
        .map_err(|err| BarError::io(format!("{what} timer"), io::Error::other(err.to_string())))?;
    Ok(first)
}
