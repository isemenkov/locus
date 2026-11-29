use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use cargo_metadata::{Message, MetadataCommand};

use crate::cargo_bin;

const OUT: &str = "profile";

/// User space only, kernel call chains excluded: a
/// `kernel.perf_event_paranoid` of 2 (the usual default) allows nothing
/// more without `CAP_PERFMON` in effect.
const RECORD: [&str; 7] = [
    "record",
    "-F",
    "999",
    "--all-user",
    "--call-graph",
    "dwarf",
    "--user-callchains",
];

/// rust-lld packs the read-only and code segments into shared file
/// pages; perf's libdw unwinder (perf 7.3) then rejects the overlapping
/// maps ("address range overlaps an existing module") and records no
/// stacks. Page-aligned segments unwind. `make stage PROFILING=1` sets
/// the same flags.
const SEPARATE_CODE: &str = "-Clink-arg=-Wl,-z,separate-code";

/// Exit code of `profile` when `perf` cannot open perf events here, so
/// `make profile` knows to record on the host instead.
const NO_PERF_EVENTS: i32 = 3;

const HOT_ROWS: usize = 15;
const HOT_NAME_CHARS: usize = 160;

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Record {
        bench: Option<String>,
        filter: Option<String>,
        perf: Vec<String>,
        build_only: bool,
        hot: bool,
        timings: bool,
    },
    Flamegraph(PathBuf),
    Compare {
        base: PathBuf,
        head: PathBuf,
        out: PathBuf,
    },
}

#[derive(Debug, Clone, Copy)]
struct Extras {
    hot: bool,
    timings: bool,
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    match parse(args)? {
        Request::Flamegraph(perf) => flamegraph(&perf),
        Request::Compare { base, head, out } => compare(&base, &head, &out),
        Request::Record {
            bench,
            filter,
            perf,
            build_only,
            hot,
            timings,
        } => {
            let benches = benches()?;
            fs::create_dir_all(OUT).with_context(|| format!("creating {OUT}/"))?;
            let extras = Extras { hot, timings };
            let Some(bench) = bench else {
                probe()?;
                for (bench, package) in &benches {
                    record(package, bench, None, &perf, extras)?;
                }
                return Ok(());
            };
            let package = package_of(&benches, &bench)?;
            if build_only {
                let stem = stem(&bench, filter.as_deref());
                let exe = build(package, &bench)?;
                let bin = Path::new(OUT).join("bin");
                fs::create_dir_all(&bin).with_context(|| format!("creating {}", bin.display()))?;
                let copy = bin.join(&bench);
                fs::copy(&exe, &copy).with_context(|| format!("copying {}", exe.display()))?;
                println!(
                    "{stem} {}",
                    record_args(&stem, &perf, &copy, filter.as_deref()).join(" ")
                );
                return Ok(());
            }
            probe()?;
            record(package, &bench, filter.as_deref(), &perf, extras)
        }
    }
}

fn record(
    package: &str,
    bench: &str,
    filter: Option<&str>,
    perf: &[String],
    extras: Extras,
) -> Result<()> {
    let stem = stem(bench, filter);
    let exe = build(package, bench)?;
    if extras.timings {
        timings(&stem, &exe, filter)?;
    }
    let args = record_args(&stem, perf, &exe, filter);
    println!("$ perf {}", args.join(" "));
    let status = Command::new("perf")
        .args(&args)
        .status()
        .context("spawning perf record")?;
    if !status.success() {
        bail!("perf record failed ({status})");
    }
    let data = out(&stem, "data");
    let script = out(&stem, "perf");
    let file = File::create(&script).with_context(|| format!("creating {}", script.display()))?;
    let status = Command::new("perf")
        .args(["script", "-F", "+srcline", "-i"])
        .arg(&data)
        .stdout(file)
        .status()
        .context("spawning perf script")?;
    if !status.success() {
        bail!("perf script failed ({status})");
    }
    flamegraph(&script)?;
    if extras.hot {
        let folded = out(&stem, "folded");
        let text =
            fs::read_to_string(&folded).with_context(|| format!("reading {}", folded.display()))?;
        let table = hot_table(&stem, &text, HOT_ROWS);
        let path = out(&stem, "hot.md");
        fs::write(&path, &table).with_context(|| format!("writing {}", path.display()))?;
        print!("{table}");
    }
    Ok(())
}

