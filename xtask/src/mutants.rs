use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::{cargo_bin, require};

const MUTATED: [&str; 7] = [
    "locus-core",
    "locus-layout",
    "locus-rules",
    "locus-anim",
    "locus-wm",
    "locus-ipc",
    "locus-config",
];

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

// Peak memory.peak of one worker over a locus-wm sample (2026-10-31:
// 2.56 GiB, the largest crate) plus 25%.
const WORKER_MEMORY: u64 = 3200 * MIB;
// One worker's copy of the tree plus its target dir after building every
// mutated crate's tests (2026-10-31: 1.2 GiB), plus 25%.
const WORKER_DISK: u64 = 1600 * MIB;
const DISK_RESERVE: u64 = 2 * GIB;
const DISK_FLOOR: u64 = GIB;
const MAX_JOBS: usize = 8;
const CPUS_PER_JOB: usize = 4;

const NO_LIMIT_FLAG: &str = "--no-memory-limit";
const CGROUP: &str = "/sys/fs/cgroup";

pub(crate) fn run(extra: &[String]) -> Result<()> {
    require("mutants", "cargo-mutants")?;
    let (extra, no_limit) = strip_flag(extra, NO_LIMIT_FLAG);
    let limit = read(&format!("{CGROUP}/memory.max")).and_then(|s| memory_limit(&s));
    let memory = match (limit, no_limit) {
        (Some(limit), _) => limit,
        (None, true) => read("/proc/meminfo")
            .and_then(|s| mem_total(&s))
            .context("reading MemTotal from /proc/meminfo")?,
        (None, false) => bail!(
            "cargo xtask mutants runs only with a memory limit: run it with make mutants, \
             or pass {NO_LIMIT_FLAG}"
        ),
    };
    let tmp = env::temp_dir();
    let free = free_space(&tmp)?;
    let cpus = thread::available_parallelism().map_or(1, usize::from);
    let jobs = match user_jobs(&extra) {
        Some(jobs) => jobs,
        None => auto_jobs(cpus, memory, free),
    };
    if !lists_only(&extra) {
        check_disk(jobs, free, &tmp)?;
    }
    let threads = (cpus / jobs).max(1);
    match limit {
        Some(limit) => println!("memory limit {}", gib(limit)),
        None => println!("no memory limit; {} of memory", gib(memory)),
    }
    println!(
        "{} free in {}; jobs: {jobs}, test threads per job: {threads}",
        gib(free),
        tmp.display()
    );

    let mut args: Vec<String> = vec!["mutants".into()];
    for package in MUTATED {
        args.extend(["-p".into(), package.into()]);
    }
    if user_jobs(&extra).is_none() {
        args.extend(["--jobs".into(), jobs.to_string()]);
    }
    args.extend(extra);
    println!("$ cargo {}", args.join(" "));
    // Parallel workers sharing one target dir test each other's builds:
    // each copy of the tree needs its own.
    let mut child = Command::new(cargo_bin())
        .args(&args)
        .env_remove("CARGO_TARGET_DIR")
        .env("NEXTEST_PROFILE", "mutants")
        .env("NEXTEST_TEST_THREADS", threads.to_string())
        .spawn()
        .context("spawning cargo mutants")?;
    let done = Arc::new(AtomicBool::new(false));
    let watch = watch_disk(child.id(), tmp, Arc::clone(&done));
    let status = child.wait().context("waiting for cargo mutants")?;
    done.store(true, Ordering::Relaxed);
    let low_disk = watch.join().unwrap_or(false);

    let kills = read(&format!("{CGROUP}/memory.events")).map_or(0, |s| oom_kills(&s));
    if kills > 0 {
        println!(
            "the memory limit killed {kills} processes; their mutants show as caught or unviable"
        );
    }
    if low_disk {
        bail!(
            "stopped: less than {} free for the mutants' copies; mutants.out/ keeps the \
             mutants tested so far",
            gib(DISK_FLOOR)
        );
    }
    match status.code() {
        Some(0) => Ok(()),
        Some(2) => bail!("some mutants were missed; see mutants.out/missed.txt"),
        Some(3) => bail!("some mutants timed out; see mutants.out/timeout.txt"),
        Some(4) => bail!("the tests fail without mutations; see mutants.out/log/baseline.log"),
        _ => bail!("cargo {} failed ({status})", args.join(" ")),
    }
}

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn gib(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss, reason = "display only")]
    let value = bytes as f64 / GIB as f64;
    format!("{value:.1} GiB")
}

