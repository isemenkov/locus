#![allow(
    dead_code,
    reason = "each test binary uses a different part of the fixtures"
)]

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use std::sync::Arc;

use locus_bar::engine::text::Text;
use locus_bar::engine::{Click, Engine};
use locus_bar::model::{
    BatteryState, BatteryStatus, BluetoothState, MemoryState, MprisState, NetSpeed, NetworkKind,
    NetworkState, PlaybackStatus, SystemState, TrayIcon, TrayItem, TrayStatus, VolumeState,
};
use locus_bar::{BarHandoff, BarModel};
use locus_config::{Appearance, BarConfig, ScratchpadDef, WidgetConfig, WorkspaceDef};
use locus_core::{
    Action, ColumnInfo, ColumnSnapshot, ColumnWidth, Command, LayoutKind, OutputId, OutputName,
    OutputSnapshot, Point, Rect, ScratchpadName, ScratchpadSnapshot, ScratchpadStatus,
    ScrollOffset, Size, StateSnapshot, TrackSnapshot, WindowId, WorkspaceNumber, WorkspaceSnapshot,
};

pub(crate) const FONT: &[u8] = include_bytes!("../fonts/JetBrainsMono-Regular.ttf");

pub(crate) fn text() -> Text {
    Text::from_fonts([FONT.to_vec()])
}

pub(crate) fn window(n: u64) -> WindowId {
    WindowId::from_raw(NonZeroU64::new(n).unwrap())
}

pub(crate) fn output(n: u32) -> OutputId {
    OutputId::from_raw(NonZeroU32::new(n).unwrap())
}

pub(crate) fn number(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

pub(crate) fn name(s: &str) -> OutputName {
    OutputName::new(s).unwrap()
}

pub(crate) fn pad(s: &str) -> ScratchpadName {
    ScratchpadName::new(s).unwrap()
}

/// Workspaces, layout and title on the left; nothing else.
pub(crate) fn bar() -> BarConfig {
    BarConfig {
        font: vec!["JetBrains Mono".into()],
        left: vec![
            WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
            WidgetConfig::Layout(locus_config::LayoutOptions::default()),
            WidgetConfig::Title(locus_config::TitleOptions::default()),
        ],
        center: Vec::new(),
        right: Vec::new(),
        ..BarConfig::default()
    }
}

pub(crate) fn handoff(bar: BarConfig) -> BarHandoff {
    BarHandoff {
        locus: env!("CARGO_PKG_VERSION").into(),
        protocol: locus_ipc::PROTOCOL_VERSION,
        bar,
        workspaces: vec![
            WorkspaceDef {
                number: number(2),
                label: Some("web".into()),
                icon: None,
            },
            WorkspaceDef {
                number: number(3),
                label: Some("mail".into()),
                icon: Some("@".into()),
            },
        ],
        appearance: Appearance::default(),
        scratchpads: vec![
            ScratchpadDef {
                name: pad("term"),
                command: Command::new(["foot"]).unwrap(),
                output: None,
                icon: None,
                label: None,
            },
            ScratchpadDef {
                name: pad("music"),
                command: Command::new(["foot"]).unwrap(),
                output: Some(name("DP-1")),
                icon: None,
                label: None,
            },
        ],
    }
}

pub(crate) fn engine(bar: BarConfig) -> Engine {
    Engine::new(handoff(bar), text()).unwrap()
}

fn column(id: u64, title: &str) -> ColumnSnapshot {
    ColumnSnapshot {
        window: window(id),
        width: ColumnWidth::FULL,
        app_id: Some("app".into()),
        title: Some(title.into()),
    }
}

fn workspace(out: u32, n: u8, active: bool, columns: Vec<ColumnSnapshot>) -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        output: Some(output(out)),
        number: number(n),
        active,
        layout: LayoutKind::Scroll,
        scroll: ScrollOffset(0.0),
        focus: columns.last().map(|c| c.window),
        fullscreen: None,
        urgent: false,
        columns,
        track: None,
    }
}

