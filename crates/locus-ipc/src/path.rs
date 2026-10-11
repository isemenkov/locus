use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Set in every process Locus spawns: the IPC socket's path.
pub const SOCKET_ENV: &str = "LOCUS_SOCKET";

/// `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock`. A `WAYLAND_DISPLAY`
/// that is a path contributes its file name.
#[must_use]
pub fn socket_path(runtime_dir: &Path, wayland_display: &OsStr) -> PathBuf {
    let display = Path::new(wayland_display);
    let name = if display.components().count() > 1 {
        display.file_name().unwrap_or(wayland_display)
    } else {
        wayland_display
    };
    let mut file = name.to_os_string();
    file.push(".sock");
    runtime_dir.join("locus").join(file)
}

/// Where a client connects: `explicit` (a `--socket` flag), else
/// `LOCUS_SOCKET`, else [`socket_path`] from `XDG_RUNTIME_DIR` and
/// `WAYLAND_DISPLAY`. `env` reads a variable; empty values count as unset.
#[must_use]
pub fn resolve(explicit: Option<&Path>, env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    let var = |name: &str| env(name).filter(|value| !value.is_empty());
    if let Some(path) = var(SOCKET_ENV) {
        return Some(path.into());
    }
    let runtime = var("XDG_RUNTIME_DIR")?;
    let display = var("WAYLAND_DISPLAY")?;
    Some(socket_path(Path::new(&runtime), &display))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn socket_path_uses_display_name() {
        let runtime = Path::new("/run/user/1000");
        assert_eq!(
            socket_path(runtime, OsStr::new("wayland-1")),
            Path::new("/run/user/1000/locus/wayland-1.sock")
        );
        assert_eq!(
            socket_path(runtime, OsStr::new("/tmp/nested/wayland-7")),
            Path::new("/run/user/1000/locus/wayland-7.sock")
        );
    }

    #[test]
    fn resolve_order() {
        let all = env(&[
            ("LOCUS_SOCKET", "/s/locus.sock"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("WAYLAND_DISPLAY", "wayland-2"),
        ]);
        assert_eq!(
            resolve(Some(Path::new("/flag.sock")), &all),
            Some("/flag.sock".into())
        );
        assert_eq!(resolve(None, &all), Some("/s/locus.sock".into()));
        let derived = env(&[
            ("LOCUS_SOCKET", ""),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("WAYLAND_DISPLAY", "wayland-2"),
        ]);
        assert_eq!(
            resolve(None, derived),
            Some("/run/user/1000/locus/wayland-2.sock".into())
        );
        assert_eq!(resolve(None, env(&[("XDG_RUNTIME_DIR", "/run")])), None);
        assert_eq!(
            resolve(None, env(&[("WAYLAND_DISPLAY", "wayland-0")])),
            None
        );
    }
}
