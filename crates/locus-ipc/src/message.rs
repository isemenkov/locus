use locus_core::{
    LayoutKind, OutputId, OutputInfo, OutputName, ScratchpadName, ScratchpadStatus, StateChange,
    StateSnapshot, TrackSnapshot, WindowId, WorkspaceId, WorkspaceNumber, WorkspaceSnapshot,
};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{IpcError, Topic};

/// Server → client: a reply (echoing the request's id) or an event (no id).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Message {
    Version {
        protocol: u32,
        compositor: String,
    },
    State {
        state: StateSnapshot,
        /// `None` when this session has no X display.
        #[serde(default)]
        xwayland: Option<XwaylandStatus>,
        /// `None` before the keyboard has a keymap.
        #[serde(default)]
        keyboard: Option<KeyboardLayout>,
        /// Every `xdg_toplevel` the compositor holds, placed or not.
        #[serde(default)]
        toplevels: Vec<ToplevelStatus>,
        /// A screen locker holds the session.
        #[serde(default)]
        locked: bool,
    },
    Workspaces {
        workspaces: Vec<WorkspaceSnapshot>,
    },
    Windows {
        windows: Vec<WindowInfo>,
    },
    Ok,
    /// The connection's topics after a `subscribe` or `unsubscribe`.
    Subscribed {
        topics: Vec<Topic>,
    },
    Error(IpcError),
    Event {
        event: Event,
    },
    /// Every bar text that is set, by name.
    BarTexts {
        texts: BTreeMap<String, String>,
    },
    /// The reply to `frame_stats`, outputs in connection order.
    FrameStats {
        outputs: Vec<OutputFrameStats>,
    },
    /// The log filter in effect after a `log_filter` request.
    LogFilter {
        filter: String,
    },
}

/// A change pushed to subscribers: a state transition, mirroring
/// [`StateChange`] variant for variant, or a bar text set over IPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    WorkspaceFocused {
        workspace: WorkspaceId,
    },
    LayoutChanged {
        workspace: WorkspaceId,
        layout: LayoutKind,
    },
    FocusChanged {
        window: Option<WindowId>,
    },
    TitleChanged {
        window: WindowId,
        title: Option<String>,
    },
    TrackChanged {
        workspace: WorkspaceId,
        track: TrackSnapshot,
    },
    ScratchpadChanged {
        name: ScratchpadName,
        status: ScratchpadStatus,
    },
    Urgent {
        window: WindowId,
    },
    OutputsChanged {
        outputs: Vec<OutputInfo>,
    },
    /// `None`: cleared.
    BarTextChanged {
        name: String,
        text: Option<String>,
    },
    KeyboardLayoutChanged {
        layout: KeyboardLayout,
    },
    /// A screen locker locked the session, or it was unlocked.
    LockChanged {
        locked: bool,
    },
}

impl Message {
    /// Every message's `type`, in declaration order.
    pub const TYPES: [&'static str; 11] = [
        "version",
        "state",
        "workspaces",
        "windows",
        "ok",
        "subscribed",
        "error",
        "event",
        "bar_texts",
        "frame_stats",
        "log_filter",
    ];

    /// Its `type` on the wire.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Version { .. } => "version",
            Self::State { .. } => "state",
            Self::Workspaces { .. } => "workspaces",
            Self::Windows { .. } => "windows",
            Self::Ok => "ok",
            Self::Subscribed { .. } => "subscribed",
            Self::Error(_) => "error",
            Self::Event { .. } => "event",
            Self::BarTexts { .. } => "bar_texts",
            Self::FrameStats { .. } => "frame_stats",
            Self::LogFilter { .. } => "log_filter",
        }
    }
}

impl Event {
    /// Every event's `type`, in declaration order.
    pub const TYPES: [&'static str; 11] = [
        "workspace_focused",
        "layout_changed",
        "focus_changed",
        "title_changed",
        "track_changed",
        "scratchpad_changed",
        "urgent",
        "outputs_changed",
        "bar_text_changed",
        "keyboard_layout_changed",
        "lock_changed",
    ];

    /// Its `type` on the wire.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::WorkspaceFocused { .. } => "workspace_focused",
            Self::LayoutChanged { .. } => "layout_changed",
            Self::FocusChanged { .. } => "focus_changed",
            Self::TitleChanged { .. } => "title_changed",
            Self::TrackChanged { .. } => "track_changed",
            Self::ScratchpadChanged { .. } => "scratchpad_changed",
            Self::Urgent { .. } => "urgent",
            Self::OutputsChanged { .. } => "outputs_changed",
            Self::BarTextChanged { .. } => "bar_text_changed",
            Self::KeyboardLayoutChanged { .. } => "keyboard_layout_changed",
            Self::LockChanged { .. } => "lock_changed",
        }
    }

    /// The topic that receives it, besides `all`.
    #[must_use]
    pub const fn topic(&self) -> Topic {
        match self {
            Self::WorkspaceFocused { .. } => Topic::Workspace,
            Self::LayoutChanged { .. } => Topic::Layout,
            Self::FocusChanged { .. } => Topic::Focus,
            Self::TitleChanged { .. } => Topic::Title,
            Self::TrackChanged { .. } => Topic::Track,
            Self::ScratchpadChanged { .. } => Topic::Scratchpad,
            Self::Urgent { .. } => Topic::Urgent,
            Self::OutputsChanged { .. } => Topic::Outputs,
            Self::BarTextChanged { .. } => Topic::BarText,
            Self::KeyboardLayoutChanged { .. } => Topic::Keyboard,
            Self::LockChanged { .. } => Topic::Lock,
        }
    }
}