/// Runs the bench once without perf, so its divan timings are not
/// skewed by sampling, into `<stem>.divan.txt`.
fn timings(stem: &str, exe: &Path, filter: Option<&str>) -> Result<()> {
    let mut args = vec!["--bench", "--color", "never"];
    args.extend(filter);
    println!("$ {} {}", exe.display(), args.join(" "));
    let output = Command::new(exe)
        .args(&args)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("spawning {}", exe.display()))?;
    if !output.status.success() {
        bail!("{} failed ({})", exe.display(), output.status);
    }
    let path = out(stem, "divan.txt");
    fs::write(&path, &output.stdout).with_context(|| format!("writing {}", path.display()))?;
    print!("{}", String::from_utf8_lossy(&output.stdout));
    Ok(())
}

const USAGE: &str = "usage: cargo xtask profile <bench> [filter] [--build-only] [--hot] \
                     [--timings] [-- perf args], profile --all [--hot] [--timings] \
                     [-- perf args], profile --flamegraph <file.perf> or profile compare \
                     <base-dir> <head-dir> [--out <dir>]";

fn parse(args: &[String]) -> Result<Request> {
    if args.first().is_some_and(|a| a == "compare") {
        return parse_compare(&args[1..]);
    }
    let mut positional = Vec::new();
    let mut perf = Vec::new();
    let mut build_only = false;
    let mut all = false;
    let mut hot = false;
    let mut timings = false;
    let mut flamegraph = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--" => {
                perf.extend(iter.by_ref().cloned());
            }
            "--build-only" => build_only = true,
            "--all" => all = true,
            "--hot" => hot = true,
            "--timings" => timings = true,
            "--flamegraph" => {
                let file = iter
                    .next()
                    .context("--flamegraph needs the perf script output to render")?;
                flamegraph = Some(PathBuf::from(file));
            }
            flag if flag.starts_with("--") => bail!("unknown flag `{flag}`"),
            _ => positional.push(arg.clone()),
        }
    }
    if let Some(file) = flamegraph {
        if !positional.is_empty() || !perf.is_empty() || build_only || all || hot || timings {
            bail!("--flamegraph takes only its file");
        }
        return Ok(Request::Flamegraph(file));
    }
    if all {
        if let Some(extra) = positional.first() {
            bail!("--all profiles every bench; unexpected argument `{extra}`");
        }
        if build_only {
            bail!("--build-only takes one bench, not --all");
        }
        return Ok(Request::Record {
            bench: None,
            filter: None,
            perf,
            build_only,
            hot,
            timings,
        });
    }
    let mut positional = positional.into_iter();
    let bench = positional.next().context(USAGE)?;
    let filter = positional.next();
    if let Some(extra) = positional.next() {
        bail!("unexpected argument `{extra}`; perf arguments go after `--`");
    }
    if build_only && (hot || timings) {
        bail!("--build-only only builds; --hot and --timings need a recording");
    }
    Ok(Request::Record {
        bench: Some(bench),
        filter,
        perf,
        build_only,
        hot,
        timings,
    })
}

fn parse_compare(args: &[String]) -> Result<Request> {
    let mut positional = Vec::new();
    let mut out = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--out" => {
                out = Some(PathBuf::from(
                    iter.next().context("--out needs a directory")?,
                ));
            }
            flag if flag.starts_with("--") => bail!("unknown flag `{flag}`"),
            _ => positional.push(PathBuf::from(arg)),
        }
    }
    let [base, head] = <[PathBuf; 2]>::try_from(positional).ok().context(USAGE)?;
    Ok(Request::Compare {
        base,
        head,
        out: out.unwrap_or_else(|| Path::new(OUT).join("compare")),
    })
}

/// The output name: the bench, and the filter with anything but
/// letters, digits, `-` and `_` replaced.
fn stem(bench: &str, filter: Option<&str>) -> String {
    match filter {
        None => bench.to_owned(),
        Some(filter) => {
            let filter: String = filter
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            format!("{bench}-{filter}")
        }
    }
}

fn out(stem: &str, extension: &str) -> PathBuf {
    Path::new(OUT).join(format!("{stem}.{extension}"))
}

