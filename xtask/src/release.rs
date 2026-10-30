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
            if untagged(heading) {
                problems.push(format!(
                    "CHANGELOG.md: `{heading}` is marked (untagged); drop the marker to tag it"
                ));
            }
            problems.extend(section_problems(heading));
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

/// `dist`: for a tagged version, `release-check --tag v{version}`, then
/// the install tree, its tarball and checksum, the release notes and the
/// tag name in `dist-bin/`.
pub(crate) fn run_dist(args: &[String]) -> Result<()> {
    if let Some(arg) = args.first() {
        bail!("usage: cargo xtask dist (not {arg})");
    }
    let root = std::env::current_dir().context("reading workspace root")?;
    let version = version(&root)?;
    let tag = dist_tag(&root)?;
    let out = root.join(DIST_DIR);
    if out.exists() {
        fs::remove_dir_all(&out).with_context(|| format!("removing {DIST_DIR}"))?;
    }
    run(&["--tag".to_owned(), tag.clone()])?;

    let tree = format!("locus-{version}");
    crate::install::run(&[
        "--prefix".to_owned(),
        "/".to_owned(),
        "--destdir".to_owned(),
        out.join(&tree).display().to_string(),
    ])?;
    let (tarball, checksum) = archive_names(&version);
    spawn(
        Command::new("tar")
            .current_dir(&out)
            .args(["-czf", &tarball, &tree]),
    )?;
    let sum = Command::new("sha256sum")
        .current_dir(&out)
        .arg(&tarball)
        .output()
        .context("spawning sha256sum")?;
    if !sum.status.success() {
        bail!("sha256sum {tarball} failed ({})", sum.status);
    }
    fs::write(out.join(&checksum), sum.stdout).context("writing the checksum")?;

    let changelog =
        fs::read_to_string(root.join("CHANGELOG.md")).context("reading CHANGELOG.md")?;
    let notes = notes(&changelog, &version)
        .with_context(|| format!("CHANGELOG.md has no `## [{version}]` section"))?;
    fs::write(out.join("notes.md"), notes).context("writing the release notes")?;
    fs::write(out.join("tag"), format!("{tag}\n")).context("writing the tag name")?;
    for file in [&tarball, &checksum, "notes.md", "tag"] {
        println!("{DIST_DIR}/{file}");
    }
    Ok(())
}

const DIST_DIR: &str = "dist-bin";

/// The tag `dist` releases; an untagged version is an error.
fn dist_tag(root: &Path) -> Result<String> {
    match needed_tag(root)? {
        Some(tag) => Ok(tag),
        None => bail!(
            "{} is marked (untagged) in CHANGELOG.md; there is nothing to release",
            version(root)?
        ),
    }
}

/// The tarball and checksum file names of `version`.
fn archive_names(version: &str) -> (String, String) {
    let tarball = format!("locus-{version}-x86_64-linux.tar.gz");
    let checksum = format!("{tarball}.sha256");
    (tarball, checksum)
}

/// The body of the `## [version]` section, without its heading.
fn notes(changelog: &str, version: &str) -> Option<String> {
    let (_, body) = section(changelog, version)?;
    Some(format!("{}\n", body.trim()))
}

fn spawn(cmd: &mut Command) -> Result<()> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let status = cmd.status().with_context(|| format!("spawning {name}"))?;
    if !status.success() {
        bail!("{name} failed ({status})");
    }
    Ok(())
}

/// The tag the workspace version needs, `None` when its section is
/// untagged; an error lists every problem in the way.
fn needed_tag(root: &Path) -> Result<Option<String>> {
    let version = version(root)?;
    let changelog =
        fs::read_to_string(root.join("CHANGELOG.md")).context("reading CHANGELOG.md")?;
    let Some((heading, _)) = section(&changelog, &version) else {
        bail!("CHANGELOG.md has no `## [{version}]` section");
    };
    let problems = if untagged(heading) {
        section_problems(heading)
    } else {
        check(root, None)?
    };
    if !problems.is_empty() {
        bail!("{}", problems.join("\n"));
    }
    Ok((!untagged(heading)).then(|| format!("v{version}")))
}

const UNTAGGED: &str = " (untagged)";

fn untagged(heading: &str) -> bool {
    heading.trim_end().ends_with(UNTAGGED)
}

/// A missing date.
fn section_problems(heading: &str) -> Vec<String> {
    let dated = heading
        .trim_end()
        .trim_end_matches(UNTAGGED)
        .rsplit(" - ")
        .next()
        .is_some_and(|date| is_date(date.trim()));
    if dated {
        Vec::new()
    } else {
        vec![format!(
            "CHANGELOG.md: `{heading}` needs the release date (YYYY-MM-DD)"
        )]
    }
}

/// The wire format versions a build speaks: IPC protocol and event log.
#[derive(Clone, Copy)]
struct Formats {
    protocol: u32,
    log: u32,
}

impl Formats {
    fn read(root: &Path) -> Result<Self> {
        Ok(Self {
            protocol: protocol_version(root)?,
            log: const_u32(&root.join("crates/locus-wm/src/log.rs"), "VERSION")?,
        })
    }
}

