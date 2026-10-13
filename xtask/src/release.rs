use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// `release-check [--tag vX] [--allow-dirty] [--no-ci]`: everything a
/// `v{version}` tag needs, then `ci`.
pub(crate) fn run(args: &[String]) -> Result<()> {
    let mut tag = None;
    let mut allow_dirty = false;
    let mut ci = true;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tag" => tag = Some(args.next().context("--tag needs a value")?.clone()),
            "--allow-dirty" => allow_dirty = true,
            "--no-ci" => ci = false,
            other => bail!(
                "usage: cargo xtask release-check [--tag vX] [--allow-dirty] [--no-ci] (not {other})"
            ),
        }
    }
    let root = std::env::current_dir().context("reading workspace root")?;
    let mut problems = Vec::new();
    if !allow_dirty {
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .output()
            .context("running git status")?;
        if !status.stdout.is_empty() {
            problems.push("the working tree has uncommitted changes (git status)".to_owned());
        }
    }
    problems.extend(check(&root, tag.as_deref())?);
    if !problems.is_empty() {
        for problem in &problems {
            eprintln!("error: {problem}");
        }
        bail!("{} release problem(s)", problems.len());
    }
    println!("release-check: ready to tag v{}", version(&root)?);
    if ci { crate::ci() } else { Ok(()) }
}

/// The workspace version, from `[workspace.package]`.
pub(crate) fn version(root: &Path) -> Result<String> {
    let manifest = fs::read_to_string(root.join("Cargo.toml")).context("reading Cargo.toml")?;
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
        } else if in_package && let Some(value) = line.strip_prefix("version = ") {
            return Ok(value.trim_matches('"').to_owned());
        }
    }
    bail!("Cargo.toml has no [workspace.package] version")
}

/// Every problem with releasing the version in `root`, each naming its
/// file.
pub(crate) fn check(root: &Path, tag: Option<&str>) -> Result<Vec<String>> {
    let version = version(root)?;
    let want = format!("v{version}");
    let mut problems = Vec::new();
    if let Some(tag) = tag
        && tag != want
    {
        problems.push(format!(
            "tag {tag} does not match the workspace version {version} (Cargo.toml)"
        ));
    }

    let changelog = fs::read_to_string(root.join("CHANGELOG.md")).unwrap_or_default();
    match section(&changelog, &version) {
        None => problems.push(format!("CHANGELOG.md has no `## [{version}]` section")),
        Some((heading, body)) => {
            let dated = heading
                .rsplit(" - ")
                .next()
                .is_some_and(|date| is_date(date.trim()));
            if !dated {
                problems.push(format!(
                    "CHANGELOG.md: `{heading}` needs the release date (YYYY-MM-DD)"
                ));
            }
            let protocol = protocol_version(root)?;
            if !body.contains(&format!("IPC protocol version {protocol}")) {
                problems.push(format!(
                    "CHANGELOG.md: the {version} section must state `IPC protocol version {protocol}` \
                     (crates/locus-ipc/src/lib.rs)"
                ));
            }
        }
    }

    problems.extend(template_problems(root, &want)?);
    Ok(problems)
}

/// Every tag in `config-template/` other than `want`, each naming its
/// file.
fn template_problems(root: &Path, want: &str) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    for file in files(&root.join("config-template"))? {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for tag in tags(&text) {
            if tag != want {
                let rel = file.strip_prefix(root).unwrap_or(&file);
                problems.push(format!("{}: names tag {tag}, not {want}", rel.display()));
            }
        }
    }
    Ok(problems)
}

/// The heading and body of `## [version]`, up to the next `## `.
fn section<'a>(changelog: &'a str, version: &str) -> Option<(&'a str, &'a str)> {
    let start = format!("## [{version}]");
    let at = changelog.find(&start)?;
    let rest = &changelog[at..];
    let heading_end = rest.find('\n').unwrap_or(rest.len());
    let body = &rest[heading_end..];
    let end = body.find("\n## ").unwrap_or(body.len());
    Some((&rest[..heading_end], &body[..end]))
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn protocol_version(root: &Path) -> Result<u32> {
    let path = root.join("crates/locus-ipc/src/lib.rs");
    let source =
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    source
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("pub const PROTOCOL_VERSION: u32 = ")
        })
        .and_then(|rest| rest.trim_end_matches(';').parse().ok())
        .with_context(|| format!("{} has no PROTOCOL_VERSION", path.display()))
}