fn record_args(stem: &str, perf: &[String], exe: &Path, filter: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = RECORD.map(String::from).into();
    args.extend(perf.iter().cloned());
    args.extend([
        "-o".into(),
        out(stem, "data").display().to_string(),
        "--".into(),
        exe.display().to_string(),
        "--bench".into(),
        "--min-time".into(),
        "1".into(),
    ]);
    args.extend(filter.map(String::from));
    args
}

/// Every bench target of the workspace with its package.
fn benches() -> Result<Vec<(String, String)>> {
    let metadata = MetadataCommand::new()
        .no_deps()
        .exec()
        .context("running cargo metadata")?;
    let mut benches: Vec<(String, String)> = metadata
        .workspace_packages()
        .iter()
        .flat_map(|package| {
            package
                .targets
                .iter()
                .filter(|target| target.is_bench())
                .map(|target| (target.name.clone(), package.name.to_string()))
        })
        .collect();
    benches.sort();
    Ok(benches)
}

fn package_of<'a>(benches: &'a [(String, String)], bench: &str) -> Result<&'a str> {
    if let Some((_, package)) = benches.iter().find(|(name, _)| name == bench) {
        return Ok(package);
    }
    let known: Vec<&str> = benches.iter().map(|(name, _)| name.as_str()).collect();
    bail!("unknown bench `{bench}`; known: {}", known.join(", "))
}

/// Exits with [`NO_PERF_EVENTS`] when `perf record` cannot sample here.
fn probe() -> Result<()> {
    let data = Path::new(OUT).join(".probe.data");
    let output = Command::new("perf")
        .args(RECORD)
        .arg("-q")
        .arg("-o")
        .arg(&data)
        .args(["--", "true"])
        .stdout(Stdio::null())
        .output();
    let _ = fs::remove_file(&data);
    let output = output.context("perf not found; install it (Debian linux-perf, Arch perf)")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && *line != "Error:")
            .unwrap_or("no message");
        eprintln!("perf cannot open perf events here: {reason}");
        std::process::exit(NO_PERF_EVENTS);
    }
    Ok(())
}

fn build(package: &str, bench: &str) -> Result<PathBuf> {
    let args = [
        "bench",
        "--profile",
        "profiling",
        "-p",
        package,
        "--bench",
        bench,
        "--no-run",
        "--message-format=json-render-diagnostics",
    ];
    println!("$ cargo {}", args.join(" "));
    let mut child = Command::new(cargo_bin())
        .args(args)
        .env("RUSTFLAGS", SEPARATE_CODE)
        .stdout(Stdio::piped())
        .spawn()
        .context("spawning cargo bench")?;
    let stdout = child.stdout.take().context("cargo bench stdout")?;
    let mut exe = None;
    for message in Message::parse_stream(BufReader::new(stdout)) {
        if let Message::CompilerArtifact(artifact) = message.context("reading cargo output")?
            && artifact.target.name == bench
            && let Some(path) = artifact.executable
        {
            exe = Some(path.into_std_path_buf());
        }
    }
    let status = child.wait().context("waiting for cargo bench")?;
    if !status.success() {
        bail!("cargo {} failed ({status})", args.join(" "));
    }
    exe.with_context(|| format!("cargo built no executable for bench `{bench}`"))
}

/// Renders `perf script -F +srcline` output into an SVG beside it,
/// keeping the collapsed stacks as `.folded`.
fn flamegraph(perf: &Path) -> Result<()> {
    let svg = perf.with_extension("svg");
    let folded = perf.with_extension("folded");
    let input = File::open(perf).with_context(|| format!("opening {}", perf.display()))?;
    let file = File::create(&folded).with_context(|| format!("creating {}", folded.display()))?;
    let mut collapse = Command::new("inferno-collapse-perf")
        .stdin(Stdio::piped())
        .stdout(file)
        .spawn()
        .context("spawning inferno-collapse-perf; install it with `cargo install inferno`")?;
    let stdin = collapse
        .stdin
        .take()
        .context("inferno-collapse-perf stdin")?;
    rewrite(BufReader::new(input), BufWriter::new(stdin))
        .context("feeding inferno-collapse-perf")?;
    let collapsed = collapse
        .wait()
        .context("waiting for inferno-collapse-perf")?;
    if !collapsed.success() {
        bail!("inferno-collapse-perf failed ({collapsed})");
    }
    render(&folded, &svg, &[])?;
    println!("{}", svg.display());
    Ok(())
}