impl From<StateChange> for Event {
    fn from(change: StateChange) -> Self {
        match change {
            StateChange::WorkspaceFocused { workspace } => Self::WorkspaceFocused { workspace },
            StateChange::LayoutChanged { workspace, layout } => {
                Self::LayoutChanged { workspace, layout }
            }
            StateChange::FocusChanged { window } => Self::FocusChanged { window },
            StateChange::TitleChanged { window, title } => Self::TitleChanged { window, title },
            StateChange::TrackChanged { workspace, track } => {
                Self::TrackChanged { workspace, track }
            }
            StateChange::ScratchpadChanged { name, status } => {
                Self::ScratchpadChanged { name, status }
            }
            StateChange::Urgent { window } => Self::Urgent { window },
            StateChange::OutputsChanged { outputs } => Self::OutputsChanged { outputs },
        }
    }
}

/// The keyboard's active xkb layout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardLayout {
    /// Its index in the keymap, from 0.
    pub index: u32,
    /// Its entry in the configured `keyboard.layout` list (`us`), or
    /// `name` past the list's end.
    pub short: String,
    /// xkb's name (`English (US)`).
    pub name: String,
}

/// The session's X display, served by `xwayland-satellite`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct XwaylandStatus {
    /// `DISPLAY`, e.g. `":1"`.
    pub display: String,
    /// Satellite is running.
    pub running: bool,
    /// Mapped windows of satellite's Wayland connection: the X11 windows.
    pub client_windows: u32,
}

/// One `xdg_toplevel` as `locusctl debug state` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToplevelStatus {
    /// `None` while unannounced.
    pub window: Option<WindowId>,
    pub app_id: Option<String>,
    pub title: Option<String>,
    /// The client's process; under `xwayland-satellite`, satellite's.
    pub pid: Option<u32>,
    pub status: ToplevelState,
    /// Its initial configure was sent.
    pub configured: bool,
    /// Its last commit had a buffer.
    pub buffer: bool,
}

/// Where a toplevel is on its way to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToplevelState {
    /// Not known to window management: before its initial commit was
    /// handled, or after it unmapped.
    Unannounced,
    /// Announced, waiting for its first buffer.
    Pending,
    /// Placed and drawn.
    Mapped,
}

/// One output's last frames, at most 600.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputFrameStats {
    pub output: OutputName,
    pub frames: u32,
    /// Wall time from the start of a frame to its submission, in
    /// microseconds: waits for a CPU, the driver or the kernel count, GPU
    /// time does not.
    pub cpu_us: Spread,
    /// The part of `cpu_us` that planned the frame and built its elements.
    /// This and the next two are `None` from an older compositor.
    #[serde(default)]
    pub build_us: Option<Spread>,
    /// The rest of `cpu_us`: GL calls and submission.
    #[serde(default)]
    pub render_us: Option<Spread>,
    /// CPU time the compositor's thread used during `cpu_us`.
    #[serde(default)]
    pub busy_us: Option<Spread>,
    /// Damaged area over output area, from 0 to 1. `None` when the backend
    /// does not report it (udev).
    pub damage: Option<Spread>,
    /// Layers drawn.
    pub elements: Spread,
}

/// Nearest-rank percentiles and the maximum of a series; all zero for an
/// empty one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Spread {
    /// Sorts `values` in place.
    #[must_use]
    pub fn of(values: &mut [f64]) -> Self {
        values.sort_unstable_by(f64::total_cmp);
        let rank = |percent: usize| {
            let k = (percent * values.len()).div_ceil(100).max(1);
            values.get(k - 1).copied().unwrap_or(0.0)
        };
        Self {
            p50: rank(50),
            p95: rank(95),
            p99: rank(99),
            max: values.last().copied().unwrap_or(0.0),
        }
    }
}

