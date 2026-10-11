use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const REPO: &str = "https://github.com/isemenkov/locus";

/// Copies `config-template/` out of the workspace, as a user would, and
/// runs its tests against this checkout.
///
/// The copy's git dependency on `locus` is rewritten to a path dependency:
/// a `[patch]` would still make Cargo fetch the git source, and the tag it
/// names only exists after a release.
pub(crate) fn run() -> Result<()> {
    let root = env::current_dir().context("reading workspace root")?;
    let source = root.join("config-template");
    let manifest = fs::read_to_string(source.join("Cargo.toml"))
        .context("reading config-template/Cargo.toml")?;
    let locus = root.join("crates").join("locus");
    let manifest = local_manifest(
        &manifest,
        locus.to_str().context("workspace path is not UTF-8")?,
    )?;

    let dir = env::temp_dir().join(format!("locus-template-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    copy_dir(&source, &dir, &["target", "Cargo.lock"])?;
    fs::write(dir.join("Cargo.toml"), manifest).context("writing the template manifest")?;
    fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock"))
        .context("copying Cargo.lock so the template builds the pinned versions")?;

    let result = test(&root, &dir);
    let cleanup = fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()));
    result.and(cleanup)
}

fn local_manifest(manifest: &str, locus: &str) -> Result<String> {
    let mut found = false;
    let lines: Vec<String> = manifest
        .lines()
        .map(|line| {
            if line.starts_with("locus = ") && line.contains(&format!("git = \"{REPO}\"")) {
                found = true;
                format!("locus = {{ path = {locus:?} }}")
            } else {
                line.to_owned()
            }
        })
        .collect();
    if !found {
        bail!("config-template/Cargo.toml must have a `locus = {{ git = \"{REPO}\", .. }}` line");
    }
    Ok(lines.join("\n") + "\n")
}

fn test(root: &Path, dir: &Path) -> Result<()> {
    let manifest = dir.join("Cargo.toml");
    let manifest = manifest.to_str().context("temp path is not UTF-8")?;
    let target = root.join("target").join("template");
    for args in [
        vec!["fmt", "--check", "--manifest-path", manifest],
        vec!["test", "--manifest-path", manifest],
    ] {
        println!("$ cargo {}", args.join(" "));
        let status = Command::new(crate::cargo_bin())
            .args(&args)
            .env("CARGO_TARGET_DIR", &target)
            .status()
            .with_context(|| format!("spawning cargo {}", args[0]))?;
        if !status.success() {
            bail!("config-template: cargo {} failed ({status})", args[0]);
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path, skip: &[&str]) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if skip.iter().any(|s| name == *s) {
            continue;
        }
        let dest: PathBuf = to.join(&name);
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dest, &[])?;
        } else {
            fs::copy(entry.path(), &dest)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}