fn render(folded: &Path, svg: &Path, flags: &[&str]) -> Result<()> {
    let input = File::open(folded).with_context(|| format!("opening {}", folded.display()))?;
    let file = File::create(svg).with_context(|| format!("creating {}", svg.display()))?;
    let status = Command::new("inferno-flamegraph")
        .args(flags)
        .stdin(input)
        .stdout(file)
        .status()
        .context("spawning inferno-flamegraph")?;
    if !status.success() {
        bail!("inferno-flamegraph failed ({status})");
    }
    Ok(())
}

/// For every bench recorded in both `base` and `head`: a differential
/// flamegraph (`inferno-diff-folded`, red where head spends more) into
/// `out`, and a Markdown report of divan medians, base against head, and
/// head's hot functions, printed and written to `out/summary.md`.
fn compare(base: &Path, head: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut report = String::from("## Benchmarks, base against head\n");
    let mut timed = false;
    for stem in stems(head, ".divan.txt")? {
        let head_text = fs::read_to_string(head.join(format!("{stem}.divan.txt")))?;
        let base_text =
            fs::read_to_string(base.join(format!("{stem}.divan.txt"))).unwrap_or_default();
        report.push_str(&timing_table(
            &stem,
            &divan_medians(&base_text),
            &divan_medians(&head_text),
        ));
        timed = true;
    }
    if !timed {
        report.push_str("\nNo divan timings in head.\n");
    }
    for stem in stems(head, ".folded")? {
        let base_folded = base.join(format!("{stem}.folded"));
        if !base_folded.exists() {
            continue;
        }
        let diff = out.join(format!("{stem}.diff.folded"));
        let file = File::create(&diff).with_context(|| format!("creating {}", diff.display()))?;
        let status = Command::new("inferno-diff-folded")
            .arg(&base_folded)
            .arg(head.join(format!("{stem}.folded")))
            .stdout(file)
            .status()
            .context("spawning inferno-diff-folded")?;
        if !status.success() {
            bail!("inferno-diff-folded failed ({status})");
        }
        let svg = out.join(format!("{stem}.diff.svg"));
        render(&diff, &svg, &["--title", &format!("{stem}: base to head")])?;
        println!("{}", svg.display());
    }
    for stem in stems(head, ".hot.md")? {
        report.push('\n');
        report.push_str(&fs::read_to_string(head.join(format!("{stem}.hot.md")))?);
    }
    let summary = out.join("summary.md");
    fs::write(&summary, &report).with_context(|| format!("writing {}", summary.display()))?;
    print!("{report}");
    Ok(())
}

/// The stems of the files in `dir` ending in `suffix`, sorted.
fn stems(dir: &Path, suffix: &str) -> Result<Vec<String>> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(suffix).map(String::from)
        })
        .collect();
    found.sort();
    Ok(found)
}

/// Median per benchmark, `group/case`, in nanoseconds, from divan's
/// table. Its columns line up with the `│` of the header row; tree
/// branches in the first column give the depth, three characters per
/// level. Throughput rows (`/s`) are skipped.
fn divan_medians(text: &str) -> Vec<(String, f64)> {
    let mut found = Vec::new();
    let mut lines = text.lines();
    let Some(header) = lines
        .by_ref()
        .find(|line| line.contains("fastest") && line.contains("median"))
    else {
        return found;
    };
    let bars: Vec<usize> = header
        .chars()
        .enumerate()
        .filter(|(_, c)| *c == '│')
        .map(|(i, _)| i)
        .collect();
    let (Some(&first), Some(&second), Some(&third)) = (bars.first(), bars.get(1), bars.get(2))
    else {
        return found;
    };
    let mut path: Vec<String> = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        if chars.len() <= third {
            continue;
        }
        let cell: String = chars[..first].iter().collect();
        let median: String = chars[second + 1..third].iter().collect();
        let median = median.trim();
        let name_at = cell
            .chars()
            .position(|c| !matches!(c, '│' | '├' | '╰' | '─' | ' '))
            .unwrap_or(cell.chars().count());
        let rest: String = cell.chars().skip(name_at).collect();
        let name = rest.split("  ").next().unwrap_or("").trim();
        if name.is_empty() || median.ends_with("/s") || name_at == 0 {
            continue;
        }
        let depth = (name_at / 3).max(1);
        path.truncate(depth - 1);
        path.push(name.to_owned());
        if let Some(ns) = divan_duration(median) {
            found.push((path.join("/"), ns));
        }
    }
    found
}

