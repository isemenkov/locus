#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::fs;
use std::path::Path;

use locus_bar::model::{BatteryState, BatteryStatus};
use locus_bar::providers::sysfs::{BatteryReader, is_power_supply_event, read};

fn supply(root: &Path, name: &str, files: &[(&str, &str)]) {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    for (file, value) in files {
        fs::write(dir.join(file), format!("{value}\n")).unwrap();
    }
}

fn battery(percent: u8, status: BatteryStatus, minutes: Option<u32>) -> BatteryState {
    BatteryState {
        percent,
        status,
        minutes,
    }
}

#[test]
fn discharging_by_energy() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("energy_now", "30000000"),
            ("energy_full", "50000000"),
            ("power_now", "10000000"),
        ],
    );
    supply(root.path(), "AC", &[("type", "Mains"), ("online", "0")]);
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(60, BatteryStatus::Discharging, Some(180)))
    );
}

#[test]
fn charging_by_charge_and_voltage() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Charging"),
            ("charge_now", "2000000"),
            ("charge_full", "4000000"),
            ("current_now", "1000000"),
            ("voltage_now", "12000000"),
        ],
    );
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(50, BatteryStatus::Charging, Some(120)))
    );
}

#[test]
fn full_and_no_rate() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Full"),
            ("energy_now", "50000000"),
            ("energy_full", "50000000"),
            ("power_now", "0"),
        ],
    );
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(100, BatteryStatus::Full, None))
    );
    supply(root.path(), "BAT0", &[("status", "Discharging")]);
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(100, BatteryStatus::Discharging, None)),
        "power_now = 0 gives no time"
    );
}

#[test]
fn two_batteries_combine_by_energy_and_device_selects() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("energy_now", "10000000"),
            ("energy_full", "20000000"),
            ("power_now", "5000000"),
        ],
    );
    supply(
        root.path(),
        "BAT1",
        &[
            ("type", "Battery"),
            ("status", "Unknown"),
            ("energy_now", "60000000"),
            ("energy_full", "80000000"),
            ("power_now", "0"),
        ],
    );
    supply(
        root.path(),
        "hidpp_battery_0",
        &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
            ("capacity", "5"),
        ],
    );
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(70, BatteryStatus::Discharging, Some(840)))
    );
    assert_eq!(
        read(root.path(), Some("BAT1")).unwrap(),
        Some(battery(75, BatteryStatus::Unknown, None))
    );
    assert_eq!(read(root.path(), Some("BAT9")).unwrap(), None);
}

#[test]
fn capacity_only_and_mains() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Unknown"),
            ("capacity", "42"),
        ],
    );
    supply(root.path(), "AC", &[("type", "Mains"), ("online", "1")]);
    assert_eq!(
        read(root.path(), None).unwrap(),
        Some(battery(42, BatteryStatus::NotCharging, None))
    );
}

#[test]
fn no_battery_is_hidden() {
    let root = tempfile::tempdir().unwrap();
    supply(root.path(), "AC", &[("type", "Mains"), ("online", "1")]);
    supply(
        root.path(),
        "mouse",
        &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
            ("capacity", "5"),
        ],
    );
    assert_eq!(read(root.path(), None).unwrap(), None);
}

#[test]
fn an_unreadable_battery_keeps_the_last_value() {
    let root = tempfile::tempdir().unwrap();
    supply(
        root.path(),
        "BAT0",
        &[
            ("type", "Battery"),
            ("status", "Discharging"),
            ("capacity", "42"),
        ],
    );
    let mut reader = BatteryReader::new(root.path().to_path_buf(), None);
    let first = reader.refresh();
    assert_eq!(first, Some(battery(42, BatteryStatus::Discharging, None)));
    fs::remove_file(root.path().join("BAT0/capacity")).unwrap();
    assert!(read(root.path(), None).is_err());
    assert_eq!(reader.refresh(), first);
    let gone = BatteryReader::new(root.path().join("missing"), None).refresh();
    assert_eq!(gone, None);
}

#[test]
fn uevents_are_filtered_by_subsystem() {
    let power = b"change@/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0\0ACTION=change\0DEVPATH=/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0\0SUBSYSTEM=power_supply\0POWER_SUPPLY_NAME=BAT0\0SEQNUM=4242\0";
    let usb = b"add@/devices/pci0000:00/usb1/1-1\0ACTION=add\0DEVPATH=/devices/pci0000:00/usb1/1-1\0SUBSYSTEM=usb\0SEQNUM=4243\0";
    let tricky = b"change@/x\0ACTION=change\0SUBSYSTEM=power_supply_extra\0DEVPATH=/power_supply\0";
    assert!(is_power_supply_event(power));
    assert!(!is_power_supply_event(usb));
    assert!(!is_power_supply_event(tricky));
    assert!(!is_power_supply_event(b""));
}