fn strip_flag(args: &[String], flag: &str) -> (Vec<String>, bool) {
    let kept: Vec<String> = args.iter().filter(|a| *a != flag).cloned().collect();
    let found = kept.len() != args.len();
    (kept, found)
}

fn lists_only(args: &[String]) -> bool {
    args.iter().any(|a| a == "--list" || a == "--list-files")
}

fn user_jobs(args: &[String]) -> Option<usize> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let value = if arg == "--jobs" || arg == "-j" {
            iter.next().map(String::as_str)
        } else if let Some(v) = arg.strip_prefix("--jobs=") {
            Some(v)
        } else if let Some(v) = arg.strip_prefix("-j").filter(|v| !v.is_empty()) {
            Some(v)
        } else {
            continue;
        };
        return Some(value.and_then(|v| v.parse().ok()).unwrap_or(1).max(1));
    }
    None
}

fn memory_limit(memory_max: &str) -> Option<u64> {
    memory_max.trim().parse().ok().filter(|&n| n > 0)
}

fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let kib = line.strip_prefix("MemTotal:")?.trim().strip_suffix("kB")?;
        kib.trim().parse::<u64>().ok().map(|k| k * 1024)
    })
}

fn oom_kills(memory_events: &str) -> u64 {
    memory_events
        .lines()
        .find_map(|line| line.strip_prefix("oom_kill ")?.trim().parse().ok())
        .unwrap_or(0)
}

fn auto_jobs(cpus: usize, memory: u64, free: u64) -> usize {
    let by_memory = usize::try_from(memory / WORKER_MEMORY).unwrap_or(usize::MAX);
    let by_disk =
        usize::try_from(free.saturating_sub(DISK_RESERVE) / WORKER_DISK).unwrap_or(usize::MAX);
    (cpus / CPUS_PER_JOB)
        .min(by_memory)
        .min(by_disk)
        .clamp(1, MAX_JOBS)
}

fn disk_needed(jobs: usize) -> u64 {
    WORKER_DISK * jobs as u64 + DISK_RESERVE
}

fn check_disk(jobs: usize, free: u64, tmp: &Path) -> Result<()> {
    let needed = disk_needed(jobs);
    if free < needed {
        bail!(
            "{jobs} {} {} free in {} ({} per job and {} to spare), {} is free",
            if jobs == 1 { "job needs" } else { "jobs need" },
            gib(needed),
            tmp.display(),
            gib(WORKER_DISK),
            gib(DISK_RESERVE),
            gib(free)
        );
    }
    Ok(())
}

fn free_space(dir: &Path) -> Result<u64> {
    let out = Command::new("df")
        .args(["-Pk", "--"])
        .arg(dir)
        .output()
        .context("spawning df")?;
    if !out.status.success() {
        bail!("df {} failed ({})", dir.display(), out.status);
    }
    df_available(&String::from_utf8_lossy(&out.stdout))
        .with_context(|| format!("reading free space of {} from df", dir.display()))
}

fn df_available(df: &str) -> Option<u64> {
    let fields: Vec<&str> = df.lines().nth(1)?.split_whitespace().collect();
    fields.get(3)?.parse::<u64>().ok().map(|k| k * 1024)
}

