#![allow(clippy::unwrap_used, clippy::float_cmp, reason = "test fixtures")]

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use locus_bar::model::{MemoryState, NetSpeed};
use locus_bar::providers::stats::{
    CpuReader, NetSpeedReader, default_interface, parse_meminfo, read_memory, read_temperatures,
};

fn write(root: &Path, path: &str, value: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}

#[test]
fn cpu_usage_needs_two_samples() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "stat",
        "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4 5 6 7 8 9 10\n",
    );
    let mut reader = CpuReader::new(root.path());
    assert_eq!(reader.sample().unwrap(), None);
    write(root.path(), "stat", "cpu  150 0 150 1000 200 0 0 0 0 0\n");
    assert_eq!(reader.sample().unwrap(), Some(20.0));
    assert_eq!(reader.sample().unwrap(), None, "no time passed");
}

#[test]
fn cpu_without_its_line_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "stat", "intr 1 2 3\n");
    assert!(CpuReader::new(root.path()).sample().is_err());
    assert!(
        CpuReader::new(&root.path().join("missing"))
            .sample()
            .is_err()
    );
}

#[test]
fn memory_used_is_total_minus_available() {
    let text = "MemTotal:       16000000 kB\nMemFree:         1000000 kB\nMemAvailable:   12000000 kB\nSwapTotal:       4000000 kB\nSwapFree:        3000000 kB\n";
    let state = parse_meminfo(text).unwrap();
    assert_eq!(
        state,
        MemoryState {
            used: 4_000_000 * 1024,
            total: 16_000_000 * 1024,
            swap_used: 1_000_000 * 1024,
            swap_total: 4_000_000 * 1024,
        }
    );
    assert_eq!(state.used_percent(), 25.0);
    assert_eq!(state.swap_percent(), 25.0);

    let no_swap = parse_meminfo("MemTotal: 100 kB\nMemAvailable: 50 kB\n").unwrap();
    assert_eq!(no_swap.swap_percent(), 0.0);
    assert_eq!(parse_meminfo("MemTotal: 100 kB\n"), None);

    let root = tempfile::tempdir().unwrap();
    write(root.path(), "meminfo", text);
    assert_eq!(read_memory(root.path()).unwrap(), state);
    write(root.path(), "meminfo", "nothing\n");
    assert!(read_memory(root.path()).is_err());
}

fn hwmon(root: &Path) {
    write(root, "hwmon2/name", "coretemp\n");
    write(root, "hwmon2/temp1_input", "52400\n");
    write(root, "hwmon2/temp1_label", "Package id 0\n");
    write(root, "hwmon2/temp2_input", "48000\n");
    write(root, "hwmon2/temp2_label", "Core 0\n");
    write(root, "hwmon10/name", "nvme\n");
    write(root, "hwmon10/temp1_input", "40900\n");
    write(root, "hwmon10/temp1_label", "Composite\n");
    write(root, "hwmon1/name", "acpitz\n");
    write(root, "hwmon1/temp1_input", "30000\n");
}

#[test]
fn temperatures_are_picked_by_label_or_chip_in_order() {
    let root = tempfile::tempdir().unwrap();
    hwmon(root.path());
    let read = |wanted: &[&str]| {
        let wanted: Vec<String> = wanted.iter().map(|&w| w.to_owned()).collect();
        read_temperatures(root.path(), &wanted).unwrap()
    };
    assert_eq!(read(&["Package id 0", "Composite"]), Some(vec![52.4, 40.9]));
    assert_eq!(read(&["nvme", "Core 0"]), Some(vec![40.9, 48.0]));
    assert_eq!(read(&["Package id 0", "absent"]), Some(vec![52.4]));
    assert_eq!(read(&["absent"]), None);
    assert_eq!(read(&[]), Some(vec![30.0]), "the first chip by number");
    assert!(read_temperatures(&root.path().join("missing"), &[]).is_err());
}

const ROUTE: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
wlan0\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
tun0\t00000000\t00000000\t0000\t0\t0\t0\t00000000\t0\t0\t0\n";

#[test]
fn default_interface_is_the_up_route_with_the_lowest_metric() {
    assert_eq!(default_interface(ROUTE).as_deref(), Some("eth0"));
    assert_eq!(default_interface("Iface\tDestination\n"), None);
}

fn counters(root: &Path, iface: &str, rx: u64, tx: u64) {
    write(
        root,
        &format!("net/{iface}/statistics/rx_bytes"),
        &format!("{rx}\n"),
    );
    write(
        root,
        &format!("net/{iface}/statistics/tx_bytes"),
        &format!("{tx}\n"),
    );
}

#[test]
fn net_speed_follows_the_default_route() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "proc/net/route", ROUTE);
    counters(root.path(), "eth0", 1000, 500);
    let mut reader = NetSpeedReader::new(root.path().join("proc"), root.path().join("net"), None);
    let start = Instant::now();
    assert_eq!(reader.sample(start).unwrap(), None);
    counters(root.path(), "eth0", 5000, 1500);
    assert_eq!(
        reader.sample(start + Duration::from_secs(2)).unwrap(),
        Some(NetSpeed {
            down: 2000.0,
            up: 500.0
        })
    );
    counters(root.path(), "eth0", 10, 10);
    assert_eq!(
        reader.sample(start + Duration::from_secs(3)).unwrap(),
        None,
        "counters went back"
    );

    write(
        root.path(),
        "proc/net/route",
        &ROUTE.replace("\t100\t", "\t900\t"),
    );
    counters(root.path(), "wlan0", 7000, 7000);
    assert_eq!(
        reader.sample(start + Duration::from_secs(4)).unwrap(),
        None,
        "a new interface starts over"
    );

    write(root.path(), "proc/net/route", "Iface\tDestination\n");
    assert_eq!(reader.sample(start + Duration::from_secs(5)).unwrap(), None);
}

#[test]
fn net_speed_on_a_set_interface() {
    let root = tempfile::tempdir().unwrap();
    counters(root.path(), "wg0", 0, 0);
    let mut reader = NetSpeedReader::new(
        root.path().join("proc"),
        root.path().join("net"),
        Some("wg0".into()),
    );
    let start = Instant::now();
    assert_eq!(reader.sample(start).unwrap(), None);
    counters(root.path(), "wg0", 1024, 0);
    assert_eq!(
        reader.sample(start + Duration::from_secs(1)).unwrap(),
        Some(NetSpeed {
            down: 1024.0,
            up: 0.0
        })
    );
    let mut missing = NetSpeedReader::new(
        root.path().join("proc"),
        root.path().join("net"),
        Some("eth9".into()),
    );
    assert!(missing.sample(start).is_err());
}