/// Why the untagged versions above the last tagged one need a tag: a
/// **Breaking:** entry, a `### Security` section, or wire formats other
/// than the ones the last tagged section states.
fn tag_due(changelog: &str, formats: Formats) -> Vec<String> {
    let mut reasons = Vec::new();
    for (version, heading, body) in sections(changelog) {
        if !untagged(heading) {
            for (name, phrase, now) in [
                ("IPC protocol", "IPC protocol version", formats.protocol),
                ("event log format", "event log format version", formats.log),
            ] {
                if let Some(stated) = stated_version(body, phrase)
                    && stated != now
                {
                    reasons.push(format!("{name} {now}, last tag states {stated}"));
                }
            }
            break;
        }
        if body.lines().any(|line| line.starts_with("- **Breaking:**")) {
            reasons.push(format!("{version}: breaking change"));
        }
        if body.lines().any(|line| line.trim_end() == "### Security") {
            reasons.push(format!("{version}: security fix"));
        }
    }
    reasons
}

/// Prints `tag due: …` for each reason the changelog in `root` gives.
pub(crate) fn warn_tag_due(root: &Path) -> Result<()> {
    let changelog =
        fs::read_to_string(root.join("CHANGELOG.md")).context("reading CHANGELOG.md")?;
    for reason in tag_due(&changelog, Formats::read(root)?) {
        println!("tag due: {reason}");
    }
    Ok(())
}

/// Every `## [x.y.z]` version, heading and body, newest first.
fn sections(changelog: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    changelog.match_indices("## [").filter_map(|(at, _)| {
        if at > 0 && !changelog[..at].ends_with('\n') {
            return None;
        }
        let rest = &changelog[at..];
        let version = rest.strip_prefix("## [")?.split(']').next()?;
        if !version.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let (heading, body) = section(rest, version)?;
        Some((version, heading, body))
    })
}

/// `N` from the first `{phrase} N` in `body`.
fn stated_version(body: &str, phrase: &str) -> Option<u32> {
    let (_, rest) = body.split_once(phrase)?;
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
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
    const_u32(
        &root.join("crates/locus-ipc/src/lib.rs"),
        "PROTOCOL_VERSION",
    )
}

