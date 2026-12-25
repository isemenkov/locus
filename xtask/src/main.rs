mod deps;
mod deps_check;
mod install;
mod mutants;
mod profile;
mod release;
mod replay;
mod slow_tests;
mod sweep;
mod template;

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  lint    rustfmt check, clippy (-D warnings, all features and locus-bar
          without its default ones), dependency DAG check, the session
          entry, the launchers, the Arch PKGBUILD and install script, and
          ci/hetzner.sh (desktop-file-validate, shellcheck) when installed
  test    cargo nextest run + doctests (profile from NEXTEST_PROFILE)
  deny    cargo deny check
  deps    dependency DAG check
  deps-check
          report newer crates, newer toolchain and tool pins, and
          advisories from a fresh database; changes nothing
  snap    cargo insta review [args...]
  template  build and test config-template/ against this checkout
  run-nested  run locus with the default config, its bar, wallpaper, polkit
          and secrets clients and lock screen in a winit window
  install [--prefix /usr/local] [--destdir DIR]
          build locus, locus-bar, locus-wallpaper, locus-polkit,
          locus-secrets, locus-greeter, locus-lock and locusctl in release
          and install them with locus-session, locus-greeter-session, the session
          entry, the portals file, a sample greetd config and the licences
  release-check [--tag vX] [--allow-dirty] [--no-ci]
          a clean tree, a dated CHANGELOG.md section for the workspace
          version with the IPC protocol version, every config-template tag
          equal to v{version}; then ci
  dist    for a tagged version: release-check --tag v{version}, then into
          dist-bin/ the install tree, its .tar.gz and .sha256, notes.md (the
          version's CHANGELOG.md section) and tag; refuses an (untagged) one
  bench   divan benchmarks of the hot paths (rules, layout, wm, render and
          a headless frame)
          [args...] go to every bench binary; not part of ci
  profile <bench> [filter] [--build-only] [--hot] [--timings] [-- perf args]
          build the bench with the profiling profile, record it with
          perf and write profile/<bench>[-<filter>].svg and .folded
          beside its perf.data; --all instead of <bench> profiles every
          bench; --hot writes <stem>.hot.md, the functions with the most
          self time; --timings first runs the bench without perf into
          <stem>.divan.txt; --build-only copies the binary to profile/bin/
          and prints the output name and perf record arguments;
          --flamegraph <file.perf> renders perf script output only
  profile compare <base-dir> <head-dir> [--out profile/compare]
          differential flamegraphs of the benches recorded in both, and
          a Markdown report of divan medians (base against head) and
          head's hot functions, printed and written to summary.md
  mutants [args...]
          cargo mutants over the pure crates (core, layout, rules, anim,
          wm, ipc, config), each mutant tested by its own crate's tests;
          args such as --in-diff FILE, --shard K/N, --list go to cargo
          mutants; not part of ci. Refuses to run without a cgroup
          memory limit (make mutants sets one) unless --no-memory-limit;
          --jobs defaults to the smallest of cpus/4, memory and free
          disk allow; refuses when the jobs' copies do not fit on disk
          and stops when free space runs low; --changed-since <rev>
          mutates only the pure crates with commits since <rev> (`last`:
          the last run's commit in docs/architecture/testing.md, every
          pure crate when it records none)
  mutants-due
          whether a mutation run is due: the last run is 14 or more days
          old and a pure crate changed since its commit; exits 0 when
          due, 2 when not
  mutants-summary [dir]
          missed, timed out, caught and unviable mutants per crate from
          mutants.out/ (or dir), as Markdown
  replay <log> [--redact <out>]
          replay a LOCUS_RECORD event log against locus-wm; with --redact,
          also write a copy with window titles replaced
  slow-tests <junit.xml>
          fail when a test of a pure crate took over half its time limit in
          the nextest `mutants` profile (.config/nextest.toml)
  ci      lint, test, deny, template; with NEXTEST_PROFILE=ci also
          slow-tests on the ci profile's JUnit report

lint, test and ci first empty the target dir when it holds artifacts of
another Rust release";

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let Some(cmd) = args.next() else {
        println!("{USAGE}");
        return Ok(());
    };
    let rest: Vec<String> = args.collect();

    env::set_current_dir(workspace_root()).context("entering workspace root")?;
    if matches!(cmd.as_str(), "lint" | "test" | "ci") {
        sweep::run()?;
    }
    match cmd.as_str() {
        "lint" => lint(),
        "test" => test(),
        "deny" => deny(),
        "deps" => deps::run(),
        "deps-check" => deps_check::run(&rest),
        "snap" => snap(&rest),
        "template" => template::run(),
        "run-nested" => run_nested(),
        "replay" => replay::run(&rest),
        "bench" => bench(&rest),
        "profile" => profile::run(&rest),
        "mutants" => mutants::run(&rest),
        "mutants-due" => mutants::run_due(&rest),
        "mutants-summary" => mutants::run_summary(&rest),
        "slow-tests" => slow_tests::run(&rest),
        "install" => install::run(&rest),
        "release-check" => release::run(&rest),
        "dist" => release::run_dist(&rest),
        "ci" => ci(),
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

pub(crate) fn ci() -> Result<()> {
    lint()?;
    test()?;
    if env::var_os("NEXTEST_PROFILE").is_some_and(|p| p == "ci") {
        slow_tests::check(
            Path::new(slow_tests::NEXTEST_CONFIG),
            Path::new(slow_tests::CI_JUNIT),
        )?;
    }
    deny()?;
    template::run()?;
    release::warn_tag_due(&workspace_root())
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

pub(crate) fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| workspace_root().join("target"), PathBuf::from)
}

pub(crate) fn cargo_bin() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

pub(crate) fn cargo(args: &[&str]) -> Result<()> {
    println!("$ cargo {}", args.join(" "));
    let status = Command::new(cargo_bin())
        .args(args)
        .status()
        .with_context(|| format!("spawning cargo {}", args.join(" ")))?;
    if !status.success() {
        bail!("cargo {} failed ({status})", args.join(" "));
    }
    Ok(())
}

/// Builds `locus-bar`, `locus-wallpaper`, `locus-polkit`, `locus-secrets`
/// and `locus-lock` and runs `locus` with `LOCUS_BAR`, `LOCUS_WALLPAPER`,
/// `LOCUS_POLKIT`, `LOCUS_SECRETS` and `LOCUS_LOCK` pointing at them, so the
/// nested session uses the clients of this checkout.
fn run_nested() -> Result<()> {
    cargo(&[
        "build",
        "-p",
        "locus-bar",
        "-p",
        "locus-wallpaper",
        "-p",
        "locus-polkit",
        "-p",
        "locus-secrets",
        "-p",
        "locus-lock",
    ])?;
    let target = target_dir();
    let bar = target.join("debug").join("locus-bar");
    let wallpaper = target.join("debug").join("locus-wallpaper");
    let polkit = target.join("debug").join("locus-polkit");
    let secrets = target.join("debug").join("locus-secrets");
    let lock = target.join("debug").join("locus-lock");
    let args = ["run", "-p", "locus", "--features", "winit"];
    println!(
        "$ LOCUS_BAR={} LOCUS_WALLPAPER={} LOCUS_POLKIT={} LOCUS_SECRETS={} LOCUS_LOCK={} cargo {}",
        bar.display(),
        wallpaper.display(),
        polkit.display(),
        secrets.display(),
        lock.display(),
        args.join(" ")
    );
    let status = Command::new(cargo_bin())
        .args(args)
        .env("LOCUS_BAR", &bar)
        .env("LOCUS_WALLPAPER", &wallpaper)
        .env("LOCUS_POLKIT", &polkit)
        .env("LOCUS_SECRETS", &secrets)
        .env("LOCUS_LOCK", &lock)
        .status()
        .context("spawning cargo run")?;
    if !status.success() {
        bail!("cargo {} failed ({status})", args.join(" "));
    }
    Ok(())
}

pub(crate) fn require(subcommand: &str, package: &str) -> Result<()> {
    let found = Command::new(cargo_bin())
        .args([subcommand, "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !found {
        bail!("`cargo {subcommand}` not found; install it with `cargo install --locked {package}`");
    }
    Ok(())
}

fn lint() -> Result<()> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&[
        "clippy",
        "-p",
        "locus-bar",
        "--lib",
        "--bins",
        "--no-default-features",
        "--",
        "-D",
        "warnings",
    ])?;
    deps::run()?;
    install::lint_dist()
}

fn test() -> Result<()> {
    require("nextest", "cargo-nextest")?;
    cargo(&["nextest", "run", "--workspace"])?;
    cargo(&["test", "--workspace", "--doc"])
}

fn deny() -> Result<()> {
    require("deny", "cargo-deny")?;
    cargo(&["deny", "check"])
}

fn bench(extra: &[String]) -> Result<()> {
    let mut args = vec![
        "bench",
        "-p",
        "locus-rules",
        "-p",
        "locus-layout",
        "-p",
        "locus-wm",
        "-p",
        "locus-render",
        "-p",
        "locus-compositor",
        "--benches",
    ];
    if !extra.is_empty() {
        args.push("--");
        args.extend(extra.iter().map(String::as_str));
    }
    cargo(&args)
}

fn snap(extra: &[String]) -> Result<()> {
    require("insta", "cargo-insta")?;
    let mut args = vec!["insta", "review"];
    args.extend(extra.iter().map(String::as_str));
    cargo(&args)
}
