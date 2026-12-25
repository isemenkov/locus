use locus_compositor::{
    BackendChoice, ClientSpec, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec, XwaylandSpec,
};
use tracing::{info, warn};

/// Which backend runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Winit,
    Udev,
    Headless,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Winit => "winit",
            Self::Udev => "udev",
            Self::Headless => "headless",
        }
    }

    fn compiled(self) -> bool {
        match self {
            Self::Winit => cfg!(feature = "winit"),
            Self::Udev => cfg!(feature = "udev"),
            Self::Headless => true,
        }
    }
}

/// `LOCUS_BACKEND` names the backend; without it, a session inside
/// another one (`WAYLAND_DISPLAY` or `DISPLAY` set) is nested in winit and
/// anything else takes the hardware. A backend that is not compiled in
/// falls back to the other GPU backend, then to headless.
pub(crate) fn pick(requested: Option<&str>, nested: bool, compiled: impl Fn(Kind) -> bool) -> Kind {
    let wanted = match requested {
        Some("winit") => Some(Kind::Winit),
        Some("udev") => Some(Kind::Udev),
        Some("headless") => Some(Kind::Headless),
        Some(other) => {
            warn!(
                other,
                "LOCUS_BACKEND is not winit, udev or headless; ignored"
            );
            None
        }
        None => None,
    };
    let preferred = wanted.unwrap_or(if nested { Kind::Winit } else { Kind::Udev });
    let order = match preferred {
        Kind::Winit => [Kind::Winit, Kind::Udev, Kind::Headless],
        Kind::Udev => [Kind::Udev, Kind::Winit, Kind::Headless],
        Kind::Headless => [Kind::Headless, Kind::Headless, Kind::Headless],
    };
    let kind = order
        .into_iter()
        .find(|&kind| compiled(kind))
        .unwrap_or(Kind::Headless);
    if kind != preferred {
        info!(
            wanted = preferred.name(),
            using = kind.name(),
            "backend not compiled in; falling back"
        );
    }
    kind
}

/// The backend this process runs on, from its environment.
pub(crate) fn from_env() -> (Kind, BackendChoice) {
    let set = |var| std::env::var_os(var).is_some_and(|v| !v.is_empty());
    let requested = std::env::var("LOCUS_BACKEND").ok();
    let kind = pick(
        requested.as_deref(),
        set("WAYLAND_DISPLAY") || set("DISPLAY"),
        Kind::compiled,
    );
    let choice = match kind {
        #[cfg(feature = "winit")]
        Kind::Winit => BackendChoice::Winit,
        #[cfg(feature = "udev")]
        Kind::Udev => BackendChoice::Udev,
        _ => BackendChoice::Headless(HeadlessSpec {
            outputs: vec![OutputSpec::new("headless-1", 1920, 1080)],
            socket: SocketSpec::Auto,
            ipc: IpcSpec::Auto,
            bar: ClientSpec::Auto,
            wallpaper: ClientSpec::Auto,
            polkit: ClientSpec::Auto,
            secrets: ClientSpec::Auto,
            greeter: ClientSpec::Auto,
            lock: ClientSpec::Auto,
            xwayland: XwaylandSpec::Auto,
            x11_dir: None,
        }),
    };
    (kind, choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Case<'a> = (
        &'a str,
        Option<&'a str>,
        bool,
        &'a dyn Fn(Kind) -> bool,
        Kind,
    );

    #[test]
    fn selection_table() {
        let all = |_| true;
        let no_udev = |k| k != Kind::Udev;
        let no_winit = |k| k != Kind::Winit;
        let headless_only = |k| k == Kind::Headless;
        let cases: [Case; 11] = [
            ("tty", None, false, &all, Kind::Udev),
            ("nested", None, true, &all, Kind::Winit),
            ("env beats nested", Some("udev"), true, &all, Kind::Udev),
            ("env beats tty", Some("winit"), false, &all, Kind::Winit),
            (
                "headless asked",
                Some("headless"),
                false,
                &all,
                Kind::Headless,
            ),
            ("unknown name ignored", Some("x11"), true, &all, Kind::Winit),
            ("tty without udev", None, false, &no_udev, Kind::Winit),
            ("nested without winit", None, true, &no_winit, Kind::Udev),
            (
                "udev asked, not built",
                Some("udev"),
                false,
                &no_udev,
                Kind::Winit,
            ),
            ("nothing built", None, false, &headless_only, Kind::Headless),
            (
                "winit asked, only headless",
                Some("winit"),
                true,
                &headless_only,
                Kind::Headless,
            ),
        ];
        for (case, requested, nested, compiled, expected) in cases {
            assert_eq!(pick(requested, nested, compiled), expected, "{case}");
        }
    }
}
