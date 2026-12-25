#![forbid(unsafe_code)]
//! Composition root: validates a [`Config`] and runs the compositor on it.
//!
//! A user config is a small binary crate:
//!
//! ```no_run
//! use locus::prelude::*;
//!
//! fn main() -> std::process::ExitCode {
//!     locus::run(config())
//! }
//!
//! fn config() -> Config {
//!     Config::builder()
//!         .workspaces(9)
//!         .label(1, "web")
//!         .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
//!         .rule(Rule::app_id("firefox").workspace(1).example_match("firefox"))
//!         .build()
//! }
//! ```

use std::ffi::OsString;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{BufWriter, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use locus_compositor::{Compositor, CompositorError, LogControl};
use locus_config::{Config, ValidConfig};
use locus_core::SystemClock;
use tracing::{error, warn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry, fmt, reload};

pub mod prelude;

mod backend;
mod default;

pub use default::default_config;
pub use locus_config as config;

/// Validates `config` and runs the compositor until it quits.
///
/// An invalid config prints every problem to stderr and fails without
/// starting anything. Logging goes to stderr, filtered by `RUST_LOG`
/// (default `locus=info`) until `locusctl debug log` replaces the filter.
///
/// The backend is `LOCUS_BACKEND` (`winit`, `udev` or `headless`); without
/// it, Locus inside another session (`WAYLAND_DISPLAY` or `DISPLAY` set)
/// opens a winit window, and otherwise takes the hardware from the text
/// console it was started on (`udev`). A backend not compiled in falls
/// back to the other one, then to `headless`: no GPU, one 1920×1080
/// output. Either way `locus-bar` runs beside it, restarted when it exits,
/// if the config enables the bar and one is found (`LOCUS_BAR`, next to
/// this executable, or on `PATH`), and likewise `locus-wallpaper`
/// (`LOCUS_WALLPAPER`) if the config names a wallpaper image and
/// `locus-polkit` (`LOCUS_POLKIT`) unless the config turns it off.
/// `Action::Lock` runs `locus-lock` (`LOCUS_LOCK`). X11 apps
/// run through `xwayland-satellite` (`LOCUS_XWAYLAND_SATELLITE`, else on
/// `PATH`), started when the first one connects; children get its
/// `DISPLAY` unless the config turns `xwayland` off. A startup or runtime failure prints
/// `error[code]: message` and fails; a panic is logged with its location
/// (and a backtrace with `RUST_BACKTRACE`) before the default report.
///
/// `LOCUS_GREETER=1` runs the login screen instead of a session: only the
/// config's look, keyboard, input and outputs, no program and no binding
/// but the keyboard layout switches, and `locus-greeter`
/// (`LOCUS_GREETER_BIN`, found like the others). It returns once a user has
/// logged in, and fails when the login screen cannot run.
///
/// `LOCUS_RECORD=<path>` writes every window-management event of the
/// session to `path` (created `0600`, truncated) for `cargo xtask replay`.
/// The log contains window titles.
pub fn run(config: Config) -> ExitCode {
    let valid = match config.validate() {
        Ok(valid) => valid,
        Err(errors) => {
            let n = errors.errors().len();
            eprintln!("{errors}");
            eprintln!(
                "error: the configuration has {n} problem{}",
                if n == 1 { "" } else { "s" }
            );
            return ExitCode::FAILURE;
        }
    };
    let valid = if greeter_mode(|name| std::env::var_os(name)) {
        valid.for_greeter()
    } else {
        valid
    };
    let filter = init_tracing();
    install_panic_hook();
    let (kind, choice) = backend::from_env();
    let log = std::env::var_os("LOCUS_RECORD")
        .filter(|path| !path.is_empty())
        .and_then(|path| open_log(&PathBuf::from(path)));
    match start(valid, choice, log, filter) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error[{}]: {err}", err.code());
            if kind == backend::Kind::Winit && err.code() == "backend" {
                eprintln!(
                    "note: started from a text console with DISPLAY or WAYLAND_DISPLAY left \
                     in the environment? Run with LOCUS_BACKEND=udev"
                );
            }
            ExitCode::FAILURE
        }
    }
}

fn greeter_mode(var: impl Fn(&str) -> Option<OsString>) -> bool {
    var("LOCUS_GREETER").is_some_and(|value| value == "1")
}

fn start(
    valid: ValidConfig,
    backend: locus_compositor::BackendChoice,
    log: Option<Box<dyn Write>>,
    filter: Option<ReloadFilter>,
) -> Result<(), CompositorError> {
    let mut compositor = match log {
        Some(log) => Compositor::recording(valid, backend, Box::new(SystemClock), log)?,
        None => Compositor::new(valid, backend)?,
    };
    if let Some(filter) = filter {
        compositor.set_log_control(Box::new(filter));
    }
    compositor.autostart();
    compositor.run()
}

/// Installs the stderr subscriber; `None` when one is already installed.
fn init_tracing() -> Option<ReloadFilter> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("locus=info"));
    let (filter, handle) = reload::Layer::new(filter);
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr))
        .try_init()
        .ok()?;
    Some(ReloadFilter(handle))
}

/// The installed subscriber's filter, replaced in place.
struct ReloadFilter(reload::Handle<EnvFilter, Registry>);

impl LogControl for ReloadFilter {
    fn filter(&self) -> String {
        self.0.with_current(ToString::to_string).unwrap_or_default()
    }

    fn set_filter(&mut self, filter: &str) -> Result<(), String> {
        let filter = EnvFilter::try_new(filter).map_err(|err| err.to_string())?;
        self.0.reload(filter).map_err(|err| err.to_string())
    }
}

/// The event log at `path`, readable by its owner only; `None` (and a
/// warning) when it cannot be created.
fn open_log(path: &Path) -> Option<Box<dyn Write>> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|file: File| {
            file.set_permissions(Permissions::from_mode(0o600))?;
            Ok(file)
        });
    match file {
        Ok(file) => {
            warn!(
                "recording wm events to {}; the log contains window titles",
                path.display()
            );
            Some(Box::new(BufWriter::new(file)))
        }
        Err(err) => {
            warn!(%err, path = %path.display(), "LOCUS_RECORD not opened; not recording");
            None
        }
    }
}

/// Logs a panic through `tracing` (so it reaches the journal with the rest
/// of the session) before the default hook prints it. The event log needs
/// no flush: every line is flushed as it is written.
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(String::new, ToString::to_string);
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let backtrace = std::backtrace::Backtrace::capture();
        if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
            error!(%location, "panic: {message}\n{backtrace}");
        } else {
            error!(%location, "panic: {message}");
        }
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_1_selects_the_login_screen() {
        for (value, greeter) in [
            (Some("1"), true),
            (Some("0"), false),
            (Some(""), false),
            (None, false),
        ] {
            let var = |name: &str| {
                assert_eq!(name, "LOCUS_GREETER");
                value.map(OsString::from)
            };
            assert_eq!(greeter_mode(var), greeter, "{value:?}");
        }
    }

    #[test]
    fn reload_filter_replaces_valid_filters_only() {
        let (layer, handle) = reload::Layer::new(EnvFilter::new("locus=info"));
        let mut control = ReloadFilter(handle);
        assert_eq!(control.filter(), "locus=info");
        control.set_filter("locus_compositor=debug").unwrap();
        assert_eq!(control.filter(), "locus_compositor=debug");
        assert!(control.set_filter("locus=nonsense[").is_err());
        assert_eq!(control.filter(), "locus_compositor=debug");
        drop(layer);
    }
}
