use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Stdio};

use locus_core::Command;
use locus_ipc::SOCKET_ENV;
use tracing::{error, info, warn};

/// Variables from the environment Locus was started in that would connect
/// a child to the host instead of this session. `DISPLAY` is the session's
/// own when it has one.
const HOST_ONLY: [&str; 1] = ["WAYLAND_SOCKET"];

/// The desktop name portals and toolkits look for.
pub(crate) const DESKTOP: &str = "locus";

/// What a child is connected to.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Session<'a> {
    /// The Wayland socket; `None` when Locus listens on none.
    pub(crate) socket: Option<&'a OsStr>,
    /// The IPC socket; `None` when there is none.
    pub(crate) ipc: Option<&'a Path>,
    /// The X display (`:N`); `None` without X11 apps.
    pub(crate) display: Option<&'a OsStr>,
    /// An `xdg_activation_v1` token for the child's first window.
    pub(crate) activation: Option<&'a str>,
}

/// Starts `command` in its own process group, connected to `session`:
/// `WAYLAND_DISPLAY`, `LOCUS_SOCKET`, `DISPLAY` and the activation token
/// are set,
/// or removed when absent; `XDG_CURRENT_DESKTOP` and `XDG_SESSION_TYPE`
/// name this session.
pub(crate) fn spawn(command: &Command, session: Session<'_>) -> Option<Child> {
    spawn_with(command, session, Stdio::null(), None)
}

/// [`spawn`] with `stdin` instead of `/dev/null`.
/// `stdout` `None` inherits the compositor's.
pub(crate) fn spawn_with(
    command: &Command,
    session: Session<'_>,
    stdin: Stdio,
    stdout: Option<Stdio>,
) -> Option<Child> {
    let argv: Vec<&str> = std::iter::once(command.program())
        .chain(command.args().iter().map(String::as_str))
        .collect();
    let mut process = process(command, session);
    process.stdin(stdin);
    if let Some(stdout) = stdout {
        process.stdout(stdout);
    }
    match process.spawn() {
        Ok(child) => {
            info!(?argv, pid = child.id(), "spawned");
            Some(child)
        }
        Err(err) => {
            error!(?argv, %err, "spawn failed");
            None
        }
    }
}

/// What `dbus-update-activation-environment` gets, so D-Bus activated
/// services (`xdg-desktop-portal-wlr`) find this session; `DISPLAY` too
/// when the session has one.
#[cfg_attr(
    not(feature = "udev"),
    allow(dead_code, reason = "only a session on hardware exports it")
)]
const ACTIVATION_ENV: [&str; 4] = [
    "WAYLAND_DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    SOCKET_ENV,
];

#[cfg_attr(
    not(feature = "udev"),
    allow(dead_code, reason = "only a session on hardware exports it")
)]
fn activation_argv(session: Session<'_>) -> Vec<&'static str> {
    let mut argv = vec!["dbus-update-activation-environment", "--systemd"];
    argv.extend(ACTIVATION_ENV);
    if session.display.is_some() {
        argv.push("DISPLAY");
    }
    argv
}

/// Exports this session's variables to the D-Bus and systemd user
/// activation environment. Without the tool there is nothing to do.
#[cfg_attr(
    not(feature = "udev"),
    allow(dead_code, reason = "only a session on hardware exports it")
)]
pub(crate) fn update_activation_environment(session: Session<'_>) -> Option<Child> {
    let command = Command::new(activation_argv(session)).ok()?;
    match process(&command, session).spawn() {
        Ok(child) => {
            info!(pid = child.id(), "activation environment updated");
            Some(child)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            info!("dbus-update-activation-environment not found; portals may not start");
            None
        }
        Err(err) => {
            warn!(%err, "activation environment not updated");
            None
        }
    }
}

