use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::{cargo_bin, require};

pub(crate) const MUTATED: [&str; 7] = [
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
const CHANGED_FLAG: &str = "--changed-since";
const CGROUP: &str = "/sys/fs/cgroup";
const TESTING_MD: &str = "docs/architecture/testing.md";
const DUE_DAYS: i64 = 14;
/// Exit code of `mutants-due` when no run is due.
const NOT_DUE: i32 = 2;

pub(crate) fn run(extra: &[String]) -> Result<()> {
    require("mutants", "cargo-mutants")?;
    let (extra, no_limit) = strip_flag(extra, NO_LIMIT_FLAG);
    let (extra, since) = strip_value(&extra, CHANGED_FLAG)?;
    let packages = match since {
        None => MUTATED.to_vec(),
        Some(rev) => {
            let (rev, changed) = changed_since(&rev)?;
            if changed.is_empty() {
                println!("no pure crate changed since {rev}; nothing to mutate");
                return Ok(());
            }
            println!("changed since {rev}: {}", changed.join(", "));
            changed
        }
    };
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
    for package in packages {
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

/// `mutants-due`: a run is due when the last one is [`DUE_DAYS`] or more
/// days old and a pure crate changed since its commit. Exits 0 when due,
/// [`NOT_DUE`] when not.
pub(crate) fn run_due(args: &[String]) -> Result<()> {
    if let Some(arg) = args.first() {
        bail!("usage: cargo xtask mutants-due (not {arg})");
    }
    let text = fs::read_to_string(TESTING_MD).with_context(|| format!("reading {TESTING_MD}"))?;
    let last = last_run(&text)
        .with_context(|| format!("{TESTING_MD} has no `Last run: YYYY-MM-DD (<commit>)` line"))?;
    let ran = days_from_date(&last.date)
        .with_context(|| format!("`{}` in {TESTING_MD} is not a date", last.date))?;
    let age = today() - ran;
    let changed = match &last.commit {
        Some(commit) => changed_crates(&changed_paths(commit)?),
        None => MUTATED.to_vec(),
    };
    let verdict = due(age, &last, &changed);
    println!("last run: {} ({age} days ago)", last.describe());
    println!("changed crates: {}", list_or_none(&changed));
    println!("{}", verdict.reason);
    if verdict.due {
        Ok(())
    } else {
        std::process::exit(NOT_DUE)
    }
}

/// `mutants-summary [dir]`: missed, timed out, caught and unviable
/// mutants per crate from `mutants.out/`, as Markdown.
pub(crate) fn run_summary(args: &[String]) -> Result<()> {
    let dir = match args {
        [] => Path::new("mutants.out"),
        [dir] => Path::new(dir.as_str()),
        _ => bail!("usage: cargo xtask mutants-summary [mutants.out]"),
    };
    let outcome = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
    print!(
        "{}",
        summary(
            &outcome("missed.txt"),
            &outcome("timeout.txt"),
            &outcome("caught.txt"),
            &outcome("unviable.txt"),
        )
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct LastRun {
    date: String,
    commit: Option<String>,
}

impl LastRun {
    fn describe(&self) -> String {
        match &self.commit {
            Some(commit) => format!("{} at {commit}", self.date),
            None => format!("{}, commit not recorded", self.date),
        }
    }
}

fn last_run(testing_md: &str) -> Option<LastRun> {
    let rest = testing_md
        .lines()
        .find_map(|line| line.trim().strip_prefix("Last run: "))?
        .trim();
    let (date, commit) = match rest.split_once(' ') {
        Some((date, commit)) => (date, Some(commit.trim())),
        None => (rest, None),
    };
    let commit = commit
        .and_then(|c| c.strip_prefix('(')?.strip_suffix(')'))
        .map(str::trim)
        .filter(|c| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_hexdigit()))
        .map(String::from);
    Some(LastRun {
        date: date.to_owned(),
        commit,
    })
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date.
fn days_from_date(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn today() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    i64::try_from(secs / 86_400).unwrap_or(i64::MAX)
}

#[derive(Debug, PartialEq, Eq)]
struct Due {
    due: bool,
    reason: String,
}

fn due(age: i64, last: &LastRun, changed: &[&str]) -> Due {
    let (due, reason) = if age < DUE_DAYS {
        (
            false,
            format!("not due: the last run is {age} days old, under {DUE_DAYS}"),
        )
    } else if changed.is_empty() {
        (
            false,
            "not due: no pure crate changed since the last run".to_owned(),
        )
    } else if last.commit.is_none() {
        (
            true,
            format!(
                "due: the last run is {age} days old and its commit is not recorded, \
                 so every pure crate counts as changed"
            ),
        )
    } else {
        (
            true,
            format!(
                "due: the last run is {age} days old and {} changed since",
                changed.join(", ")
            ),
        )
    };
    Due { due, reason }
}

fn list_or_none(crates: &[&str]) -> String {
    if crates.is_empty() {
        "none".to_owned()
    } else {
        crates.join(", ")
    }
}

/// The pure crates with a file under `crates/<crate>/` among `paths`, in
/// [`MUTATED`] order.
fn changed_crates(paths: &[String]) -> Vec<&'static str> {
    MUTATED
        .into_iter()
        .filter(|krate| {
            let dir = format!("crates/{krate}/");
            paths.iter().any(|path| path.starts_with(&dir))
        })
        .collect()
}

fn changed_paths(rev: &str) -> Result<Vec<String>> {
    let range = format!("{rev}..HEAD");
    let out = Command::new("git")
        .args(["log", "--format=", "--name-only", &range, "--"])
        .output()
        .context("spawning git log")?;
    if !out.status.success() {
        bail!(
            "git log {range} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(String::from)
        .collect())
}

/// The revision and the pure crates changed since it; `last` stands for
/// the last run's commit, and every pure crate when it is not recorded.
fn changed_since(rev: &str) -> Result<(String, Vec<&'static str>)> {
    if rev != "last" {
        return Ok((rev.to_owned(), changed_crates(&changed_paths(rev)?)));
    }
    let text = fs::read_to_string(TESTING_MD).with_context(|| format!("reading {TESTING_MD}"))?;
    let last = last_run(&text).with_context(|| format!("{TESTING_MD} has no `Last run:` line"))?;
    match last.commit {
        Some(commit) => {
            let changed = changed_crates(&changed_paths(&commit)?);
            Ok((format!("the last run ({commit})"), changed))
        }
        None => Ok((
            "the last run (commit not recorded, so all)".to_owned(),
            MUTATED.to_vec(),
        )),
    }
}

/// The crate of a `cargo-mutants` outcome line, `crates/<crate>/src/...`.
fn crate_of(line: &str) -> &str {
    line.strip_prefix("crates/")
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("other")
}

fn summary(missed: &str, timeout: &str, caught: &str, unviable: &str) -> String {
    let lines = |text: &str| -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    };
    let (missed, timeout, caught, unviable) = (
        lines(missed),
        lines(timeout),
        lines(caught),
        lines(unviable),
    );
    let mut crates: Vec<&str> = missed
        .iter()
        .chain(&timeout)
        .chain(&caught)
        .chain(&unviable)
        .map(|l| crate_of(l))
        .collect();
    crates.sort_unstable();
    crates.dedup();
    let count = |set: &[String], krate: &str| set.iter().filter(|l| crate_of(l) == krate).count();
    let mut out = String::from("## Mutants\n\n");
    if crates.is_empty() {
        out.push_str("No mutants were tested.\n");
        return out;
    }
    out.push_str("| Crate | Missed | Timed out | Caught | Unviable |\n|---|---|---|---|---|\n");
    for krate in &crates {
        let _ = writeln!(
            out,
            "| {krate} | {} | {} | {} | {} |",
            count(&missed, krate),
            count(&timeout, krate),
            count(&caught, krate),
            count(&unviable, krate)
        );
    }
    for krate in &crates {
        let found: Vec<&String> = missed.iter().filter(|l| crate_of(l) == *krate).collect();
        if found.is_empty() {
            continue;
        }
        let _ = write!(out, "\n### Missed in {krate}\n\n");
        for line in found {
            let _ = writeln!(out, "- `{line}`");
        }
    }
    out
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

/// Removes `flag <value>` or `flag=<value>` and returns the value.
fn strip_value(args: &[String], flag: &str) -> Result<(Vec<String>, Option<String>)> {
    let mut kept = Vec::new();
    let mut value = None;
    let mut iter = args.iter();
    let prefix = format!("{flag}=");
    while let Some(arg) = iter.next() {
        if arg == flag {
            value = Some(
                iter.next()
                    .with_context(|| format!("{flag} needs a revision"))?
                    .clone(),
            );
        } else if let Some(v) = arg.strip_prefix(&prefix) {
            value = Some(v.to_owned());
        } else {
            kept.push(arg.clone());
        }
    }
    Ok((kept, value))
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
    #![allow(clippy::unwrap_used, reason = "tests")]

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
    fn strip_value_takes_both_spellings() {
        let (kept, value) = strip_value(
            &strings(&["--list", "--changed-since", "abc"]),
            CHANGED_FLAG,
        )
        .unwrap();
        assert_eq!(kept, strings(&["--list"]));
        assert_eq!(value.as_deref(), Some("abc"));
        let (kept, value) = strip_value(&strings(&["--changed-since=last"]), CHANGED_FLAG).unwrap();
        assert_eq!(kept, Vec::<String>::new());
        assert_eq!(value.as_deref(), Some("last"));
        let (_, value) = strip_value(&strings(&["--list"]), CHANGED_FLAG).unwrap();
        assert_eq!(value, None);
        assert!(strip_value(&strings(&["--changed-since"]), CHANGED_FLAG).is_err());
    }

    #[test]
    fn last_run_reads_date_and_commit() {
        let text = "## Mutation testing\n\nLast run: 2026-11-29 (2c4d0b6)\n\nmore\n";
        assert_eq!(
            last_run(text),
            Some(LastRun {
                date: "2026-11-29".into(),
                commit: Some("2c4d0b6".into()),
            })
        );
        assert_eq!(
            last_run("Last run: 2026-10-31\n"),
            Some(LastRun {
                date: "2026-10-31".into(),
                commit: None,
            })
        );
        assert_eq!(
            last_run("Last run: 2026-10-31 (not a commit)\n")
                .unwrap()
                .commit,
            None
        );
        assert_eq!(last_run("no record\n"), None);
    }

    #[test]
    fn days_from_date_counts_from_the_epoch() {
        assert_eq!(days_from_date("1970-01-01"), Some(0));
        assert_eq!(days_from_date("2000-03-01"), Some(11_017));
        assert_eq!(
            days_from_date("2026-11-29").unwrap() - days_from_date("2026-10-31").unwrap(),
            29
        );
        assert_eq!(
            days_from_date("2024-03-01").unwrap() - days_from_date("2024-02-28").unwrap(),
            2
        );
        assert_eq!(days_from_date("2026-13-01"), None);
        assert_eq!(days_from_date("2026-11"), None);
        assert_eq!(days_from_date("2026-11-29-1"), None);
    }

    #[test]
    fn due_needs_age_and_a_changed_crate() {
        let recorded = LastRun {
            date: "2026-11-01".into(),
            commit: Some("abc".into()),
        };
        let unrecorded = LastRun {
            date: "2026-11-01".into(),
            commit: None,
        };
        assert!(due(14, &recorded, &["locus-wm"]).due);
        assert!(!due(13, &recorded, &["locus-wm"]).due);
        assert!(!due(30, &recorded, &[]).due);
        assert!(due(14, &unrecorded, &MUTATED).due);
        assert!(!due(3, &unrecorded, &MUTATED).due);
        assert_eq!(
            due(20, &recorded, &["locus-core", "locus-wm"]).reason,
            "due: the last run is 20 days old and locus-core, locus-wm changed since"
        );
    }

    #[test]
    fn changed_crates_maps_paths_to_pure_crates() {
        let paths = strings(&[
            "crates/locus-wm/src/state.rs",
            "crates/locus-bar/src/main.rs",
            "crates/locus-core/Cargo.toml",
            "crates/locus-wm/tests/pending.rs",
            "docs/roadmap.md",
            "crates/locus-wmx/src/lib.rs",
        ]);
        assert_eq!(changed_crates(&paths), ["locus-core", "locus-wm"]);
        assert_eq!(
            changed_crates(&strings(&["Cargo.lock"])),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn summary_counts_per_crate_and_lists_missed() {
        let missed = "crates/locus-wm/src/state.rs:10:5: replace State::x -> bool with true\n";
        let caught = "crates/locus-wm/src/a.rs:1:1: m1\ncrates/locus-core/src/b.rs:2:2: m2\n";
        let text = summary(missed, "", caught, "crates/locus-core/src/c.rs:3:3: m3\n");
        assert_eq!(
            text,
            "## Mutants\n\n\
             | Crate | Missed | Timed out | Caught | Unviable |\n|---|---|---|---|---|\n\
             | locus-core | 0 | 0 | 1 | 1 |\n\
             | locus-wm | 1 | 0 | 1 | 0 |\n\
             \n### Missed in locus-wm\n\n\
             - `crates/locus-wm/src/state.rs:10:5: replace State::x -> bool with true`\n"
        );
        assert_eq!(
            summary("", "", "", ""),
            "## Mutants\n\nNo mutants were tested.\n"
        );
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