pub(crate) fn track(widths: &[f64], scroll: f64, focused: u64) -> TrackSnapshot {
    TrackSnapshot {
        columns: widths
            .iter()
            .enumerate()
            .map(|(i, &width)| ColumnInfo {
                window: window(u64::try_from(i).unwrap() + 1),
                width,
            })
            .collect(),
        scroll: ScrollOffset(scroll),
        viewport_width: 1920.0,
        focused: Some(window(focused)),
    }
}

/// `eDP-1` (focused, workspace 1 active with three columns, 2 and 3
/// with a window each, 4 to 5 empty) and `DP-1` (workspace 2 active with
/// one window); `term` closed, `music` open on `DP-1`.
pub(crate) fn snapshot() -> StateSnapshot {
    let mut ws1 = workspace(
        1,
        1,
        true,
        vec![column(1, "one"), column(2, "two"), column(3, "three")],
    );
    ws1.focus = Some(window(2));
    ws1.track = Some(track(&[960.0, 1920.0, 960.0], 480.0, 2));
    let mut ws3 = workspace(1, 3, false, vec![column(5, "mutt")]);
    ws3.urgent = true;
    let mut dp2 = workspace(2, 2, true, vec![column(6, "editor")]);
    dp2.track = Some(track(&[1920.0], 0.0, 6));
    dp2.track.as_mut().unwrap().columns[0].window = window(6);
    StateSnapshot {
        outputs: vec![
            OutputSnapshot {
                id: output(1),
                name: name("eDP-1"),
                focused: true,
                area: Rect::new(Point::new(0.0, 28.0), Size::new(1920.0, 1052.0)),
                active_workspace: number(1),
            },
            OutputSnapshot {
                id: output(2),
                name: name("DP-1"),
                focused: false,
                area: Rect::new(Point::new(1920.0, 28.0), Size::new(2560.0, 1412.0)),
                active_workspace: number(2),
            },
        ],
        workspaces: vec![
            ws1,
            workspace(1, 2, false, vec![column(4, "firefox")]),
            ws3,
            workspace(1, 4, false, Vec::new()),
            workspace(1, 5, false, Vec::new()),
            workspace(2, 1, false, Vec::new()),
            dp2,
        ],
        overlays: Vec::new(),
        scratchpads: vec![
            ScratchpadSnapshot {
                name: pad("term"),
                status: ScratchpadStatus::Closed,
                output: None,
                window: None,
                app_id: None,
                title: None,
            },
            ScratchpadSnapshot {
                name: pad("music"),
                status: ScratchpadStatus::Open,
                output: Some(output(2)),
                window: Some(window(7)),
                app_id: Some("ncmpcpp".into()),
                title: Some("ncmpcpp".into()),
            },
        ],
        focused_output: Some(output(1)),
        focused_window: Some(window(2)),
    }
}

pub(crate) fn model() -> BarModel {
    BarModel {
        snapshot: Some(snapshot()),
        ..BarModel::new(handoff(bar()))
    }
}

/// The compositor actions among `clicks`; any other click fails the test.
pub(crate) fn wm(clicks: Vec<Click>) -> Vec<Action> {
    clicks
        .into_iter()
        .map(|click| match click {
            Click::Wm(action) => action,
            other => panic!("not a compositor action: {other:?}"),
        })
        .collect()
}

/// Friday 9 October 2026, 14:05:07 at +03:00.
pub(crate) fn now() -> jiff::ZonedDateTime {
    let offset = jiff::tz::Offset::from_hours(3).unwrap();
    jiff::civil::date(2026, 10, 9)
        .at(14, 5, 7, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::fixed(offset))
        .unwrap()
}

