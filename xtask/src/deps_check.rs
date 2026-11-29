use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use cargo_metadata::semver::Version;
use serde_json::Value;

use crate::cargo_bin;

const RUST_REPO: &str = "https://github.com/rust-lang/rust";

/// `deps-check`: newer crates, newer pins outside Cargo and advisories.
/// Reports only; fails only when a step cannot run.
pub(crate) fn run(args: &[String]) -> Result<()> {
    if let Some(arg) = args.first() {
        bail!("usage: cargo xtask deps-check (not {arg})");
    }
    let root = env::current_dir().context("reading workspace root")?;
    let manifest = read(&root, "Cargo.toml")?;

    let out = checked(
        "cargo update --dry-run",
        Command::new(cargo_bin()).args(["update", "--dry-run", "--verbose"]),
    )?;
    let lock = lock_updates(&String::from_utf8_lossy(&out.stderr))?;

    let mut direct = Vec::new();
    for (name, declared) in workspace_deps(&manifest) {
        let newest = crate_newest(&name)?;
        direct.push((name, declared, newest));
    }

    let pins = pins(&root, &manifest)?;
    let mut newest = BTreeMap::new();
    for pin in &pins {
        if !newest.contains_key(&pin.source) {
            newest.insert(pin.source.clone(), source_newest(&pin.source)?);
        }
    }
    let mismatches = mismatches(&pins);

    checked(
        "fetching the advisory database",
        Command::new(cargo_bin()).args(["deny", "fetch"]),
    )?;
    let out = Command::new(cargo_bin())
        .args([
            "deny",
            "--offline",
            "--format",
            "json",
            "check",
            "advisories",
        ])
        .output()
        .context("spawning cargo deny check advisories")?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    let advisories = advisories(&stderr);
    if !out.status.success() && advisories.is_empty() {
        bail!(
            "cargo deny check advisories failed ({}):\n{}",
            out.status,
            stderr.trim()
        );
    }

    let report = Report {
        lock,
        direct,
        pins,
        newest,
        mismatches,
        advisories,
    };
    print!("{report}");
    Ok(())
}

fn read(root: &Path, file: &str) -> Result<String> {
    fs::read_to_string(root.join(file)).with_context(|| format!("reading {file}"))
}

fn checked(step: &str, cmd: &mut Command) -> Result<Output> {
    let out = cmd.output().with_context(|| format!("{step}: spawning"))?;
    if !out.status.success() {
        bail!(
            "{step} failed ({}):\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
struct LockUpdate {
    name: String,
    current: String,
    newest: String,
    /// `cargo update` would take it; `false` when the requirement or
    /// `rust-version` holds it back.
    reachable: bool,
}

fn lock_updates(text: &str) -> Result<Vec<LockUpdate>> {
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let parsed = match word {
            "Updating" if rest.contains("->") => {
                rest.split_once(' ').and_then(|(name, versions)| {
                    let (from, to) = versions.split_once(" -> ")?;
                    Some((name, from, to, true))
                })
            }
            "Unchanged" if rest.contains(" (available: ") => rest
                .strip_suffix(')')
                .and_then(|rest| rest.split_once(" (available: "))
                .and_then(|(package, to)| {
                    let (name, from) = package.split_once(' ')?;
                    Some((name, from, to, false))
                }),
            "Updating" | "Unchanged" | "Locking" | "Adding" | "Removing" | "Downgrading"
            | "Blocking" | "Fetching" | "Downloading" | "Downloaded" | "note:" | "warning:" => {
                continue;
            }
            _ => None,
        };
        let Some((name, from, to, reachable)) = parsed else {
            bail!("unexpected line from cargo update: {line}");
        };
        found.push(LockUpdate {
            name: name.to_owned(),
            current: strip_v(from).to_owned(),
            newest: strip_v(to).to_owned(),
            reachable,
        });
    }
    Ok(found)
}

fn strip_v(s: &str) -> &str {
    s.strip_prefix('v').unwrap_or(s)
}

/// Name and version requirement of every `[workspace.dependencies]`
/// entry that has one; path dependencies have none.
fn workspace_deps(manifest: &str) -> Vec<(String, String)> {
    let mut in_deps = false;
    let mut found = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_deps = line == "[workspace.dependencies]";
            continue;
        }
        let Some((name, value)) = line.split_once(" = ").filter(|_| in_deps) else {
            continue;
        };
        let version = match value.strip_prefix('"') {
            Some(value) => value.split('"').next(),
            None => value
                .split_once("version = \"")
                .and_then(|(_, rest)| rest.split('"').next()),
        };
        if let Some(version) = version {
            let version = version.trim_start_matches(['=', '^', '~']);
            found.push((name.trim().to_owned(), version.to_owned()));
        }
    }
    found
}