fn process(command: &Command, session: Session<'_>) -> std::process::Command {
    let mut process = std::process::Command::new(command.program());
    process
        .args(command.args())
        .process_group(0)
        .stdin(Stdio::null());
    for name in HOST_ONLY {
        process.env_remove(name);
    }
    match session.socket {
        Some(socket) => process.env("WAYLAND_DISPLAY", socket),
        None => process.env_remove("WAYLAND_DISPLAY"),
    };
    match session.ipc {
        Some(path) => process.env(SOCKET_ENV, path),
        None => process.env_remove(SOCKET_ENV),
    };
    match session.display {
        Some(display) => process.env("DISPLAY", display),
        None => process.env_remove("DISPLAY"),
    };
    for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        match session.activation {
            Some(token) => process.env(name, token),
            None => process.env_remove(name),
        };
    }
    process
        .env("XDG_CURRENT_DESKTOP", DESKTOP)
        .env("XDG_SESSION_TYPE", "wayland");
    process
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;

    use super::*;

    fn env(socket: Option<&str>, ipc: Option<&str>) -> HashMap<OsString, Option<OsString>> {
        session_env(Session {
            socket: socket.map(OsStr::new),
            ipc: ipc.map(Path::new),
            ..Session::default()
        })
    }

    fn session_env(session: Session<'_>) -> HashMap<OsString, Option<OsString>> {
        let command = Command::new(["true"]).unwrap();
        process(&command, session)
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(OsStr::to_owned)))
            .collect()
    }

    #[test]
    fn host_display_never_leaks_and_the_session_display_wins() {
        for (socket, ipc) in [(None, None), (Some("wayland-2"), Some("/run/l.sock"))] {
            let vars = env(socket, ipc);
            assert_eq!(vars.get(OsStr::new("DISPLAY")), Some(&None));
            assert_eq!(vars.get(OsStr::new("WAYLAND_SOCKET")), Some(&None));
        }
        let vars = session_env(Session {
            display: Some(OsStr::new(":3")),
            ..Session::default()
        });
        assert_eq!(vars.get(OsStr::new("DISPLAY")), Some(&Some(":3".into())));
        assert_eq!(vars.get(OsStr::new("WAYLAND_SOCKET")), Some(&None));
    }

    #[test]
    fn the_activation_environment_names_display_only_when_set() {
        let argv = activation_argv(Session::default());
        assert!(!argv.contains(&"DISPLAY"));
        assert!(argv.contains(&"WAYLAND_DISPLAY"));
        let argv = activation_argv(Session {
            display: Some(OsStr::new(":0")),
            ..Session::default()
        });
        assert_eq!(argv.last(), Some(&"DISPLAY"));
    }

    #[test]
    fn children_get_this_session() {
        let vars = env(Some("wayland-2"), Some("/run/l.sock"));
        assert_eq!(
            vars.get(OsStr::new("WAYLAND_DISPLAY")),
            Some(&Some("wayland-2".into()))
        );
        assert_eq!(
            vars.get(OsStr::new("LOCUS_SOCKET")),
            Some(&Some("/run/l.sock".into()))
        );
        let vars = env(None, None);
        assert_eq!(vars.get(OsStr::new("WAYLAND_DISPLAY")), Some(&None));
        assert_eq!(vars.get(OsStr::new("LOCUS_SOCKET")), Some(&None));
    }

    #[test]
    fn children_get_an_activation_token_and_the_desktop() {
        let vars = session_env(Session {
            activation: Some("tok"),
            ..Session::default()
        });
        for name in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
            assert_eq!(
                vars.get(OsStr::new(name)),
                Some(&Some("tok".into())),
                "{name}"
            );
        }
        assert_eq!(
            vars.get(OsStr::new("XDG_CURRENT_DESKTOP")),
            Some(&Some("locus".into()))
        );
        assert_eq!(
            vars.get(OsStr::new("XDG_SESSION_TYPE")),
            Some(&Some("wayland".into()))
        );
        let vars = env(None, None);
        assert_eq!(vars.get(OsStr::new("XDG_ACTIVATION_TOKEN")), Some(&None));
        assert_eq!(vars.get(OsStr::new("DESKTOP_STARTUP_ID")), Some(&None));
    }
}