/// A divan duration, `46.3 ns`, in nanoseconds.
fn divan_duration(text: &str) -> Option<f64> {
    let (value, unit) = text.trim().split_once(' ')?;
    let value: f64 = value.parse().ok()?;
    let scale = match unit.trim() {
        "ps" => 1e-3,
        "ns" => 1.0,
        "µs" | "us" => 1e3,
        "ms" => 1e6,
        "s" => 1e9,
        _ => return None,
    };
    Some(value * scale)
}

fn format_ns(ns: f64) -> String {
    let (value, unit) = if ns >= 1e9 {
        (ns / 1e9, "s")
    } else if ns >= 1e6 {
        (ns / 1e6, "ms")
    } else if ns >= 1e3 {
        (ns / 1e3, "µs")
    } else {
        (ns, "ns")
    };
    format!("{value:.3} {unit}")
}

fn timing_table(stem: &str, base: &[(String, f64)], head: &[(String, f64)]) -> String {
    let mut table = format!(
        "\n### {stem}: divan median\n\n| Benchmark | Base | Head | Change |\n|---|---|---|---|\n"
    );
    for (name, ns) in head {
        let before = base.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
        let (base_cell, change) = match before {
            Some(before) if before > 0.0 => (
                format_ns(before),
                format!("{:+.1}%", (ns - before) / before * 100.0),
            ),
            _ => ("–".to_owned(), "–".to_owned()),
        };
        let _ = writeln!(
            table,
            "| `{name}` | {base_cell} | {} | {change} |",
            format_ns(*ns)
        );
    }
    table
}

/// The functions with the most self time (the weight of the stacks
/// where they are the innermost frame: cycles, or nanoseconds of
/// `cpu-clock` where perf has no hardware counters) in collapsed stacks,
/// top `rows`, as Markdown. The source line [`rewrite`] adds after ` @ `
/// is dropped so a function's samples add up.
fn hot_table(stem: &str, folded: &str, rows: usize) -> String {
    let mut by_function: Vec<(String, u64)> = Vec::new();
    let mut total = 0u64;
    for line in folded.lines() {
        let Some((stack, count)) = line.rsplit_once(' ') else {
            continue;
        };
        let Ok(count) = count.parse::<u64>() else {
            continue;
        };
        let leaf = stack.rsplit(';').next().unwrap_or(stack);
        let function = leaf.split(" @ ").next().unwrap_or(leaf).trim();
        total += count;
        match by_function.iter_mut().find(|(f, _)| f == function) {
            Some((_, n)) => *n += count,
            None => by_function.push((function.to_owned(), count)),
        }
    }
    by_function.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut table = format!(
        "### {stem}: hot functions by self time\n\n| Share | Self | Function |\n|---|---|---|\n"
    );
    for (function, count) in by_function.into_iter().take(rows) {
        #[allow(clippy::cast_precision_loss, reason = "display only")]
        let share = count as f64 / total as f64 * 100.0;
        let mut function = function.replace('|', "\\|").replace('`', "'");
        if let Some((cut, _)) = function.char_indices().nth(HOT_NAME_CHARS) {
            function.truncate(cut);
            function.push('…');
        }
        let _ = writeln!(table, "| {share:.1}% | {count} | `{function}` |");
    }
    table
}

