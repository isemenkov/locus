use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const BINARIES: [&str; 8] = [
    "locus",
    "locus-bar",
    "locus-wallpaper",
    "locus-polkit",
    "locus-secrets",
    "locus-greeter",
    "locus-lock",
    "locusctl",
];

/// One installed file: where it comes from, where it goes under the
/// prefix, and its mode.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    pub(crate) mode: u32,
}

/// Everything `install` puts under the prefix, with binaries from
/// `release`.
pub(crate) fn items(root: &Path, release: &Path) -> Vec<Item> {
    let item = |from: PathBuf, to: &str, mode| Item {
        from,
        to: PathBuf::from(to),
        mode,
    };
    let mut items: Vec<Item> = BINARIES
        .iter()
        .map(|bin| item(release.join(bin), &format!("bin/{bin}"), 0o755))
        .collect();
    let dist = root.join("dist");
    items.extend([
        item(dist.join("locus-session"), "bin/locus-session", 0o755),
        item(
            dist.join("locus-greeter-session"),
            "bin/locus-greeter-session",
            0o755,
        ),
        item(dist.join("greetd.toml"), "share/locus/greetd.toml", 0o644),
        item(
            dist.join("locus.desktop"),
            "share/wayland-sessions/locus.desktop",
            0o644,
        ),
        item(
            dist.join("locus-portals.conf"),
            "share/xdg-desktop-portal/locus-portals.conf",
            0o644,
        ),
        item(root.join("LICENSE"), "share/licenses/locus/LICENSE", 0o644),
    ]);
    items
}

/// Copies `items` under `base` (destdir and prefix joined), creating
/// directories `0755`.
pub(crate) fn place(items: &[Item], base: &Path) -> Result<()> {
    for item in items {
        let to = base.join(&item.to);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        fs::copy(&item.from, &to)
            .with_context(|| format!("copying {} to {}", item.from.display(), to.display()))?;
        fs::set_permissions(&to, fs::Permissions::from_mode(item.mode))
            .with_context(|| format!("setting the mode of {}", to.display()))?;
        println!("{:o} {}", item.mode, to.display());
    }
    Ok(())
}

/// `base` for `prefix` under `destdir`: `destdir` + `prefix` without its
/// leading `/`.
pub(crate) fn base(prefix: &Path, destdir: Option<&Path>) -> Result<PathBuf> {
    if !prefix.is_absolute() {
        bail!("--prefix must be absolute, not {}", prefix.display());
    }
    Ok(match destdir {
        Some(destdir) => destdir.join(prefix.strip_prefix("/").unwrap_or(prefix)),
        None => prefix.to_path_buf(),
    })
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    let mut prefix = PathBuf::from("/usr/local");
    let mut destdir = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .map(PathBuf::from)
                .with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--prefix" => prefix = value()?,
            "--destdir" => destdir = Some(value()?),
            other => {
                bail!("usage: cargo xtask install [--prefix DIR] [--destdir DIR] (not {other})")
            }
        }
    }
    let root = env::current_dir().context("reading workspace root")?;
    let mut build = vec!["build", "--release", "--locked"];
    for bin in BINARIES {
        build.extend(["-p", bin]);
    }
    crate::cargo(&build)?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let base = base(&prefix, destdir.as_deref())?;
    place(&items(&root, &target.join("release")), &base)
}

/// `desktop-file-validate` on the session entry and `shellcheck` on the
/// launchers of the session and the login screen, the Arch PKGBUILD and
/// install script, and `ci/hetzner.sh`, each when installed. The entry's
/// `DesktopNames` is not in the desktop entry spec but is what display
/// managers read the desktop name from, so that one complaint is expected.
pub(crate) fn lint_dist() -> Result<()> {
    match Command::new("desktop-file-validate")
        .arg("dist/locus.desktop")
        .output()
    {
        Ok(output) => {
            let report = String::from_utf8_lossy(&output.stdout);
            let problems: Vec<&str> = report
                .lines()
                .filter(|line| !line.contains("key \"DesktopNames\""))
                .collect();
            if !problems.is_empty() {
                bail!("dist/locus.desktop:\n{}", problems.join("\n"));
            }
            println!("dist: locus.desktop valid");
        }
        Err(_) => println!("dist: desktop-file-validate not installed; locus.desktop not checked"),
    }
    for script in [
        "dist/locus-session",
        "dist/locus-greeter-session",
        "dist/arch/PKGBUILD",
        "dist/arch/locus.install",
        "ci/hetzner.sh",
    ] {
        match Command::new("shellcheck").arg(script).status() {
            Ok(status) if status.success() => println!("{script} passes shellcheck"),
            Ok(status) => bail!("shellcheck {script} failed ({status})"),
            Err(_) => println!("shellcheck not installed; {script} not checked"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn install_lays_out_the_tree_with_modes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let release = scratch.path().join("release");
        fs::create_dir(&release).unwrap();
        for bin in BINARIES {
            fs::write(release.join(bin), bin).unwrap();
        }
        let destdir = scratch.path().join("pkg");
        let base = base(Path::new("/usr"), Some(&destdir)).unwrap();
        assert_eq!(base, destdir.join("usr"));
        place(&items(root, &release), &base).unwrap();

        let mut tree = Vec::new();
        let mut stack = vec![destdir.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
                    let rel = path.strip_prefix(&destdir).unwrap().display().to_string();
                    tree.push(format!("{mode:o} {rel}"));
                }
            }
        }
        tree.sort();
        assert_eq!(
            tree,
            [
                "644 usr/share/licenses/locus/LICENSE",
                "644 usr/share/locus/greetd.toml",
                "644 usr/share/wayland-sessions/locus.desktop",
                "644 usr/share/xdg-desktop-portal/locus-portals.conf",
                "755 usr/bin/locus",
                "755 usr/bin/locus-bar",
                "755 usr/bin/locus-greeter",
                "755 usr/bin/locus-greeter-session",
                "755 usr/bin/locus-lock",
                "755 usr/bin/locus-polkit",
                "755 usr/bin/locus-secrets",
                "755 usr/bin/locus-session",
                "755 usr/bin/locus-wallpaper",
                "755 usr/bin/locusctl",
            ]
        );
        assert_eq!(
            fs::read_to_string(destdir.join("usr/bin/locus-bar")).unwrap(),
            "locus-bar"
        );
    }

    #[test]
    fn the_prefix_must_be_absolute() {
        assert!(base(Path::new("usr"), None).is_err());
        assert_eq!(
            base(Path::new("/opt/locus"), None).unwrap(),
            Path::new("/opt/locus")
        );
    }
}