/// Every `vX.Y.Z` after a `tag = "` or `--tag ` in `text`.
fn tags(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for marker in ["tag = \"", "--tag "] {
        for (at, _) in text.match_indices(marker) {
            let rest = &text[at + marker.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
                .unwrap_or(rest.len());
            if rest.starts_with('v') {
                found.push(rest[..end].to_owned());
            }
        }
    }
    found
}

fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    /// A minimal release tree in a temp dir.
    fn tree(changelog: &str, template_tag: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.2.0\"\n",
        )
        .unwrap();
        fs::write(root.join("CHANGELOG.md"), changelog).unwrap();
        fs::create_dir_all(root.join("crates/locus-ipc/src")).unwrap();
        fs::write(
            root.join("crates/locus-ipc/src/lib.rs"),
            "pub const PROTOCOL_VERSION: u32 = 3;\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("config-template")).unwrap();
        fs::write(
            root.join("config-template/Cargo.toml"),
            format!("locus = {{ git = \"https://x\", tag = \"{template_tag}\" }}\n"),
        )
        .unwrap();
        fs::write(
            root.join("config-template/README.md"),
            "cargo install --git https://x --tag v0.2.0 locus-bar\n",
        )
        .unwrap();
        dir
    }

    /// The newest released version: the first `## [x.y.z]` heading.
    fn latest_release(changelog: &str) -> Option<&str> {
        changelog.lines().find_map(|line| {
            let version = line.strip_prefix("## [")?.split(']').next()?;
            version
                .starts_with(|c: char| c.is_ascii_digit())
                .then_some(version)
        })
    }

    const GOOD: &str = "# Changelog\n\n## [Unreleased]\n\n## [0.2.0] - 2026-11-02\n\nIPC protocol version 3.\n\n## [0.1.0] - 2026-10-09\n";

    #[test]
    fn a_consistent_tree_passes() {
        let dir = tree(GOOD, "v0.2.0");
        assert_eq!(
            check(dir.path(), Some("v0.2.0")).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_mismatched_template_tag_names_the_file() {
        let dir = tree(GOOD, "v0.1.0");
        assert_eq!(
            check(dir.path(), None).unwrap(),
            ["config-template/Cargo.toml: names tag v0.1.0, not v0.2.0"]
        );
    }

    #[test]
    fn a_missing_or_undated_section_names_the_changelog() {
        let dir = tree("# Changelog\n\n## [0.1.0] - 2026-10-09\n", "v0.2.0");
        assert_eq!(
            check(dir.path(), None).unwrap(),
            ["CHANGELOG.md has no `## [0.2.0]` section"]
        );
        let dir = tree(
            "## [0.2.0] - unreleased\n\nIPC protocol version 3.\n",
            "v0.2.0",
        );
        assert_eq!(
            check(dir.path(), None).unwrap(),
            ["CHANGELOG.md: `## [0.2.0] - unreleased` needs the release date (YYYY-MM-DD)"]
        );
    }

    #[test]
    fn the_protocol_version_must_be_in_the_section() {
        let dir = tree(
            "## [0.2.0] - 2026-11-02\n\nNothing.\n\n## [0.1.0] - 2026-10-09\n\nIPC protocol version 3.\n",
            "v0.2.0",
        );
        let problems = check(dir.path(), None).unwrap();
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].contains("IPC protocol version 3"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_tag_must_match_the_version() {
        let dir = tree(GOOD, "v0.2.0");
        assert_eq!(
            check(dir.path(), Some("v0.2.1")).unwrap(),
            ["tag v0.2.1 does not match the workspace version 0.2.0 (Cargo.toml)"]
        );
    }

    #[test]
    fn the_latest_release_skips_unreleased() {
        assert_eq!(latest_release(GOOD), Some("0.2.0"));
        assert_eq!(latest_release("# Changelog\n\n## [Unreleased]\n"), None);
    }

    /// Between releases the template names the last released version,
    /// once a version section exists it must be ready to tag.
    #[test]
    fn this_checkout_names_one_tag() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let version = version(root).unwrap();
        let changelog = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
        let problems: Vec<String> = if section(&changelog, &version).is_some() {
            check(root, None)
                .unwrap()
                .into_iter()
                .filter(|p| !p.starts_with("CHANGELOG.md: `## ["))
                .collect()
        } else {
            assert!(changelog.contains("## [Unreleased]"));
            let released = latest_release(&changelog).unwrap();
            template_problems(root, &format!("v{released}")).unwrap()
        };
        assert!(problems.is_empty(), "{problems:?}");
    }
}
