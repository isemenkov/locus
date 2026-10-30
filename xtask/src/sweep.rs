use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

const STAMP: &str = ".locus-toolchain";

/// Empties the target dir when the Rust release that last built into it
/// differs from the current one: artifacts of another toolchain are never
/// reused, only left to fill the disk.
pub(crate) fn run() -> Result<()> {
    sweep(&crate::target_dir(), &release()?).map(drop)
}

fn release() -> Result<String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .context("spawning rustc -vV")?;
    if !output.status.success() {
        bail!("rustc -vV failed ({})", output.status);
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("release: "))
        .map(str::to_owned)
        .context("rustc -vV printed no release line")
}

fn sweep(target: &Path, release: &str) -> Result<bool> {
    let stamp = target.join(STAMP);
    let previous = fs::read_to_string(&stamp).ok();
    if previous.as_deref().map(str::trim) == Some(release) {
        return Ok(false);
    }
    fs::create_dir_all(target).with_context(|| format!("creating {}", target.display()))?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(target).with_context(|| format!("reading {}", target.display()))? {
        let entry = entry?;
        if entry.file_name() != STAMP {
            entries.push(entry);
        }
    }
    let swept = !entries.is_empty();
    if swept {
        let built_with = previous.as_deref().map_or_else(
            || "an unknown Rust".to_owned(),
            |r| format!("Rust {}", r.trim()),
        );
        println!(
            "Emptying {}: it holds artifacts of {built_with}, this build uses Rust {release}",
            target.display()
        );
        for entry in entries {
            let path = entry.path();
            let removed = if entry.file_type()?.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            removed.with_context(|| format!("removing {}", path.display()))?;
        }
    }
    fs::write(&stamp, format!("{release}\n"))
        .with_context(|| format!("writing {}", stamp.display()))?;
    Ok(swept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artifact(target: &Path) -> std::path::PathBuf {
        let deps = target.join("debug").join("deps");
        fs::create_dir_all(&deps).unwrap();
        let file = deps.join("liblocus.rlib");
        fs::write(&file, "x").unwrap();
        file
    }

    fn stamp(target: &Path) -> String {
        fs::read_to_string(target.join(STAMP)).unwrap()
    }

    #[test]
    fn missing_stamp_sweeps() {
        let dir = tempfile::tempdir().unwrap();
        let file = artifact(dir.path());
        assert!(sweep(dir.path(), "1.99.1").unwrap());
        assert!(!file.exists());
        assert!(!dir.path().join("debug").exists());
        assert_eq!(stamp(dir.path()), "1.99.1\n");
    }

    #[test]
    fn equal_stamp_keeps_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let file = artifact(dir.path());
        fs::write(dir.path().join(STAMP), "1.99.1\n").unwrap();
        assert!(!sweep(dir.path(), "1.99.1").unwrap());
        assert!(file.exists());
    }

    #[test]
    fn different_stamp_sweeps_and_writes_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = artifact(dir.path());
        fs::write(dir.path().join(STAMP), "1.99.0\n").unwrap();
        assert!(sweep(dir.path(), "1.99.1").unwrap());
        assert!(!file.exists());
        assert_eq!(stamp(dir.path()), "1.99.1\n");
    }

    #[test]
    fn empty_target_only_writes_stamp() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!sweep(dir.path(), "1.99.1").unwrap());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(stamp(dir.path()), "1.99.1\n");
    }

    #[test]
    fn missing_target_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        sweep(&target, "1.99.1").unwrap();
        assert_eq!(stamp(&target), "1.99.1\n");
    }
}