/// A `size`-pixel disc of `rgb` on transparency, premultiplied.
pub(crate) fn disc(size: u32, rgb: [u8; 3]) -> TrayIcon {
    let mut rgba = Vec::new();
    #[expect(clippy::cast_precision_loss, reason = "small icon")]
    let r = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            #[expect(clippy::cast_precision_loss, reason = "small icon")]
            let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            let inside = (dx * dx + dy * dy).sqrt() <= r - 0.5;
            if inside {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    TrayIcon {
        width: size,
        height: size,
        rgba: Arc::from(rgba),
    }
}

pub(crate) fn tray_item(
    id: &str,
    title: &str,
    status: TrayStatus,
    icon: Option<TrayIcon>,
) -> TrayItem {
    TrayItem {
        id: id.into(),
        title: title.into(),
        status,
        icon,
        item_is_menu: false,
        menu: None,
    }
}

/// Every system widget with something to show.
pub(crate) fn system() -> SystemState {
    SystemState {
        clock: BTreeMap::from([(0, now()), (1, now())]),
        microphone: Some(VolumeState {
            percent: 65,
            muted: false,
        }),
        net_speed: BTreeMap::from([(
            0,
            NetSpeed {
                down: 1_572_864.0,
                up: 2048.0,
            },
        )]),
        bluetooth: Some(BluetoothState {
            powered: true,
            devices: vec!["Buds".into(), "Keyboard".into()],
        }),
        temperature: BTreeMap::from([(0, vec![52.4, 40.9])]),
        cpu: BTreeMap::from([(0, 12.34)]),
        memory: BTreeMap::from([(
            0,
            MemoryState {
                used: 6 << 30,
                total: 16 << 30,
                swap_used: 1 << 30,
                swap_total: 4 << 30,
            },
        )]),
        battery: BTreeMap::from([(
            0,
            BatteryState {
                percent: 80,
                status: BatteryStatus::Discharging,
                minutes: Some(200),
            },
        )]),
        volume: Some(VolumeState {
            percent: 40,
            muted: false,
        }),
        network: Some(NetworkState {
            kind: NetworkKind::Wifi,
            name: "home".into(),
            ssid: Some("home".into()),
            strength: Some(70),
        }),
        tray: vec![
            tray_item(
                "a/item",
                "Alpha",
                TrayStatus::Active,
                Some(disc(16, [0x7a, 0xa2, 0xf7])),
            ),
            TrayItem {
                item_is_menu: true,
                ..tray_item("b/item", "beta", TrayStatus::Active, None)
            },
            tray_item(
                "c/item",
                "Gamma",
                TrayStatus::NeedsAttention,
                Some(disc(32, [0xe0, 0xaf, 0x68])),
            ),
            tray_item(
                "d/item",
                "Delta",
                TrayStatus::Passive,
                Some(disc(16, [0xff, 0, 0])),
            ),
        ],
        mpris: Some(MprisState {
            player: "org.mpris.MediaPlayer2.mpv".into(),
            name: "mpv".into(),
            status: PlaybackStatus::Playing,
            artist: Some("Artist".into()),
            title: Some("Song".into()),
        }),
        scripts: [(0, "script".to_owned())].into(),
        texts: [("mode".to_owned(), "resize".to_owned())].into(),
        ..SystemState::default()
    }
}

/// The options of the `n`th (default first) listed widget of `variant`.
#[macro_export]
macro_rules! widget {
    ($bar:expr, $variant:ident) => {
        $crate::widget!($bar, $variant, 0)
    };
    ($bar:expr, $variant:ident, $n:expr) => {{
        let bar: &mut locus_config::BarConfig = &mut $bar;
        bar.left
            .iter_mut()
            .chain(bar.center.iter_mut())
            .chain(bar.right.iter_mut())
            .filter_map(|w| match w {
                locus_config::WidgetConfig::$variant(options) => Some(options),
                _ => None,
            })
            .nth($n)
            .expect(concat!("a listed ", stringify!($variant), " widget"))
    }};
}