// cargo-mutants stops its workers and keeps mutants.out/ on SIGINT; std
// can only send SIGKILL, which would leave the workers running.
fn watch_disk(
    pid: u32,
    dir: std::path::PathBuf,
    done: Arc<AtomicBool>,
) -> thread::JoinHandle<bool> {
    thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            if free_space(&dir).is_ok_and(|free| free < DISK_FLOOR) {
                let _ = Command::new("kill")
                    .args(["-INT", &pid.to_string()])
                    .status();
                return true;
            }
            thread::sleep(Duration::from_secs(5));
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn memory_limit_reads_memory_max() {
        assert_eq!(memory_limit("max"), None);
        assert_eq!(memory_limit("max\n"), None);
        assert_eq!(memory_limit(""), None);
        assert_eq!(memory_limit("0\n"), None);
        assert_eq!(memory_limit("26775961600\n"), Some(26_775_961_600));
    }

    #[test]
    fn mem_total_reads_meminfo() {
        let meminfo = "MemTotal:       32686700 kB\nMemFree:        16000000 kB\n";
        assert_eq!(mem_total(meminfo), Some(32_686_700 * 1024));
        assert_eq!(mem_total("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn oom_kills_reads_memory_events() {
        let events = "low 0\nhigh 0\nmax 12\noom 3\noom_kill 3\noom_group_kill 0\n";
        assert_eq!(oom_kills(events), 3);
        assert_eq!(oom_kills("low 0\noom 0\noom_kill 0\n"), 0);
        assert_eq!(oom_kills("low 0\noom 0\n"), 0);
    }

    #[test]
    fn df_available_reads_the_fourth_column() {
        let df = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                  overlay 102400000 97000000 5242880 95% /\n";
        assert_eq!(df_available(df), Some(5 * GIB));
        assert_eq!(df_available("Filesystem\n"), None);
    }

    #[test]
    fn auto_jobs_takes_the_smallest_bound() {
        let plenty = 100 * GIB;
        assert_eq!(auto_jobs(20, 25 * GIB, plenty), 5);
        assert_eq!(auto_jobs(2, 25 * GIB, plenty), 1);
        assert_eq!(auto_jobs(20, GIB, plenty), 1);
        assert_eq!(auto_jobs(20, 2 * WORKER_MEMORY, plenty), 2);
        assert_eq!(auto_jobs(64, 1024 * GIB, plenty), MAX_JOBS);
        assert_eq!(auto_jobs(20, 25 * GIB, DISK_RESERVE + 2 * WORKER_DISK), 2);
        assert_eq!(auto_jobs(20, 25 * GIB, GIB), 1);
    }

    #[test]
    fn check_disk_needs_room_for_every_job() {
        let tmp = Path::new("/tmp");
        assert!(check_disk(2, disk_needed(2), tmp).is_ok());
        assert!(check_disk(2, disk_needed(2) - 1, tmp).is_err());
        assert!(check_disk(1, disk_needed(1) - 1, tmp).is_err());
    }

    #[test]
    fn strip_flag_keeps_other_args_in_order() {
        let (kept, found) = strip_flag(
            &strings(&["--file", "a", "--no-memory-limit", "--list"]),
            NO_LIMIT_FLAG,
        );
        assert_eq!(kept, strings(&["--file", "a", "--list"]));
        assert!(found);
        let (kept, found) = strip_flag(&strings(&["--list"]), NO_LIMIT_FLAG);
        assert_eq!(kept, strings(&["--list"]));
        assert!(!found);
    }

    #[test]
    fn listing_copies_nothing() {
        assert!(lists_only(&strings(&["--file", "x", "--list"])));
        assert!(lists_only(&strings(&["--list-files"])));
        assert!(!lists_only(&strings(&["--file", "x"])));
    }

    #[test]
    fn user_jobs_reads_every_spelling() {
        assert_eq!(user_jobs(&strings(&["--jobs", "2"])), Some(2));
        assert_eq!(user_jobs(&strings(&["--jobs=3"])), Some(3));
        assert_eq!(user_jobs(&strings(&["-j", "4"])), Some(4));
        assert_eq!(user_jobs(&strings(&["-j2"])), Some(2));
        assert_eq!(user_jobs(&strings(&["--file", "x", "--list"])), None);
        assert_eq!(user_jobs(&strings(&["--jobs", "0"])), Some(1));
    }
}
