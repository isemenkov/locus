//! What the bar shows: the compositor's last snapshot, per output, and
//! the system's state, the same on every output.
//!
//! IPC events only trigger a new `state` request; the reply replaces the
//! snapshot whole, so there is no second reducer to drift from `wm`.
//! Providers change [`SystemState`] only through [`SystemState::apply`],
//! which counts real changes in [`SystemState::generation`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use locus_config::BarHandoff;
use locus_core::{
    LayoutKind, OutputName, ScratchpadName, ScratchpadStatus, StateSnapshot, TrackSnapshot,
    WindowId, WorkspaceNumber,
};

/// The hand-off, the last snapshot (`None` while disconnected) and the
/// system's state.
#[derive(Clone, Debug)]
pub struct BarModel {
    pub handoff: BarHandoff,
    pub snapshot: Option<StateSnapshot>,
    pub system: SystemState,
}

impl BarModel {
    #[must_use]
    pub fn new(handoff: BarHandoff) -> Self {
        Self {
            handoff,
            snapshot: None,
            system: SystemState::default(),
        }
    }
}

/// What one output's widgets see.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub output: &'a OutputView,
    pub system: &'a SystemState,
}

static NO_SYSTEM: SystemState = SystemState {
    clock: None,
    date: None,
    clock_alt: BTreeSet::new(),
    battery: None,
    volume: None,
    microphone: None,
    network: None,
    net_speed: None,
    bluetooth: None,
    temperature: None,
    cpu: None,
    memory: None,
    tray: Vec::new(),
    mpris: None,
    menu: None,
    scripts: BTreeMap::new(),
    texts: BTreeMap::new(),
    generation: 0,
};

/// An output's view with no system state: every system widget hidden.
impl<'a> From<&'a OutputView> for View<'a> {
    fn from(output: &'a OutputView) -> Self {
        Self {
            output,
            system: &NO_SYSTEM,
        }
    }
}

/// Everything the system widgets show; `None` hides a widget.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemState {
    /// Now, in the clock's time zone.
    pub clock: Option<jiff::Zoned>,
    /// Now, in the date's time zone.
    pub date: Option<jiff::Zoned>,
    /// Clock and date instances showing their `alt_format`.
    pub clock_alt: BTreeSet<usize>,
    pub battery: Option<BatteryState>,
    pub volume: Option<VolumeState>,
    /// The default source.
    pub microphone: Option<VolumeState>,
    pub network: Option<NetworkState>,
    pub net_speed: Option<NetSpeed>,
    pub bluetooth: Option<BluetoothState>,
    /// °C of each picked sensor, in the configured order.
    pub temperature: Option<Vec<f64>>,
    /// Percent busy.
    pub cpu: Option<f64>,
    pub memory: Option<MemoryState>,
    /// In registration order.
    pub tray: Vec<TrayItem>,
    pub mpris: Option<MprisState>,
    /// The tray menu the D-Bus thread read last; `None` once closed.
    pub menu: Option<OpenMenu>,
    /// The last line of each `custom_script` instance.
    pub scripts: BTreeMap<usize, String>,
    /// Bar texts set over IPC.
    pub texts: BTreeMap<String, String>,
    /// Counts the updates that changed something.
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SystemUpdate {
    Clock(jiff::Zoned),
    Date(jiff::Zoned),
    /// Flips a clock or date instance between its formats.
    ToggleClock(usize),
    Battery(Option<BatteryState>),
    Volume(Option<VolumeState>),
    Microphone(Option<VolumeState>),
    Network(Option<NetworkState>),
    NetSpeed(Option<NetSpeed>),
    Bluetooth(Option<BluetoothState>),
    Temperature(Option<Vec<f64>>),
    Cpu(Option<f64>),
    Memory(Option<MemoryState>),
    Tray(Vec<TrayItem>),
    Mpris(Option<MprisState>),
    /// A tray menu read or re-read; `None` closes it.
    Menu(Option<OpenMenu>),
    /// `None` clears.
    Script {
        index: usize,
        text: Option<String>,
    },
    /// Replaces every text.
    Texts(BTreeMap<String, String>),
    /// `None` clears.
    Text {
        name: String,
        text: Option<String>,
    },
}