/// The value of `pub const {name}: u32` in the source at `path`.
fn const_u32(path: &Path, name: &str) -> Result<u32> {
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let prefix = format!("pub const {name}: u32 = ");
    source
        .lines()
        .find_map(|line| line.trim().strip_prefix(prefix.as_str()))
        .and_then(|rest| rest.trim_end_matches(';').parse().ok())
        .with_context(|| format!("{} has no {name}", path.display()))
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

    /// The newest tagged version: the first `## [x.y.z]` heading not
    /// marked (untagged).
    fn latest_tag(changelog: &str) -> Option<&str> {
        changelog.lines().find_map(|line| {
            let version = line.strip_prefix("## [")?.split(']').next()?;
            (version.starts_with(|c: char| c.is_ascii_digit()) && !untagged(line))
                .then_some(version)
        })
    }

    const GOOD: &str = "# Changelog\n\n## [0.2.0] - 2026-11-02\n\n### Added\n\nIPC protocol version 3.\n\n## [0.1.1] - 2026-10-20 (untagged)\n\n## [0.1.0] - 2026-10-09\n";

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
    fn an_untagged_section_cannot_be_released() {
        let dir = tree(
            "## [0.2.0] - 2026-11-02 (untagged)\n\nIPC protocol version 3.\n",
            "v0.2.0",
        );
        assert_eq!(
            check(dir.path(), None).unwrap(),
            [
                "CHANGELOG.md: `## [0.2.0] - 2026-11-02 (untagged)` is marked (untagged); \
                 drop the marker to tag it"
            ]
        );
    }

    #[test]
    fn an_untagged_section_only_needs_a_date() {
        for body in [
            "\n### Added\n\n- A feature.\n",
            "\n### Changed\n\n- **Breaking:** a rename.\n",
        ] {
            let dir = tree(
                &format!("## [0.2.0] - 2026-11-02 (untagged)\n{body}\n## [0.1.0] - 2026-10-09\n"),
                "v0.1.0",
            );
            assert_eq!(needed_tag(dir.path()).unwrap(), None, "{body}");
        }
        assert_eq!(
            section_problems("## [0.2.0] - soon (untagged)"),
            ["CHANGELOG.md: `## [0.2.0] - soon (untagged)` needs the release date (YYYY-MM-DD)"]
        );
    }

    const FORMATS: Formats = Formats {
        protocol: 1,
        log: 1,
    };

    const TAGGED: &str = "## [0.1.0] - 2026-10-09\n\nIPC protocol version 1; event log format version 1.\n\n### Changed\n\n- **Breaking:** old.\n\n### Security\n\n- Old.\n";

    #[test]
    fn a_feature_is_no_reason_to_tag() {
        let changelog = format!(
            "# Changelog\n\n## [0.1.2] - 2026-11-03 (untagged)\n\n### Added\n\n- A feature.\n\n\
             ## [0.1.1] - 2026-11-02 (untagged)\n\n### Fixed\n\n- Mentions **Breaking:** entries.\n\n{TAGGED}"
        );
        assert_eq!(tag_due(&changelog, FORMATS), Vec::<String>::new());
    }

    #[test]
    fn breaking_and_security_entries_below_the_top_are_due() {
        let changelog = format!(
            "# Changelog\n\n## [0.1.3] - 2026-11-04 (untagged)\n\n### Added\n\n- A feature.\n\n\
             ## [0.1.2] - 2026-11-03 (untagged)\n\n### Changed\n\n- **Breaking:** a rename.\n\n\
             ## [0.1.1] - 2026-11-02 (untagged)\n\n### Security\n\n- A fix.\n\n{TAGGED}"
        );
        assert_eq!(
            tag_due(&changelog, FORMATS),
            ["0.1.2: breaking change", "0.1.1: security fix"]
        );
    }

    #[test]
    fn wire_formats_other_than_the_last_tag_states_are_due() {
        let changelog = format!(
            "## [0.1.1] - 2026-11-02 (untagged)\n\n### Fixed\n\n{TAGGED}\n\
             ## [0.0.9] - 2026-10-01\n\nIPC protocol version 0; event log format version 0.\n"
        );
        assert_eq!(tag_due(&changelog, FORMATS), Vec::<String>::new());
        assert_eq!(
            tag_due(
                &changelog,
                Formats {
                    protocol: 2,
                    log: 3
                }
            ),
            [
                "IPC protocol 2, last tag states 1",
                "event log format 3, last tag states 1"
            ]
        );
    }

    #[test]
    fn without_a_tagged_section_only_entries_count() {
        assert_eq!(
            tag_due(
                "## [0.1.0] - 2026-10-09 (untagged)\n\n### Security\n\n- A fix.\n",
                FORMATS
            ),
            ["0.1.0: security fix"]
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
    fn the_needed_tag_follows_the_section() {
        let dir = tree(GOOD, "v0.2.0");
        assert_eq!(needed_tag(dir.path()).unwrap().as_deref(), Some("v0.2.0"));

        let dir = tree(
            "## [0.2.0] - 2026-11-02 (untagged)\n\n### Fixed\n\n## [0.1.0] - 2026-10-09\n",
            "v0.1.0",
        );
        assert_eq!(needed_tag(dir.path()).unwrap(), None);

        let dir = tree(GOOD, "v0.1.0");
        let err = needed_tag(dir.path()).unwrap_err().to_string();
        assert!(err.contains("names tag v0.1.0"), "{err}");
    }

    #[test]
    fn dist_refuses_an_untagged_version() {
        let dir = tree(
            "## [0.2.0] - 2026-11-02 (untagged)\n\n### Fixed\n\n## [0.1.0] - 2026-10-09\n",
            "v0.1.0",
        );
        let err = dist_tag(dir.path()).unwrap_err().to_string();
        assert_eq!(
            err,
            "0.2.0 is marked (untagged) in CHANGELOG.md; there is nothing to release"
        );
        let dir = tree(GOOD, "v0.2.0");
        assert_eq!(dist_tag(dir.path()).unwrap(), "v0.2.0");
    }

    #[test]
    fn the_notes_are_the_section_body() {
        assert_eq!(
            notes(GOOD, "0.2.0").as_deref(),
            Some("### Added\n\nIPC protocol version 3.\n")
        );
        assert_eq!(notes(GOOD, "0.1.0").as_deref(), Some("\n"));
        assert_eq!(notes(GOOD, "0.3.0"), None);
    }

    #[test]
    fn the_archive_names_carry_the_version() {
        assert_eq!(
            archive_names("0.2.0"),
            (
                "locus-0.2.0-x86_64-linux.tar.gz".to_owned(),
                "locus-0.2.0-x86_64-linux.tar.gz.sha256".to_owned()
            )
        );
    }

    #[test]
    fn the_latest_tag_skips_untagged_versions() {
        assert_eq!(latest_tag(GOOD), Some("0.2.0"));
        assert_eq!(
            latest_tag("## [0.1.1] - 2026-10-20 (untagged)\n\n## [0.1.0] - 2026-10-09\n"),
            Some("0.1.0")
        );
        assert_eq!(
            latest_tag("# Changelog\n\n## [0.1.0] - 2026-10-09 (untagged)\n"),
            None
        );
    }

    /// An untagged version leaves the template on the last tag; a tagged
    /// one must be ready to tag.
    #[test]
    fn this_checkout_names_one_tag() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let version = version(root).unwrap();
        let changelog = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
        let (heading, _) = section(&changelog, &version)
            .unwrap_or_else(|| panic!("CHANGELOG.md has no `## [{version}]` section"));
        let problems = if untagged(heading) {
            let mut problems = section_problems(heading);
            let tagged = latest_tag(&changelog).unwrap();
            problems.extend(template_problems(root, &format!("v{tagged}")).unwrap());
            problems
        } else {
            check(root, None).unwrap()
        };
        assert!(problems.is_empty(), "{problems:?}");
    }
}