/// The newest release on crates.io. Run outside the workspace, where
/// `cargo info` would show the locked version instead.
fn crate_newest(name: &str) -> Result<String> {
    let out = checked(
        &format!("cargo info {name}"),
        Command::new(cargo_bin())
            .args(["info", name])
            .current_dir(env::temp_dir()),
    )?;
    info_version(&String::from_utf8_lossy(&out.stdout))
        .with_context(|| format!("cargo info {name} printed no version"))
}

fn info_version(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("version: "))
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_owned)
}

/// A version of one to three numeric parts, `v` optional, with the
/// number of parts given; `None` for pre-releases and anything else.
fn version(s: &str) -> Option<(Version, usize)> {
    let parts = strip_v(s)
        .split('.')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let part = |i: usize| parts.get(i).copied().unwrap_or(0);
    Some((Version::new(part(0), part(1), part(2)), parts.len()))
}

fn truncate(v: &Version, parts: usize) -> Version {
    Version::new(
        v.major,
        if parts > 1 { v.minor } else { 0 },
        if parts > 2 { v.patch } else { 0 },
    )
}

/// Whether `newest` is newer than `current` at `current`'s precision:
/// `v5` against `v5.2.0` is current, `1.99` against `1.100.0` is not.
fn is_newer(current: &str, newest: &str) -> bool {
    match (version(current), version(newest)) {
        (Some((current, parts)), Some((newest, _))) => truncate(&newest, parts) > current,
        _ => current != newest,
    }
}

fn compatible(a: &Version, b: &Version) -> bool {
    if a.major != 0 {
        a.major == b.major
    } else if a.minor != 0 {
        b.major == 0 && a.minor == b.minor
    } else {
        a == b
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Rust,
    Git(String),
    Crate(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Pin {
    name: String,
    file: String,
    current: String,
    source: Source,
}

fn pin(name: &str, file: &str, current: &str, source: Source) -> Pin {
    Pin {
        name: name.to_owned(),
        file: file.to_owned(),
        current: current.to_owned(),
        source,
    }
}

fn pins(root: &Path, manifest: &str) -> Result<Vec<Pin>> {
    let mut found = Vec::new();
    found.extend(toolchain_pin(&read(root, "rust-toolchain.toml")?));
    found.extend(rust_version_pin(manifest));
    let dockerfile = "docker/dev/Dockerfile";
    found.extend(dockerfile_pins(&read(root, dockerfile)?, dockerfile));
    let mut workflows = fs::read_dir(root.join(".github/workflows"))
        .context("reading .github/workflows")?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    workflows.sort();
    for path in workflows {
        let file = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        found.extend(workflow_pins(&read(root, &file)?, &file));
    }
    let launcher = "ci/hetzner.sh";
    found.extend(script_pins(&read(root, launcher)?, launcher));
    Ok(found)
}

fn toolchain_pin(text: &str) -> Option<Pin> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("channel = "))
        .map(|v| {
            pin(
                "rust toolchain",
                "rust-toolchain.toml",
                v.trim_matches('"'),
                Source::Rust,
            )
        })
}

fn rust_version_pin(manifest: &str) -> Option<Pin> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
        } else if in_package && let Some(v) = line.strip_prefix("rust-version = ") {
            return Some(pin(
                "rust-version",
                "Cargo.toml",
                v.trim_matches('"'),
                Source::Rust,
            ));
        }
    }
    None
}