impl SystemState {
    /// `false` when `update` changed nothing; [`SystemState::generation`]
    /// moves only on a change.
    pub fn apply(&mut self, update: SystemUpdate) -> bool {
        fn set<T: PartialEq>(slot: &mut T, value: T) -> bool {
            if *slot == value {
                return false;
            }
            *slot = value;
            true
        }
        let changed = match update {
            SystemUpdate::Clock(now) => set(&mut self.clock, Some(now)),
            SystemUpdate::Date(now) => set(&mut self.date, Some(now)),
            SystemUpdate::ToggleClock(index) => {
                if !self.clock_alt.remove(&index) {
                    self.clock_alt.insert(index);
                }
                true
            }
            SystemUpdate::Battery(battery) => set(&mut self.battery, battery),
            SystemUpdate::Volume(volume) => set(&mut self.volume, volume),
            SystemUpdate::Microphone(volume) => set(&mut self.microphone, volume),
            SystemUpdate::Network(network) => set(&mut self.network, network),
            SystemUpdate::NetSpeed(speed) => set(&mut self.net_speed, speed),
            SystemUpdate::Bluetooth(bluetooth) => set(&mut self.bluetooth, bluetooth),
            SystemUpdate::Temperature(temps) => set(&mut self.temperature, temps),
            SystemUpdate::Cpu(usage) => set(&mut self.cpu, usage),
            SystemUpdate::Memory(memory) => set(&mut self.memory, memory),
            SystemUpdate::Tray(items) => set(&mut self.tray, items),
            SystemUpdate::Mpris(mpris) => set(&mut self.mpris, mpris),
            SystemUpdate::Menu(menu) => set(&mut self.menu, menu),
            SystemUpdate::Script { index, text } => match text {
                Some(text) => self.scripts.insert(index, text.clone()).as_ref() != Some(&text),
                None => self.scripts.remove(&index).is_some(),
            },
            SystemUpdate::Texts(texts) => set(&mut self.texts, texts),
            SystemUpdate::Text { name, text } => match text {
                Some(text) => self.texts.insert(name, text.clone()).as_ref() != Some(&text),
                None => self.texts.remove(&name).is_some(),
            },
        };
        if changed {
            self.generation += 1;
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryStatus {
    Charging,
    Discharging,
    Full,
    /// Plugged in but not charging (a charge threshold).
    NotCharging,
    Unknown,
}

impl BatteryStatus {
    /// As `{status}` shows it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Charging => "charging",
            Self::Discharging => "discharging",
            Self::Full => "full",
            Self::NotCharging => "not charging",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryState {
    /// `0..=100`.
    pub percent: u8,
    pub status: BatteryStatus,
    /// Minutes until empty while discharging, until full while charging.
    pub minutes: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeState {
    /// Shown percent; may pass 100.
    pub percent: u32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkKind {
    Wifi,
    Ethernet,
    Other,
    Disconnected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkState {
    pub kind: NetworkKind,
    /// The connection's name.
    pub name: String,
    pub ssid: Option<String>,
    /// Percent.
    pub strength: Option<u8>,
}

/// Bytes per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetSpeed {
    pub down: f64,
    pub up: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothState {
    /// Some adapter is powered.
    pub powered: bool,
    /// Names of the connected devices, sorted.
    pub devices: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryState {
    /// Bytes not available to new programs.
    pub used: u64,
    pub total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

impl MemoryState {
    /// Percent of memory used.
    #[must_use]
    pub fn used_percent(&self) -> f64 {
        percent(self.used, self.total)
    }

    /// Percent of swap used; `0` without swap.
    #[must_use]
    pub fn swap_percent(&self) -> f64 {
        percent(self.swap_used, self.swap_total)
    }
}

#[expect(clippy::cast_precision_loss, reason = "a percentage")]
fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayStatus {
    Passive,
    Active,
    NeedsAttention,
}

/// Premultiplied RGBA, `width * height * 4` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayItem {
    /// The item's bus name and object path; commands name it.
    pub id: String,
    pub title: String,
    pub status: TrayStatus,
    /// The attention icon while `NeedsAttention`, if the item has one.
    pub icon: Option<TrayIcon>,
    /// A left click opens its menu instead of activating it.
    pub item_is_menu: bool,
    /// Its `com.canonical.dbusmenu` object path, if it exports a menu.
    pub menu: Option<String>,
}

/// A tray item's menu as `com.canonical.dbusmenu` lays it out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    pub items: Vec<MenuItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: i32,
    /// Mnemonic underscores removed.
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub toggle: Toggle,
    pub separator: bool,
    /// A submenu when not empty.
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    /// Whether keys and the pointer can land on it.
    #[must_use]
    pub fn selectable(&self) -> bool {
        self.visible && self.enabled && !self.separator
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    None,
    Check(bool),
    Radio(bool),
}

/// The menu open on the bar: whose it is and what it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenMenu {
    /// [`TrayItem::id`].
    pub item: String,
    pub menu: Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

impl PlaybackStatus {
    /// As `{status}` shows it: ASCII, so any font has it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => ">",
            Self::Paused => "||",
            Self::Stopped => "[]",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MprisState {
    /// Bus name; commands go to it.
    pub player: String,
    /// Bus name after `org.mpris.MediaPlayer2.`, up to the next `.`.
    pub name: String,
    pub status: PlaybackStatus,
    pub artist: Option<String>,
    pub title: Option<String>,
}

/// One output's bar content. Compared between frames: a bar redraws only
/// when its view changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputView {
    pub output: Option<OutputName>,
    /// This output has the compositor's focus.
    pub focused: bool,
    pub workspaces: Vec<WorkspaceView>,
    /// The active workspace's track, Scroll layout only.
    pub track: Option<TrackSnapshot>,
    pub layout: Option<LayoutKind>,
    pub title: Option<String>,
    pub scratchpads: Vec<PadView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceView {
    pub number: WorkspaceNumber,
    pub active: bool,
    pub urgent: bool,
    pub empty: bool,
    pub label: Option<String>,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PadView {
    pub name: ScratchpadName,
    pub status: ScratchpadStatus,
}

impl OutputView {
    /// `output`'s workspaces, its active workspace's track and layout, and
    /// a title: the focused window on the focused output, else the active
    /// workspace's remembered focus. Unpinned scratchpads show on every
    /// output, pinned ones only on theirs. Empty while disconnected or
    /// while the snapshot does not list `output` yet.
    #[must_use]
    pub fn new(model: &BarModel, output: &OutputName) -> Self {
        let Some(snapshot) = &model.snapshot else {
            return Self::default();
        };
        let Some(out) = snapshot.outputs.iter().find(|o| o.name == *output) else {
            return Self::default();
        };
        let defs = &model.handoff.workspaces;
        let workspaces: Vec<WorkspaceView> = snapshot
            .workspaces
            .iter()
            .filter(|ws| ws.output == Some(out.id))
            .map(|ws| {
                let def = defs.iter().find(|d| d.number == ws.number);
                WorkspaceView {
                    number: ws.number,
                    active: ws.active,
                    urgent: ws.urgent,
                    empty: ws.columns.is_empty(),
                    label: def.and_then(|d| d.label.clone()),
                    icon: def.and_then(|d| d.icon.clone()),
                }
            })
            .collect();
        let active = snapshot
            .workspaces
            .iter()
            .find(|ws| ws.output == Some(out.id) && ws.active);
        let shown = if out.focused {
            snapshot.focused_window
        } else {
            active.and_then(|ws| ws.focus)
        };
        let scratchpads = snapshot
            .scratchpads
            .iter()
            .filter(|pad| {
                let pinned = model
                    .handoff
                    .scratchpads
                    .iter()
                    .find(|def| def.name == pad.name)
                    .and_then(|def| def.output.as_ref());
                match pinned {
                    Some(name) => name == output && pad.output == Some(out.id),
                    None => true,
                }
            })
            .map(|pad| PadView {
                name: pad.name.clone(),
                status: pad.status,
            })
            .collect();
        Self {
            output: Some(output.clone()),
            focused: out.focused,
            workspaces,
            track: active.and_then(|ws| ws.track.clone()),
            layout: active.map(|ws| ws.layout),
            title: shown.and_then(|id| title_of(snapshot, id)),
            scratchpads,
        }
    }
}

fn title_of(snapshot: &StateSnapshot, id: WindowId) -> Option<String> {
    let columns = snapshot
        .workspaces
        .iter()
        .flat_map(|ws| &ws.columns)
        .find(|c| c.window == id)
        .map(|c| c.title.clone());
    let overlays = || {
        snapshot
            .overlays
            .iter()
            .find(|o| o.window == id)
            .map(|o| o.title.clone())
    };
    let pads = || {
        snapshot
            .scratchpads
            .iter()
            .find(|p| p.window == Some(id))
            .map(|p| p.title.clone())
    };
    columns.or_else(overlays).or_else(pads).flatten()
}