/// One window as `locusctl windows` lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub kind: WindowKind,
    /// Where it is shown or would be: its workspace's output, a dialog's
    /// owner's, an open scratchpad's. `None` for a hidden scratchpad or
    /// while no output is connected.
    pub output: Option<OutputId>,
    /// The workspace of a tile, or of the tile a dialog belongs to.
    pub workspace: Option<WorkspaceNumber>,
    /// Has the keyboard focus.
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Tile,
    Dialog,
    Scratchpad,
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use locus_core::ScrollOffset;

    use super::*;
    use crate::ErrorCode;

    fn tag<T: Serialize>(value: &T) -> String {
        serde_json::to_value(value).unwrap()["type"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn message_types_follow_declaration() {
        let all = [
            Message::Version {
                protocol: 1,
                compositor: String::new(),
            },
            Message::State {
                state: StateSnapshot {
                    outputs: Vec::new(),
                    workspaces: Vec::new(),
                    overlays: Vec::new(),
                    scratchpads: Vec::new(),
                    focused_output: None,
                    focused_window: None,
                },
                xwayland: None,
                keyboard: None,
                toplevels: Vec::new(),
                locked: false,
            },
            Message::Workspaces {
                workspaces: Vec::new(),
            },
            Message::Windows {
                windows: Vec::new(),
            },
            Message::Ok,
            Message::Subscribed { topics: Vec::new() },
            Message::Error(IpcError::new(ErrorCode::Internal, "")),
            Message::Event {
                event: Event::FocusChanged { window: None },
            },
            Message::BarTexts {
                texts: BTreeMap::new(),
            },
            Message::FrameStats {
                outputs: Vec::new(),
            },
            Message::LogFilter {
                filter: String::new(),
            },
        ];
        for message in &all {
            match message {
                Message::Version { .. }
                | Message::State { .. }
                | Message::Workspaces { .. }
                | Message::Windows { .. }
                | Message::Ok
                | Message::Subscribed { .. }
                | Message::Error(_)
                | Message::Event { .. }
                | Message::BarTexts { .. }
                | Message::FrameStats { .. }
                | Message::LogFilter { .. } => {}
            }
            assert_eq!(tag(message), message.type_name());
        }
        let names: Vec<&str> = all.iter().map(Message::type_name).collect();
        assert_eq!(names, Message::TYPES);
    }

    #[test]
    fn spread_takes_nearest_ranks() {
        let mut values: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        let spread = Spread::of(&mut values);
        assert_eq!(
            spread,
            Spread {
                p50: 50.0,
                p95: 95.0,
                p99: 99.0,
                max: 100.0
            }
        );
        let mut one = [7.0];
        assert_eq!(Spread::of(&mut one).p50, 7.0);
        assert_eq!(Spread::of(&mut one).p99, 7.0);
        assert_eq!(Spread::of(&mut []), Spread::default());
        let mut three = [3.0, 1.0, 2.0];
        let spread = Spread::of(&mut three);
        assert_eq!((spread.p50, spread.p95, spread.max), (2.0, 3.0, 3.0));
    }

    #[test]
    fn event_types_and_topics_follow_declaration() {
        let window = WindowId::from_raw(NonZeroU64::MIN);
        let workspace = WorkspaceId {
            output: OutputId::from_raw(std::num::NonZeroU32::MIN),
            number: WorkspaceNumber::new(1).unwrap(),
        };
        let all = [
            Event::WorkspaceFocused { workspace },
            Event::LayoutChanged {
                workspace,
                layout: LayoutKind::Scroll,
            },
            Event::FocusChanged { window: None },
            Event::TitleChanged {
                window,
                title: None,
            },
            Event::TrackChanged {
                workspace,
                track: TrackSnapshot {
                    columns: Vec::new(),
                    scroll: ScrollOffset(0.0),
                    viewport_width: 0.0,
                    focused: None,
                },
            },
            Event::ScratchpadChanged {
                name: ScratchpadName::new("term").unwrap(),
                status: ScratchpadStatus::Closed,
            },
            Event::Urgent { window },
            Event::OutputsChanged {
                outputs: Vec::new(),
            },
            Event::BarTextChanged {
                name: "mode".to_owned(),
                text: None,
            },
            Event::KeyboardLayoutChanged {
                layout: KeyboardLayout {
                    index: 0,
                    short: "us".to_owned(),
                    name: "English (US)".to_owned(),
                },
            },
            Event::LockChanged { locked: true },
        ];
        for event in &all {
            match event {
                Event::WorkspaceFocused { .. }
                | Event::LayoutChanged { .. }
                | Event::FocusChanged { .. }
                | Event::TitleChanged { .. }
                | Event::TrackChanged { .. }
                | Event::ScratchpadChanged { .. }
                | Event::Urgent { .. }
                | Event::OutputsChanged { .. }
                | Event::BarTextChanged { .. }
                | Event::KeyboardLayoutChanged { .. }
                | Event::LockChanged { .. } => {}
            }
            assert_eq!(tag(event), event.type_name());
        }
        let names: Vec<&str> = all.iter().map(Event::type_name).collect();
        assert_eq!(names, Event::TYPES);
        let topics: Vec<Topic> = all.iter().map(Event::topic).collect();
        let mut expected = Topic::ALL.to_vec();
        expected.retain(|t| *t != Topic::All);
        assert_eq!(topics, expected);
    }
}