fn dockerfile_pins(text: &str, file: &str) -> Vec<Pin> {
    let mut found = Vec::new();
    for line in text.replace("\\\n", " ").lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if let ["FROM", image, ..] = tokens.as_slice()
            && let Some(tag) = image.strip_prefix("rust:")
        {
            let v = tag.split('-').next().unwrap_or(tag);
            found.push(pin("rust base image", file, v, Source::Rust));
        }
        if line.contains("cargo binstall") {
            for (name, v) in tokens.iter().filter_map(|t| t.split_once('@')) {
                found.push(pin(name, file, v, Source::Crate(name.to_owned())));
            }
        }
        if let Some(at) = line.find("https://github.com/")
            && let Some((repo, rest)) = line[at..].split_once("/releases/download/")
        {
            let tag = rest.split('/').next().unwrap_or(rest);
            found.push(pin(
                last_segment(repo),
                file,
                tag,
                Source::Git(repo.to_owned()),
            ));
        }
        let flag = tokens
            .windows(2)
            .find(|w| w[0] == "--tag" || w[0] == "--branch")
            .map(|w| w[1]);
        let url = tokens.iter().find(|t| t.starts_with("https://"));
        if let (Some(tag), Some(url)) = (flag, url) {
            found.push(pin(
                last_segment(url),
                file,
                tag,
                Source::Git((*url).to_owned()),
            ));
        }
    }
    found
}

fn last_segment(url: &str) -> &str {
    let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or(url);
    name.strip_suffix(".git").unwrap_or(name)
}

fn workflow_pins(text: &str, file: &str) -> Vec<Pin> {
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("- ");
        if let Some(action) = line.strip_prefix("uses: ")
            && !action.starts_with("./")
            && let Some((name, tag)) = action.split_once('@')
        {
            let tag = tag.split_whitespace().next().unwrap_or(tag);
            let repo: Vec<&str> = name.split('/').take(2).collect();
            let url = format!("https://github.com/{}", repo.join("/"));
            found.push(pin(name, file, tag, Source::Git(url)));
        }
    }
    found
}

/// The tools `ci/hetzner.sh` downloads by version: `<NAME>_VERSION=`.
const SCRIPT_TOOLS: [(&str, &str, &str); 2] = [
    (
        "HCLOUD_VERSION",
        "hcloud",
        "https://github.com/hetznercloud/cli",
    ),
    (
        "RUNNER_VERSION",
        "actions runner",
        "https://github.com/actions/runner",
    ),
];

fn script_pins(text: &str, file: &str) -> Vec<Pin> {
    text.lines()
        .filter_map(|line| line.trim().split_once('='))
        .filter_map(|(var, value)| {
            let (_, name, url) = SCRIPT_TOOLS.iter().find(|(v, _, _)| *v == var)?;
            Some(pin(
                name,
                file,
                value.trim_matches('"'),
                Source::Git((*url).to_owned()),
            ))
        })
        .collect()
}

fn source_newest(source: &Source) -> Result<String> {
    match source {
        Source::Crate(name) => crate_newest(name),
        Source::Rust => git_newest(RUST_REPO, Some("refs/tags/1.*")),
        Source::Git(url) => git_newest(url, None),
    }
}

fn git_newest(url: &str, pattern: Option<&str>) -> Result<String> {
    let out = checked(
        &format!("git ls-remote {url}"),
        Command::new("git")
            .args(["ls-remote", "--tags", "--refs", url])
            .args(pattern),
    )?;
    newest_tag(&String::from_utf8_lossy(&out.stdout))
        .with_context(|| format!("{url} has no release tags"))
}

/// The highest release tag in `git ls-remote --tags` output; pre-release
/// and non-version tags are skipped.
fn newest_tag(ls_remote: &str) -> Option<String> {
    ls_remote
        .lines()
        .filter_map(|line| line.split('\t').nth(1)?.strip_prefix("refs/tags/"))
        .map(|tag| tag.trim_end_matches("^{}"))
        .filter_map(|tag| Some((version(tag)?.0, tag)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, tag)| tag.to_owned())
}