/// Demangles each stack frame's symbol (perf leaves Rust's v0 names
/// mangled) and moves the source line `-F +srcline` prints under it into
/// its name, `symbol @ file.rs:42`, so inferno keeps it: it drops a
/// parenthesised suffix as C++ arguments.
fn rewrite(input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    let mut frame: Option<Frame> = None;
    for line in input.lines() {
        let line = line?;
        if let Some(pending) = frame.as_mut()
            && let Some((place, inlined)) = srcline(&line)
        {
            pending.place = place;
            pending.inlined |= inlined;
            continue;
        }
        if let Some(done) = frame.take() {
            writeln!(out, "{done}")?;
        }
        match Frame::parse(&line) {
            Some(parsed) => frame = Some(parsed),
            None => writeln!(out, "{line}")?,
        }
    }
    if let Some(done) = frame {
        writeln!(out, "{done}")?;
    }
    out.flush()
}

/// One stack line of `perf script`: `<addr> <symbol>[+0x<off>] [(<module>)]`.
#[derive(Debug)]
struct Frame {
    indent: String,
    addr: String,
    symbol: String,
    offset: Option<String>,
    module: Option<String>,
    place: Option<String>,
    inlined: bool,
}

impl Frame {
    fn parse(line: &str) -> Option<Self> {
        let rest = line.trim_start();
        let indent = &line[..line.len() - rest.len()];
        if indent.is_empty() {
            return None;
        }
        let (addr, rest) = rest.split_once(' ')?;
        if addr.is_empty() || !addr.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let (rest, module) = match rest.strip_suffix(')').and_then(|r| r.rsplit_once(" (")) {
            Some((rest, module)) => (rest, Some(module)),
            None => (rest, None),
        };
        let (symbol, offset) = match rest.rsplit_once("+0x") {
            Some((symbol, offset)) if offset.chars().all(|c| c.is_ascii_hexdigit()) => {
                (symbol, Some(offset))
            }
            _ => (rest, None),
        };
        let symbol = match rustc_demangle::try_demangle(symbol) {
            Ok(demangled) => format!("{demangled:#}"),
            Err(_) => symbol.to_owned(),
        };
        Some(Self {
            indent: indent.to_owned(),
            addr: addr.to_owned(),
            symbol,
            offset: offset.map(String::from),
            inlined: module == Some("inlined"),
            module: module.filter(|m| *m != "inlined").map(String::from),
            place: None,
        })
    }
}

impl std::fmt::Display for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{} {}", self.indent, self.addr, self.symbol)?;
        if let Some(place) = &self.place {
            write!(f, " @ {place}")?;
        }
        if let Some(offset) = &self.offset {
            write!(f, "+0x{offset}")?;
        }
        match (&self.module, self.inlined) {
            (_, true) => write!(f, " (inlined)"),
            (Some(module), false) => write!(f, " ({module})"),
            (None, false) => write!(f, " ([unknown])"),
        }
    }
}

