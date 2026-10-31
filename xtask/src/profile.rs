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

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Record {
        bench: String,
        filter: Option<String>,
        perf: Vec<String>,
        build_only: bool,
    },
    Flamegraph(PathBuf),
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    match parse(args)? {
        Request::Flamegraph(perf) => flamegraph(&perf),
        Request::Record {
            bench,
            filter,
            perf,
            build_only,
        } => {
            let benches = benches()?;
            let package = package_of(&benches, &bench)?;
            let stem = stem(&bench, filter.as_deref());
            fs::create_dir_all(OUT).with_context(|| format!("creating {OUT}/"))?;
            if !build_only {
                probe()?;
            }
            let exe = build(package, &bench)?;
            if build_only {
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
            let args = record_args(&stem, &perf, &exe, filter.as_deref());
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
            let file =
                File::create(&script).with_context(|| format!("creating {}", script.display()))?;
            let status = Command::new("perf")
                .args(["script", "-F", "+srcline", "-i"])
                .arg(&data)
                .stdout(file)
                .status()
                .context("spawning perf script")?;
            if !status.success() {
                bail!("perf script failed ({status})");
            }
            flamegraph(&script)
        }
    }
}

fn parse(args: &[String]) -> Result<Request> {
    let mut positional = Vec::new();
    let mut perf = Vec::new();
    let mut build_only = false;
    let mut flamegraph = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--" => {
                perf.extend(iter.by_ref().cloned());
            }
            "--build-only" => build_only = true,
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
        if !positional.is_empty() || !perf.is_empty() || build_only {
            bail!("--flamegraph takes only its file");
        }
        return Ok(Request::Flamegraph(file));
    }
    let mut positional = positional.into_iter();
    let bench = positional
        .next()
        .context("usage: cargo xtask profile <bench> [filter] [--build-only] [-- perf args]")?;
    let filter = positional.next();
    if let Some(extra) = positional.next() {
        bail!("unexpected argument `{extra}`; perf arguments go after `--`");
    }
    Ok(Request::Record {
        bench,
        filter,
        perf,
        build_only,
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

/// Renders `perf script -F +srcline` output into an SVG beside it.
fn flamegraph(perf: &Path) -> Result<()> {
    let svg = perf.with_extension("svg");
    let input = File::open(perf).with_context(|| format!("opening {}", perf.display()))?;
    let mut collapse = Command::new("inferno-collapse-perf")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("spawning inferno-collapse-perf; install it with `cargo install inferno`")?;
    let folded = collapse
        .stdout
        .take()
        .context("inferno-collapse-perf stdout")?;
    let file = File::create(&svg).with_context(|| format!("creating {}", svg.display()))?;
    let mut render = Command::new("inferno-flamegraph")
        .stdin(folded)
        .stdout(file)
        .spawn()
        .context("spawning inferno-flamegraph")?;
    let stdin = collapse
        .stdin
        .take()
        .context("inferno-collapse-perf stdin")?;
    rewrite(BufReader::new(input), BufWriter::new(stdin))
        .context("feeding inferno-collapse-perf")?;
    let collapsed = collapse
        .wait()
        .context("waiting for inferno-collapse-perf")?;
    let rendered = render.wait().context("waiting for inferno-flamegraph")?;
    if !collapsed.success() {
        bail!("inferno-collapse-perf failed ({collapsed})");
    }
    if !rendered.success() {
        bail!("inferno-flamegraph failed ({rendered})");
    }
    println!("{}", svg.display());
    Ok(())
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
            bench: bench.into(),
            filter: filter.map(String::from),
            perf: perf.iter().map(|s| (*s).to_owned()).collect(),
            build_only,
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
