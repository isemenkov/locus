#![allow(clippy::unwrap_used, reason = "tests")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn launcher() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/locus-session")
}

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A home with a fake compositor that records how it was started, and a
/// `bin` directory for fake tools; `PATH` holds nothing else.
struct Session {
    dir: tempfile::TempDir,
}

impl Session {
    fn new() -> Self {
        let session = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir(session.path("bin")).unwrap();
        std::fs::create_dir(session.path("run")).unwrap();
        session
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// A compositor at `rel` that appends its argv and bus to `ran`, then
    /// prints a line.
    fn compositor(&self, rel: &str) -> PathBuf {
        let path = self.path(rel);
        let ran = self.path("ran");
        script(
            &path,
            &format!(
                "printf '%s %s bus=%s\\n' \"$0\" \"$*\" \"${{DBUS_SESSION_BUS_ADDRESS:-none}}\" >> '{}'\n\
                 echo compositor output",
                ran.display()
            ),
        );
        path
    }

    /// A tool on `PATH` that logs itself and runs what follows its `--`.
    fn tool(&self, name: &str, env: &str) {
        let ran = self.path("ran");
        script(
            &self.path(&format!("bin/{name}")),
            &format!(
                "echo \"{name} $*\" >> '{}'\n\
                 while [ \"$1\" != -- ]; do shift; done\nshift\n{env} exec \"$@\"",
                ran.display()
            ),
        );
    }

    fn run(&self, env: &[(&str, &Path)]) -> Output {
        let mut command = Command::new("/bin/sh");
        command
            .arg(launcher())
            .arg("--flag")
            .env_clear()
            .env("PATH", self.path("bin"))
            .env("HOME", self.dir.path())
            .env("XDG_RUNTIME_DIR", self.path("run"));
        for (key, value) in env {
            command.env(key, value);
        }
        command.output().unwrap()
    }

    fn ran(&self) -> String {
        std::fs::read_to_string(self.path("ran")).unwrap_or_default()
    }
}

#[test]
fn without_a_bus_the_launcher_starts_one_and_logs_to_the_journal() {
    let s = Session::new();
    let bin = s.compositor("locus-test");
    s.tool("systemd-cat", "");
    s.tool("dbus-run-session", "DBUS_SESSION_BUS_ADDRESS=unix:fake");
    let output = s.run(&[("LOCUS_BIN", &bin)]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        s.ran(),
        format!(
            "dbus-run-session -- systemd-cat -t locus -- {0} --flag\n\
             systemd-cat -t locus -- {0} --flag\n\
             {0} --flag bus=unix:fake\n",
            bin.display()
        )
    );
}

#[test]
fn with_a_bus_and_no_journal_output_goes_to_the_runtime_dir() {
    let s = Session::new();
    let bin = s.compositor("locus-test");
    s.tool("dbus-run-session", "");
    let output = s.run(&[
        ("LOCUS_BIN", &bin),
        ("DBUS_SESSION_BUS_ADDRESS", Path::new("unix:existing")),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        s.ran(),
        format!("{} --flag bus=unix:existing\n", bin.display())
    );
    assert_eq!(
        std::fs::read_to_string(s.path("run/locus.log")).unwrap(),
        "compositor output\n"
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[test]
fn the_compiled_config_wins_over_an_installed_locus() {
    let s = Session::new();
    let config = s.compositor("config/locus/target/release/my-locus");
    s.compositor("bin/locus");
    let output = s.run(&[
        ("XDG_CONFIG_HOME", &s.path("config")),
        ("DBUS_SESSION_BUS_ADDRESS", Path::new("unix:existing")),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        s.ran().starts_with(&format!("{} --flag", config.display())),
        "{}",
        s.ran()
    );
}

#[test]
fn an_installed_locus_and_cargo_bin_are_found_without_path() {
    let s = Session::new();
    let installed = s.compositor(".cargo/bin/locus");
    let output = s.run(&[("DBUS_SESSION_BUS_ADDRESS", Path::new("unix:existing"))]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        s.ran(),
        format!("{} --flag bus=unix:existing\n", installed.display())
    );
}

#[test]
fn no_compositor_fails_with_127() {
    let s = Session::new();
    let output = s.run(&[]);
    assert_eq!(output.status.code(), Some(127));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("no compositor"),
        "{output:?}"
    );
}