/// The source line `-F +srcline` prints under a frame, `  file.rs:42`
/// with ` (inlined)` after an inlined one: the place when it names a
/// line, and whether it was inlined. `None` for any other line.
fn srcline(line: &str) -> Option<(Option<String>, bool)> {
    let rest = line.strip_prefix("  ")?;
    if rest.starts_with(char::is_whitespace) {
        return None;
    }
    let (place, inlined) = match rest.strip_suffix(" (inlined)") {
        Some(place) => (place, true),
        None => (rest, false),
    };
    let named = place
        .rsplit_once(':')
        .filter(|(file, line)| {
            !file.is_empty()
                && *file != "??"
                && !line.is_empty()
                && line.bytes().all(|b| b.is_ascii_digit())
                && *line != "0"
        })
        .map(|_| place.to_owned());
    Some((named, inlined))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    fn record(bench: &str, filter: Option<&str>, perf: &[&str], build_only: bool) -> Request {
        Request::Record {
            bench: Some(bench.into()),
            filter: filter.map(String::from),
            perf: perf.iter().map(|s| (*s).to_owned()).collect(),
            build_only,
            hot: false,
            timings: false,
        }
    }

    #[test]
    fn parses_bench_filter_and_perf_args() {
        let cases = [
            ("resolve", record("resolve", None, &[], false)),
            (
                "resolve app_id",
                record("resolve", Some("app_id"), &[], false),
            ),
            (
                "handle -- -F 99 --no-inherit",
                record("handle", None, &["-F", "99", "--no-inherit"], false),
            ),
            (
                "--build-only frame 20 -- -e cycles:u",
                record("frame", Some("20"), &["-e", "cycles:u"], true),
            ),
            ("arrange --build-only", record("arrange", None, &[], true)),
            (
                "plan -- --build-only",
                record("plan", None, &["--build-only"], false),
            ),
            (
                "--flamegraph profile/resolve.perf",
                Request::Flamegraph("profile/resolve.perf".into()),
            ),
            (
                "--all --hot --timings",
                Request::Record {
                    bench: None,
                    filter: None,
                    perf: vec![],
                    build_only: false,
                    hot: true,
                    timings: true,
                },
            ),
            (
                "resolve app_id --hot -- -F 99",
                Request::Record {
                    bench: Some("resolve".into()),
                    filter: Some("app_id".into()),
                    perf: vec!["-F".into(), "99".into()],
                    build_only: false,
                    hot: true,
                    timings: false,
                },
            ),
            (
                "compare base/profile head/profile",
                Request::Compare {
                    base: "base/profile".into(),
                    head: "head/profile".into(),
                    out: "profile/compare".into(),
                },
            ),
            (
                "compare a b --out c",
                Request::Compare {
                    base: "a".into(),
                    head: "b".into(),
                    out: "c".into(),
                },
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(parse(&args(line)).unwrap(), expected, "{line}");
        }
    }

    #[test]
    fn rejects_bad_arguments() {
        for line in [
            "",
            "resolve app_id extra",
            "--flamegraph",
            "--flamegraph a.perf resolve",
            "--flamegraph a.perf --build-only",
            "resolve --frequency 99",
            "--all resolve",
            "--all --build-only",
            "--flamegraph a.perf --all",
            "resolve --build-only --hot",
            "compare a",
            "compare a b c",
            "compare a b --out",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn names_outputs_after_bench_and_filter() {
        assert_eq!(stem("resolve", None), "resolve");
        assert_eq!(stem("frame", Some("20")), "frame-20");
        assert_eq!(
            stem("handle", Some("seed_log/window churn")),
            "handle-seed_log_window_churn"
        );
        assert_eq!(out("frame-20", "svg"), Path::new("profile/frame-20.svg"));
    }

    #[test]
    fn record_args_end_with_the_bench_command() {
        let args = record_args(
            "frame-20",
            &["-e".into(), "cycles:u".into()],
            Path::new("profile/bin/frame"),
            Some("20"),
        );
        assert_eq!(
            args.join(" "),
            "record -F 999 --all-user --call-graph dwarf --user-callchains -e cycles:u \
             -o profile/frame-20.data \
             -- profile/bin/frame --bench --min-time 1 20"
        );
    }

    #[test]
    fn rewrite_demangles_and_names_source_lines() {
        let input = [
            "resolve 1560 55023.328041: 500500 cycles:Pu: ",
            "\t    7f6ca5fb5464 [unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)",
            "  libc.so.6[a2464]",
            "\t    557dfdee853e _RNvMs5_NtCsgFX3jaOk65H_5alloc7raw_vecNtB5_11RawVecInner11\
             finish_growCsaFaesGYRcxb_12clap_builder.llvm.13858102294157236219+0x5e \
             (/target/resolve)",
            "  alloc.rs:228",
            "\t    557dfdee853e grow<alloc::alloc::Global, u8>+0x5e",
            "  alloc.rs:566 (inlined)",
            "\t    557dfdee82e9 main+0x39 (/target/resolve)",
            "  ??:0",
            "\t    557dfdee82e0 _start (/target/resolve)",
            "",
        ]
        .join("\n");
        let mut out = Vec::new();
        rewrite(input.as_bytes(), &mut out).unwrap();
        let expected = [
            "resolve 1560 55023.328041: 500500 cycles:Pu: ",
            "\t    7f6ca5fb5464 [unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)",
            "\t    557dfdee853e <alloc::raw_vec::RawVecInner>::finish_grow @ alloc.rs:228+0x5e \
             (/target/resolve)",
            "\t    557dfdee853e grow<alloc::alloc::Global, u8> @ alloc.rs:566+0x5e (inlined)",
            "\t    557dfdee82e9 main+0x39 (/target/resolve)",
            "\t    557dfdee82e0 _start (/target/resolve)",
        ];
        assert_eq!(
            String::from_utf8(out).unwrap().lines().collect::<Vec<_>>(),
            expected
        );
    }

    const ARRANGE: &str = "\
Timer precision: 20 ns
arrange    fastest       │ slowest       │ median        │ mean          │ samples │ iters
├─ grid                  │               │               │               │         │
│  ├─ 1    139.6 ns      │ 12.02 µs      │ 203.6 ns      │ 323.2 ns      │ 100     │ 100
│  ╰─ 500  10.84 µs      │ 34.93 µs      │ 13.24 µs      │ 13.36 µs      │ 100     │ 100
╰─ stack                 │               │               │               │         │
   ├─ 1    47.43 ns      │ 85.33 ns      │ 55.93 ns      │ 55.96 ns      │ 100     │ 3200
   │       22.1 Mitem/s  │ 11.7 Mitem/s  │ 17.8 Mitem/s  │ 17.8 Mitem/s  │         │
   ╰─ 500  1.461 µs      │ 6.069 µs      │ 1.613 ms      │ 1.672 µs      │ 100     │ 200
";

    #[test]
    fn divan_medians_follow_the_tree() {
        let medians = divan_medians(ARRANGE);
        let names: Vec<&str> = medians.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["grid/1", "grid/500", "stack/1", "stack/500"]);
        for ((_, got), want) in medians.iter().zip([203.6, 13_240.0, 55.93, 1_613_000.0]) {
            assert!((got - want).abs() < 1e-6, "{got} != {want}");
        }
        assert_eq!(divan_medians("no table\n"), Vec::new());
    }

    #[test]
    fn divan_durations_scale_to_nanoseconds() {
        assert_eq!(divan_duration("46.3 ns"), Some(46.3));
        assert_eq!(divan_duration("2 µs"), Some(2000.0));
        assert_eq!(divan_duration("3 ms"), Some(3e6));
        assert_eq!(divan_duration("17.8 Mitem/s"), None);
        assert_eq!(divan_duration(""), None);
    }

    #[test]
    fn timing_table_compares_medians() {
        let base = vec![("grid/1".to_owned(), 200.0)];
        let head = vec![("grid/1".to_owned(), 250.0), ("grid/9".to_owned(), 2_500.0)];
        assert_eq!(
            timing_table("arrange", &base, &head),
            "\n### arrange: divan median\n\n| Benchmark | Base | Head | Change |\n\
             |---|---|---|---|\n\
             | `grid/1` | 200.000 ns | 250.000 ns | +25.0% |\n\
             | `grid/9` | – | 2.500 µs | – |\n"
        );
    }

    #[test]
    fn hot_table_adds_self_time_per_function() {
        let folded = "\
main;run;layout @ a.rs:3 30
main;run;layout @ a.rs:9 20
main;run 10
main;alloc|grow 40
junk
";
        assert_eq!(
            hot_table("arrange", folded, 2),
            "### arrange: hot functions by self time\n\n| Share | Self | Function |\n\
             |---|---|---|\n\
             | 50.0% | 50 | `layout` |\n\
             | 40.0% | 40 | `alloc\\|grow` |\n"
        );
        let long = format!("{} 7\n", "x".repeat(HOT_NAME_CHARS + 5));
        let row = format!("| 100.0% | 7 | `{}…` |\n", "x".repeat(HOT_NAME_CHARS));
        assert!(hot_table("big", &long, 1).ends_with(&row));
    }

    #[test]
    fn an_unknown_bench_lists_the_known_ones() {
        let benches = vec![
            ("arrange".to_owned(), "locus-layout".to_owned()),
            ("resolve".to_owned(), "locus-rules".to_owned()),
        ];
        assert_eq!(package_of(&benches, "resolve").unwrap(), "locus-rules");
        let err = package_of(&benches, "nope").unwrap_err().to_string();
        assert_eq!(err, "unknown bench `nope`; known: arrange, resolve");
    }

    #[test]
    fn the_workspace_benches_are_found() {
        let benches = benches().unwrap();
        for (bench, package) in [
            ("resolve", "locus-rules"),
            ("arrange", "locus-layout"),
            ("handle", "locus-wm"),
            ("plan", "locus-render"),
            ("frame", "locus-compositor"),
        ] {
            assert_eq!(package_of(&benches, bench).unwrap(), package);
        }
    }
}