/// Rust pins that disagree with the toolchain channel, at their own
/// precision.
fn mismatches(pins: &[Pin]) -> Vec<String> {
    let Some(channel) = pins.iter().find(|p| p.file == "rust-toolchain.toml") else {
        return Vec::new();
    };
    let Some((want, _)) = version(&channel.current) else {
        return Vec::new();
    };
    pins.iter()
        .filter(|p| p.source == Source::Rust)
        .filter(|p| match version(&p.current) {
            Some((v, parts)) => truncate(&want, parts) != v,
            None => true,
        })
        .map(|p| {
            format!(
                "{} {} in {}, toolchain {} in {}",
                p.name, p.current, p.file, channel.current, channel.file
            )
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Advisory {
    id: String,
    krate: String,
    version: String,
    kind: String,
    title: String,
}

impl Advisory {
    fn vulnerable(&self) -> bool {
        self.kind == "vulnerability"
    }
}

/// Advisory and yanked findings from `cargo deny --format json`,
/// vulnerabilities first.
fn advisories(stderr: &str) -> Vec<Advisory> {
    let mut found: Vec<Advisory> = stderr
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|v| v["type"] == "diagnostic")
        .filter_map(|v| {
            let fields = &v["fields"];
            let advisory = &fields["advisory"];
            let code = fields["code"].as_str().unwrap_or_default();
            if advisory.is_null() && code != "yanked" {
                return None;
            }
            let krate = &fields["graphs"][0]["Krate"];
            let text = |v: &Value| v.as_str().unwrap_or("-").to_owned();
            let kind = if advisory.is_null() {
                code.to_owned()
            } else if advisory["informational"].is_null() {
                "vulnerability".to_owned()
            } else {
                text(&advisory["informational"])
            };
            Some(Advisory {
                id: text(&advisory["id"]),
                krate: text(&krate["name"]),
                version: text(&krate["version"]),
                kind,
                title: if advisory.is_null() {
                    text(&fields["message"])
                } else {
                    text(&advisory["title"])
                },
            })
        })
        .collect();
    found.sort_by_key(|a| !a.vulnerable());
    found
}

struct Report {
    lock: Vec<LockUpdate>,
    direct: Vec<(String, String, String)>,
    pins: Vec<Pin>,
    newest: BTreeMap<Source, String>,
    mismatches: Vec<String>,
    advisories: Vec<Advisory>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Crates in Cargo.lock")?;
        let reachable = self.lock.iter().filter(|u| u.reachable).count();
        let held = self.lock.len() - reachable;
        writeln!(
            f,
            "  {reachable} newer within their requirements (cargo update), {held} held back \
             by a requirement or rust-version; every other package is current"
        )?;
        let rows = self.lock.iter().map(|u| {
            vec![
                u.name.clone(),
                u.current.clone(),
                u.newest.clone(),
                if u.reachable { "update" } else { "held" }.to_owned(),
            ]
        });
        table(f, ["crate", "locked", "newest", "state"], rows)?;

        writeln!(f, "\nCrates in [workspace.dependencies]")?;
        let mut incompatible = 0;
        let rows = self.direct.iter().map(|(name, declared, newest)| {
            let state = match (version(declared), version(newest)) {
                _ if !is_newer(declared, newest) => "current",
                (Some((d, _)), Some((n, _))) if compatible(&d, &n) => "compatible",
                _ => {
                    incompatible += 1;
                    "incompatible"
                }
            };
            vec![
                name.clone(),
                declared.clone(),
                newest.clone(),
                state.to_owned(),
            ]
        });
        table(f, ["crate", "declared", "newest", "state"], rows)?;

        writeln!(f, "\nPins outside Cargo")?;
        let mut newer_pins = 0;
        let rows = self.pins.iter().map(|p| {
            let newest = self.newest.get(&p.source).cloned().unwrap_or_default();
            let state = if is_newer(&p.current, &newest) {
                newer_pins += 1;
                "newer"
            } else {
                "current"
            };
            vec![
                p.name.clone(),
                p.file.clone(),
                p.current.clone(),
                newest,
                state.to_owned(),
            ]
        });
        table(f, ["pin", "file", "current", "newest", "state"], rows)?;
        for mismatch in &self.mismatches {
            writeln!(f, "  mismatch: {mismatch}")?;
        }

        writeln!(f, "\nAdvisories (cargo deny, fresh database)")?;
        if self.advisories.is_empty() {
            writeln!(f, "  none")?;
        }
        let rows = self.advisories.iter().map(|a| {
            vec![
                a.id.clone(),
                format!("{} {}", a.krate, a.version),
                a.kind.clone(),
                a.title.clone(),
            ]
        });
        table(f, ["id", "crate", "kind", "title"], rows)?;

        writeln!(f, "\nSummary")?;
        let vulnerable: Vec<String> = self
            .advisories
            .iter()
            .filter(|a| a.vulnerable())
            .map(|a| format!("{} {} ({})", a.krate, a.version, a.id))
            .collect();
        if vulnerable.is_empty() {
            writeln!(f, "  vulnerable: none")?;
        } else {
            writeln!(f, "  vulnerable: {}", vulnerable.join(", "))?;
        }
        writeln!(
            f,
            "  {} other advisories, {reachable} lock updates, {held} held, \
             {incompatible} incompatible workspace dependencies, {newer_pins} newer pins, \
             {} pin mismatches",
            self.advisories.len() - vulnerable.len(),
            self.mismatches.len()
        )
    }
}

fn table<const N: usize>(
    f: &mut fmt::Formatter<'_>,
    head: [&str; N],
    rows: impl Iterator<Item = Vec<String>>,
) -> fmt::Result {
    let rows: Vec<Vec<String>> = rows.collect();
    if rows.is_empty() {
        return Ok(());
    }
    let mut widths = head.map(str::len);
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.len());
        }
    }
    let head = head.map(str::to_owned).to_vec();
    for row in std::iter::once(&head).chain(&rows) {
        let line: Vec<String> = row
            .iter()
            .zip(widths)
            .map(|(cell, w)| format!("{cell:w$}"))
            .collect();
        writeln!(f, "  {}", line.join("  ").trim_end())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn cargo_update_output_is_parsed() {
        let text = "    Updating crates.io index
     Locking 44 packages to highest Rust 1.99 compatible versions
    Updating cc v1.6.0 -> v1.10.0
      Adding chacha20 v0.10.2
   Unchanged generic-array v0.14.7 (available: v0.14.9)
   Unchanged smithay v0.7.0
    Updating toml_edit v0.25.16+spec-1.1.0 -> v0.25.17+spec-1.1.0
note: to see how you depend on a package, run `cargo tree --invert <dep>@<ver>`
warning: not updating lockfile due to dry run
";
        let update = |name: &str, current: &str, newest: &str, reachable| LockUpdate {
            name: name.to_owned(),
            current: current.to_owned(),
            newest: newest.to_owned(),
            reachable,
        };
        assert_eq!(
            lock_updates(text).unwrap(),
            [
                update("cc", "1.6.0", "1.10.0", true),
                update("generic-array", "0.14.7", "0.14.9", false),
                update(
                    "toml_edit",
                    "0.25.16+spec-1.1.0",
                    "0.25.17+spec-1.1.0",
                    true
                ),
            ]
        );
    }

    #[test]
    fn an_unknown_cargo_update_line_fails() {
        let err = lock_updates("    Frobbing cc v1.0.0\n").unwrap_err();
        assert!(err.to_string().contains("Frobbing cc"), "{err}");
        assert!(lock_updates("    Updating cc v1.0.0 ->\n").is_err());
    }

    #[test]
    fn workspace_dependencies_skip_paths() {
        let manifest = r#"[workspace.package]
version = "0.5.1"

[workspace.dependencies]
locus-core = { path = "crates/locus-core" }
anyhow = "1.0.104"
smithay = { version = "=0.7.0", default-features = false }

[workspace.lints.rust]
unsafe_code = "deny"
"#;
        assert_eq!(
            workspace_deps(manifest),
            [
                ("anyhow".to_owned(), "1.0.104".to_owned()),
                ("smithay".to_owned(), "0.7.0".to_owned()),
            ]
        );
    }

    #[test]
    fn cargo_info_version_drops_the_latest_note() {
        assert_eq!(
            info_version("resvg #svg\nAn SVG library.\nversion: 0.48.1 (latest 0.49.0)\n"),
            Some("0.48.1".to_owned())
        );
        assert_eq!(info_version("nothing\n"), None);
    }

    #[test]
    fn versions_compare_at_the_current_precision() {
        assert!(is_newer("1.99.0", "1.100.0"));
        assert!(!is_newer("1.99", "1.99.2"));
        assert!(is_newer("1.99", "1.100.1"));
        assert!(!is_newer("v5", "v5.3.0"));
        assert!(is_newer("v5", "v7.0.1"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(is_newer("0.9.148", "0.9.150"));
        assert_eq!(version("1.0.0-alpha"), None);
        assert_eq!(version("release"), None);
    }

    #[test]
    fn semver_compatibility() {
        let v = |s: &str| version(s).unwrap().0;
        assert!(compatible(&v("1.0.104"), &v("1.2.0")));
        assert!(!compatible(&v("1.0.0"), &v("2.0.0")));
        assert!(compatible(&v("0.25.10"), &v("0.25.12")));
        assert!(!compatible(&v("0.48.1"), &v("0.49.0")));
        assert!(!compatible(&v("0.0.1"), &v("0.0.2")));
    }

    #[test]
    fn ls_remote_skips_pre_releases_and_other_tags() {
        let text = "a\trefs/tags/v1.9.0\n\
                    b\trefs/tags/v1.10.0\n\
                    c\trefs/tags/v2.0.0-rc.1\n\
                    d\trefs/tags/nightly\n\
                    e\trefs/tags/v1.10.0^{}\n\
                    f\trefs/tags/v1\n";
        assert_eq!(newest_tag(text), Some("v1.10.0".to_owned()));
        assert_eq!(newest_tag("a\trefs/tags/latest\n"), None);
    }

    const DOCKERFILE: &str = r#"FROM rust:1.99.0-trixie AS xwayland-satellite
RUN cargo install --locked --root /opt/xwayland-satellite \
      --git https://github.com/Supreeeme/xwayland-satellite --tag v0.8.3 xwayland-satellite
FROM rust:1.98.0-trixie AS libdisplay-info
RUN git clone --depth 1 --branch 0.3.0 https://gitlab.freedesktop.org/emersion/libdisplay-info.git /src \
 && meson setup /build /src
RUN curl -fsSL "https://github.com/cargo-bins/cargo-binstall/releases/download/v1.25.3/cargo-binstall-$(uname -m)-unknown-linux-musl.tgz" \
      | tar -xz -C /usr/local/cargo/bin \
 && cargo binstall --no-confirm --locked cargo-nextest@0.9.148 cargo-deny@0.20.2
"#;

    #[test]
    fn dockerfile_pins_are_found() {
        let f = "Dockerfile";
        let git = |url: &str| Source::Git(url.to_owned());
        let krate = |name: &str| Source::Crate(name.to_owned());
        assert_eq!(
            dockerfile_pins(DOCKERFILE, f),
            [
                pin("rust base image", f, "1.99.0", Source::Rust),
                pin(
                    "xwayland-satellite",
                    f,
                    "v0.8.3",
                    git("https://github.com/Supreeeme/xwayland-satellite")
                ),
                pin("rust base image", f, "1.98.0", Source::Rust),
                pin(
                    "libdisplay-info",
                    f,
                    "0.3.0",
                    git("https://gitlab.freedesktop.org/emersion/libdisplay-info.git")
                ),
                pin("cargo-nextest", f, "0.9.148", krate("cargo-nextest")),
                pin("cargo-deny", f, "0.20.2", krate("cargo-deny")),
                pin(
                    "cargo-binstall",
                    f,
                    "v1.25.3",
                    git("https://github.com/cargo-bins/cargo-binstall")
                ),
            ]
        );
    }

    #[test]
    fn workflow_pins_are_found() {
        let text = "    steps:
      - uses: actions/checkout@v7
      - uses: docker/build-push-action@v7 # build
    uses: ./.github/workflows/other.yml
      - uses: github/codeql-action/init@v3
";
        let f = "ci.yml";
        let git = |url: &str| Source::Git(url.to_owned());
        assert_eq!(
            workflow_pins(text, f),
            [
                pin(
                    "actions/checkout",
                    f,
                    "v7",
                    git("https://github.com/actions/checkout")
                ),
                pin(
                    "docker/build-push-action",
                    f,
                    "v7",
                    git("https://github.com/docker/build-push-action")
                ),
                pin(
                    "github/codeql-action/init",
                    f,
                    "v3",
                    git("https://github.com/github/codeql-action")
                ),
            ]
        );
    }

    #[test]
    fn script_pins_are_found() {
        let text = "#!/usr/bin/env bash\nHCLOUD_VERSION=v1.71.0\nRUNNER_VERSION=v2.338.2\n\
                    OTHER_VERSION=1\n\tlocal version=${RUNNER_VERSION#v}\n";
        let f = "ci/hetzner.sh";
        assert_eq!(
            script_pins(text, f),
            [
                pin(
                    "hcloud",
                    f,
                    "v1.71.0",
                    Source::Git("https://github.com/hetznercloud/cli".to_owned())
                ),
                pin(
                    "actions runner",
                    f,
                    "v2.338.2",
                    Source::Git("https://github.com/actions/runner".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn rust_pins_that_disagree_are_flagged() {
        let mut pins = vec![
            toolchain_pin("[toolchain]\nchannel = \"1.99.0\"\n").unwrap(),
            rust_version_pin("[workspace.package]\nrust-version = \"1.99\"\n").unwrap(),
        ];
        pins.extend(dockerfile_pins(DOCKERFILE, "Dockerfile"));
        assert_eq!(
            mismatches(&pins),
            ["rust base image 1.98.0 in Dockerfile, toolchain 1.99.0 in rust-toolchain.toml"]
        );
        pins[1].current = "1.98".to_owned();
        assert_eq!(mismatches(&pins).len(), 2);
    }

    #[test]
    fn deny_json_lists_vulnerabilities_first() {
        let stderr = r#"{"fields":{"advisory":{"id":"RUSTSEC-1","informational":"unmaintained","package":"a","title":"`a` is unmaintained"},"code":"unmaintained","graphs":[{"Krate":{"name":"a","version":"1.0.0"}}],"severity":"error"},"type":"diagnostic"}
{"fields":{"advisory":{"id":"RUSTSEC-2","informational":null,"package":"b","title":"overflow in b"},"code":"vulnerability","graphs":[{"Krate":{"name":"b","version":"0.2.0"}}],"severity":"error"},"type":"diagnostic"}
{"fields":{"code":"yanked","message":"detected yanked crate","graphs":[{"Krate":{"name":"c","version":"0.1.0"}}],"severity":"error"},"type":"diagnostic"}
{"fields":{"code":"advisory-not-detected","message":"advisory was not encountered","severity":"warning"},"type":"diagnostic"}
not json
"#;
        let found = advisories(stderr);
        let ids: Vec<(&str, &str, &str)> = found
            .iter()
            .map(|a| (a.id.as_str(), a.krate.as_str(), a.kind.as_str()))
            .collect();
        assert_eq!(
            ids,
            [
                ("RUSTSEC-2", "b", "vulnerability"),
                ("RUSTSEC-1", "a", "unmaintained"),
                ("-", "c", "yanked"),
            ]
        );
    }

    #[test]
    fn the_report_puts_vulnerable_crates_first_in_the_summary() {
        let report = Report {
            lock: vec![],
            direct: vec![("resvg".to_owned(), "0.48.1".to_owned(), "0.49.0".to_owned())],
            pins: vec![],
            newest: BTreeMap::new(),
            mismatches: vec![],
            advisories: advisories(
                r#"{"fields":{"advisory":{"id":"RUSTSEC-2","informational":null,"title":"overflow"},"code":"vulnerability","graphs":[{"Krate":{"name":"b","version":"0.2.0"}}]},"type":"diagnostic"}"#,
            ),
        };
        let text = report.to_string();
        let summary = text.split("\nSummary\n").nth(1).unwrap();
        assert!(
            summary.starts_with("  vulnerable: b 0.2.0 (RUSTSEC-2)\n"),
            "{summary}"
        );
        assert!(
            summary.contains("1 incompatible workspace dependencies"),
            "{summary}"
        );
    }
}
