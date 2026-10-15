# Locus GUI elements: research brief

As of 2026-10-14, workspace version 0.3.0.

This brief is written for an external researcher or system that knows
nothing about Locus. It describes what exists, the rules any design must
fit, and what the research has to answer: interactive GUI elements for
the bar and the desktop, such as a volume popup with sliders and mute
buttons, a calendar popup, desktop notifications, and the primitives
they share (buttons, sliders, toggles, lists, popups).

Sections 1–8 are facts about the project. Section 9 is the research
request. Anything not stated here is unknown: list it as an assumption,
do not invent it.

## 1. What Locus is

Locus is a scrolling tiling Wayland compositor for Linux, written in
Rust (edition 2024, toolchain 1.99). `v0.1.0` was released on
2026-10-11; the current workspace version is 0.3.0. It is configured by
a small Rust crate the user compiles (dwl style), not by a text file.

| Area | Decision |
| --- | --- |
| Tiling | Strict. Regular windows never float; only dialogs float, as centred overlays over their owner. |
| Layouts | `Scroll` (default: windows side by side at full height on a horizontal track), `Stack`, `Grid`; per workspace. |
| Workspaces | Configurable count, numbered with optional label and icon; each remembers layout, scroll position, order and focus. |
| Outputs | Independent workspace pool per monitor; hotplug never closes a window. |
| Scratchpads | Named fullscreen overlays that slide down, global or per output; the bar shows them as closed / open / urgent. |
| Bar | First-party `locus-bar` process with native Rust widgets and Qtile-style decorations (powerline, pill, box). |
| Visuals | Gaps, borders, rounded corners, colours; short functional animations of 100–200 ms. |
| State | Nothing persisted to disk; full memory within a session only. |
| IPC | Unix socket with newline-delimited JSON, plus the `locusctl` CLI; the bar and scripts are clients. |
| X11 | Through `xwayland-satellite`; no X11 code in Locus. |

Shipped binaries: `locus` (compositor), `locus-bar`, `locus-wallpaper`,
`locusctl`, `locus-session`.

Projects to compare against: niri (scrolling Wayland compositor in Rust),
Qtile (bar decorations), dwl (compiled config), Waybar, eww, AGS/Astal,
ironbar, swaync, mako, dunst, SwayOSD, wob, COSMIC panel/applets.

## 2. Process and crate architecture

```
                 ┌──────────────────────────── locus (compositor process) ─────────────────────────┐
 user config ──▶ │ locus-config ─▶ locus-wm (pure state machine) ─▶ locus-compositor (Smithay)   │
 crate (Rust)    │                                   locus-render (GLES)   ipc_server (socket)   │
                 └───────┬───────────────────────────────────────────────────────▲──────────────┘
          spawns + supervises, JSON hand-off on stdin                             │ newline JSON
                         ▼                                                        │ over Unix socket
           ┌──────────── locus-bar (separate process) ───────────┐                │
           │ engine (tiny-skia CPU paint, cosmic-text)            │◀───────────────┤
           │ widgets (pure views)    providers (data sources)     │                │
           │ transport: layer-shell surface per output + popups   │          locusctl, scripts
           └──────────────────────────────────────────────────────┘
                  │ PipeWire   │ D-Bus (zbus thread)   │ sysfs / /proc
                  ▼            ▼                       ▼
              audio server   NetworkManager, BlueZ,   battery, CPU, memory,
                             MPRIS, SNI tray, dbusmenu temperature, net speed
```

- The workspace is a Cargo workspace of crates with an enforced
  dependency DAG (checked by `cargo xtask deps`). `locus-core` is the
  shared domain model. Pure crates (`core`, `layout`, `rules`, `anim`,
  `wm`, `config`, `ipc`) never depend on Smithay, calloop, wayland-*,
  tokio, zbus, pipewire, nix, rustix or mio.
- Only `locus-compositor` touches Smithay (server side). Only
  `locus-render` contains GPU code. Only `locus-bar` touches D-Bus,
  PipeWire and sysfs. Only `locus-wallpaper` decodes images.
- `locus-bar` depends on `locus-core`, `locus-config`, `locus-ipc`. It is
  spawned by binary name, not linked, and supervised: restart after 1 s
  doubling to 30 s, reset after 60 s alive; exit code 3 (incompatible
  protocol) stops supervision. A bar crash never takes the session down.
- `locus-wallpaper` is a second client of the same kind (background
  layer, per-workspace images). It is the precedent for adding another
  first-party client process.

## 3. Wayland surface model available to GUI elements

What the compositor offers a client such as the bar, a popup or a
notification daemon:

| Capability | Status in Locus |
| --- | --- |
| `zwlr_layer_shell_v1` | Supported. Layers `background`, `bottom`, `top`, `overlay`; anchors, margins, exclusive zones. An exclusive zone shrinks the area tiles use, so a bar is never covered. |
| Layer keyboard interactivity | `exclusive` on `top`/`overlay` takes the keyboard while mapped (newest wins). `on_demand` takes it on a click and loses it on a click on a window or when unmapped. `none` never. Compositor key bindings stay live in every case. |
| `xdg_popup` from a layer surface (`get_popup`) | Supported. Placed by its positioner inside the layer's output (flip, slide, resize), drawn above every surface of that layer level, hit before them. |
| Popup grabs | `xdg_popup.grab` installs keyboard and pointer grabs; a press on another client or on nothing dismisses (`popup_done`). A grab is refused when its serial is older than the latest key or button press, while the session is locked, or when its root is gone. |
| Keyboard focus precedence | lock surface > newest exclusive layer > popup grab (beats an exclusive layer only when rooted in it) > clicked on-demand layer > focused window. |
| Pointer | Click-to-focus; no focus-follows-mouse. Implicit grab while a button is held. Smooth scrolling is reported as axis values. |
| `wp_cursor_shape_v1` | Supported. |
| `wp_fractional_scale_v1`, `viewporter` | Supported; layer surfaces get their output's scale. Scales are multiples of 1/120 in `0.25..=8`. |
| `ext_session_lock_v1` | Supported. While locked, popup grabs fail and only lock surfaces draw. |
| `xdg_activation_v1` | Supported; fresh tokens focus, stale ones mark urgent. |
| `ext_idle_notify_v1`, idle inhibit | Supported. |
| Screencopy, data control, DnD | Supported (not relevant to this brief). |
| Floating toplevel windows | Not available by product decision: a regular `xdg_toplevel` is always tiled. A GUI panel must be a layer surface or a popup, never a normal window, unless it is meant to tile. |

Session environment: children get `XDG_CURRENT_DESKTOP=locus`,
`XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY` and `LOCUS_SOCKET`; on real
hardware these are exported to the D-Bus/systemd activation environment.

## 4. The bar today (`locus-bar`)

### 4.1 Rendering

- One `zwlr_layer_shell_v1` surface per output, layer `top`, anchored top
  or bottom, exclusive zone = bar height, keyboard interactivity `none`.
- Client side via `smithay-client-toolkit` 0.21 (feature `calloop`) and
  `wayland-client`.
- Painting is CPU only: the engine paints into a `tiny-skia` 0.12
  `Pixmap` that becomes an shm buffer. No GPU, no toolkit.
- Text: `cosmic-text` 0.19 (swash, fontconfig). Font stacks with
  fallbacks; the first installed family wins, missing ones warned once.
  Icon characters (Private Use Area / Nerd Font, emoji) are cut into
  separate runs and shaped at `icon_size`, centred on the bar's middle.
- Images: tray icons from ARGB32 pixmaps, PNG via tiny-skia, SVG via
  `resvg` 0.48, theme lookup via `freedesktop-icons`.
- Decorations (`engine/decor.rs`): `None`, `Pill { radius }`,
  `Box { radius }`, `Powerline { direction }`; powerline ends adapt to
  neighbours.
- Layout: left group from the left edge, right from the right, center
  centred and shifted clear of both. On overflow the title shrinks with
  `…`, then widgets are hidden.
- Redraw model: a surface records `(OutputView, width, scale,
  generation)` of its committed buffer and redraws only when one of them
  differs. An idle session commits only on clock ticks. The whole
  surface is damaged on redraw (no per-widget damage).
- Rendering is transport-agnostic: the engine produces a pixmap, so a
  future in-process transport would not change widgets.

### 4.2 Widget model

```rust
trait Widget {
    measure; paint;
    hit(view, x, button) -> Vec<Click>;
    scroll(view, x, steps) -> Vec<Click>;
    shrinkable; style;
}
// View { output: &OutputView, system: &SystemState }
```

- Widgets are pure views over `View`, enum-dispatched (`AnyWidget`).
  One-line system widgets implement a simpler `Label` trait (text,
  colour, click commands, built-in click and wheel).
- Input produces `Click` values:
  `Wm(Action) | Volume(ToggleMute | Adjust {delta, max}) | Microphone(same)
  | Mpris {player, PlayPause | Next | Previous}
  | Tray {item, Activate | SecondaryActivate | ContextMenu {x, y} | Scroll(steps)}
  | TrayMenu {item, x, width} | ToggleClock(instance)`.
  Compositor actions go over IPC one request at a time, in order; the
  rest go to their provider.
- Only hit-testing on the x axis exists today: a widget is a horizontal
  strip of the bar. There is no 2D widget tree, no focus ring, no
  hover state in the bar itself.
- Wheel: one step per 15 px of smooth scrolling.

Existing widgets: `workspaces` (with minimap and scratchpad zone),
`layout`, `title`, `clock`, `battery`, `volume`, `microphone`, `network`,
`net_speed`, `bluetooth`, `temperature`, `cpu`, `memory`, `tray` (at most
one), `mpris` (at most one), `keyboard_layout`, `custom_script`,
`ipc_text`.

Built-in behaviour relevant here:

| Widget | Left click | Wheel | Shows |
| --- | --- | --- | --- |
| `volume` | toggle mute of default sink | ± `step` % up to `max` % | `{icon} {percent}`, `format_muted` |
| `microphone` | toggle mute of default source | same | same |
| `clock` | toggle `alt_format` | — | `jiff` strftime, optional time zone |
| `mpris` | play/pause | next/previous track | player metadata |
| `tray` | `Activate`; right click opens its menu | scroll the item | SNI icons |

Any button can be replaced by a configured `ClickCommands { left, middle,
right, scroll_up, scroll_down }` entry that spawns a program through the
compositor (e.g. `pavucontrol`).

### 4.3 The one existing popup: tray menus

This is the precedent any new popup should study
(`crates/locus-bar/src/transport/layer_shell/menu.rs`, 477 lines;
`crates/locus-bar/src/engine/menu.rs`, 431 lines).

- The D-Bus thread follows the item's `com.canonical.dbusmenu`
  (`AboutToShow`, `GetLayout`, re-read on `LayoutUpdated` /
  `ItemsPropertiesUpdated`) into `Menu { items: [MenuItem { id, label,
  enabled, visible, toggle: None | Check | Radio, separator, children }] }`.
- The transport opens the first level as an `xdg_popup` of the bar's
  layer surface, anchored under the item, with a grab on the click's
  serial; each submenu is a child popup beside its row.
- The engine paints a level: rows of the bar's height, thin separators,
  check/radio marks, `>` for submenus, dim disabled rows, selection tinted
  with the accent colour.
- `MenuNav`: Up/Down skip separators, disabled and hidden rows and wrap;
  Right/Enter open a submenu; Enter or click chooses a leaf; Left/Esc
  close one level; Esc on the root or the compositor's `popup_done`
  closes all. Pointer selects on hover.
- Keys arrive on a raw `wl_keyboard` as evdev codes, no xkb: there is no
  text input, no layout-aware key handling in the bar today.

### 4.4 Data providers

Started only for widget kinds that are configured. All are calloop
sources or feed one; there is no async runtime other than the D-Bus
thread's local executor.

| Provider | Mechanism |
| --- | --- |
| Volume, microphone (feature `pipewire`, `pipewire` crate 0.10) | PipeWire loop fd as a calloop source. Follows the `default` metadata's `default.audio.sink` / `default.audio.source` nodes' `Props` (`channelVolumes`, `mute`). Volume shown as the cube root of the loudest channel. Commands write `Props` keeping channel balance. Daemon gone → hidden, reconnect 1 s doubling to 30 s. Today: default sink and source only; no per-application streams, no device list, no device switching. |
| Clock | calloop timer re-armed to the next wall-clock boundary of the finest unit shown (second or minute); `jiff` 0.2 with system tz database. No calendar, no events. |
| D-Bus thread (feature `dbus`, `zbus` 5 on `async-io`) | NetworkManager, BlueZ, MPRIS, SNI tray watcher and host, dbusmenu, icon resolution. Updates over `calloop::channel`, commands over `async-channel`. Unreachable bus → widgets hidden, retry every 30 s. |
| sysfs / stats | battery (timer + uevent socket), CPU, memory, temperature, net speed on timers. |
| Scripts | `custom_script` children, line per update. |
| IPC | event stream, `bar_texts`, keyboard layout. |

All provider data lands in `SystemState` through
`SystemState::apply(SystemUpdate) -> bool`, which bumps `generation` on a
real change. `SystemState` is shared by every output.

### 4.5 Explicitly out of scope so far

The step 12 plan listed as out of scope: tooltips and any other popup
(menus were added later), notifications, rich script output, per-widget
damage, theming from the system. No widget library, no sliders, no
calendar, no notification server, no OSD exist in the codebase.

## 5. Configuration model

The user's config is a Rust binary crate that depends on `locus` and
calls `locus::run(config())`. A `#[test] config_is_valid` validates it
before rebuild. There is no runtime config file and no hot reload
(deferred by decision); every change to bar options needs a rebuild of
the user crate. Schema types are `serde` `Serialize + Deserialize` with
`#[serde(default)]`, because the compositor serializes the bar section to
JSON for the bar process.

```rust
pub struct BarConfig {
    pub enabled: bool,
    pub position: BarPosition,          // Top | Bottom
    pub height: u32,                    // logical px, default 28
    pub font: Vec<String>,              // fallback order
    pub left: Vec<WidgetConfig>,
    pub center: Vec<WidgetConfig>,
    pub right: Vec<WidgetConfig>,
    pub style: BarStyle,
}

pub struct BarStyle {
    pub background: Color, pub foreground: Color, pub dim: Color,
    pub accent: Option<Color>,          // None → active border colour
    pub urgent: Option<Color>,          // None → urgent border colour
    pub padding: f32, pub spacing: f32, pub margin: f32,
    pub decoration: Decoration,
    pub icon_size: Option<f32>,
}

pub struct WidgetStyle {                // per-widget overrides
    pub font: Option<Vec<String>>,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub decoration: Option<Decoration>,
    pub icon_size: Option<f32>,
}

#[non_exhaustive]
pub enum WidgetConfig {
    Workspaces(WorkspacesOptions), Layout(LayoutOptions), Title(TitleOptions),
    Clock(ClockOptions), Battery(BatteryOptions), Volume(VolumeOptions),
    Microphone(VolumeOptions), Network(NetworkOptions), NetSpeed(NetSpeedOptions),
    Bluetooth(BluetoothOptions), Temperature(TemperatureOptions), Cpu(CpuOptions),
    Memory(MemoryOptions), Tray(TrayOptions), Mpris(MprisOptions),
    KeyboardLayout(KeyboardLayoutOptions),
    CustomScript { command, interval_ms, style, commands },
    IpcText { name, style, commands },
}

pub struct VolumeOptions {
    pub format: String,                 // "{icon} {percent}%"
    pub format_muted: String,           // "MUTE"
    pub icons: Vec<String>,             // equal bands over 0..=max
    pub step: u32, pub max: u32,        // percent, 5 and 100
    pub hide_muted: bool,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}

pub struct ClockOptions {
    pub format: String,                 // "%a %d %b  %H:%M"
    pub alt_format: Option<String>,     // left click toggles
    pub timezone: Option<String>,       // IANA name or fixed offset
    pub commands: ClickCommands,
    pub style: WidgetStyle,
}
```

- Each listed widget carries its own options, so one kind may appear
  several times with different options (two clocks, for example).
- Colours are `"#rrggbb[aa]"` on the wire; durations are `_ms` integers.
- Formats use `{placeholder}` with `{{`/`}}` escapes; validation rejects
  unknown placeholders and names the widget (`right[3] (cpu)`).
- Global appearance (compositor side) has border width and
  active/inactive/urgent colours, corner radius, background and the
  dialog scrim colour. The bar defaults its accent and urgent colours to
  the border colours.
- Default palette (Tokyo Night-like): background `#1a1b26`, foreground
  `#c0caf5`, dim `#565f89`.

An excerpt of the shipped template (`config-template/src/main.rs`):

```rust
WidgetConfig::Volume(VolumeOptions {
    style: right(GRAY3),
    icons: vec!["\u{f028}".into()],
    format_muted: "\u{f075f}".into(),
    ..Default::default()
}),
WidgetConfig::Clock(ClockOptions {
    style: right(GRAY4),
    format: "\u{f0e18} %a, %d %b %y".into(),
    ..Default::default()
}),
```

## 6. IPC and events

- Socket `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock` (dir `0700`),
  exported as `LOCUS_SOCKET`. One compact JSON object per line, at most
  1 MiB. Every request carries `v` = `PROTOCOL_VERSION` (currently `1`)
  and an optional `id` echoed by the reply.
- Example: `{"v":1,"id":7,"type":"action","action":{"type":"focus_next"}}`
  → `{"v":1,"id":7,"type":"ok"}`.
- Requests: `version`, `state`, `workspaces`, `windows`, `action`,
  `subscribe`, `unsubscribe`, `set_bar_text`, `bar_texts`, `frame_stats`.
- Events: `workspace_focused`, `layout_changed`, `focus_changed`,
  `title_changed`, `track_changed`, `scratchpad_changed`, `urgent`,
  `outputs_changed`, `bar_text_changed`, `keyboard_layout_changed`.
  Topics: `workspace`, `layout`, `focus`, `title`, `track`, `scratchpad`,
  `urgent`, `outputs`, `bar_text`, `keyboard`, `all`.
- Compositor `Action` vocabulary: `FocusNext`, `FocusPrev`,
  `FocusWindow`, `MoveColumn`, `ResizeColumn`, `SetColumnWidth`,
  `SetLayout`, `CycleLayout`, `FocusWorkspace`, `SendToWorkspace`,
  `FocusOutput`, `SendToOutput`, `ToggleScratchpad`, `Close`, `Spawn`,
  `PowerOutputs`, `NextKeyboardLayout`, `PrevKeyboardLayout`, `Quit`.
  There is no action to talk to the bar (open a popup, show an OSD);
  the only bar-directed IPC is `set_bar_text`.
- Additive fields and new request types need no protocol bump (unknown
  fields are ignored, unknown types return `unknown_request`). Renaming or
  removing anything is a protocol break.
- `locusctl` mirrors every request (`locusctl action toggle-scratchpad
  term`, `locusctl bar-text mode resize`, `locusctl subscribe all`).
- Volume keys today are ordinary bindings that `Spawn` a command (e.g.
  `wpctl`); the compositor has no audio knowledge.

## 7. Constraints any design must respect

| Constraint | Detail |
| --- | --- |
| Language | Rust only, stable 1.99, edition 2024. |
| Async | No tokio anywhere (banned by `cargo-deny`). Event loops are `calloop`; the one D-Bus thread runs zbus on `async-io` with a local executor. |
| Licenses | Permissive only: MIT, Apache-2.0, BSD, ISC, Zlib. GPL/LGPL dependencies are flagged and rejected. |
| Safety | `unsafe_code = "deny"` workspace-wide; clippy pedantic as errors; no `unwrap` outside tests. |
| Crate boundaries | D-Bus, PipeWire and sysfs only in `locus-bar` (or a new first-party client with its own row in the DAG table). Config schema in `locus-config`, wire types in `locus-ipc`, both pure. |
| Rendering | Bar today is CPU (`tiny-skia` + `cosmic-text`). A GPU toolkit would be a new dependency stack; `wgpu` is deferred for the compositor. |
| Config | Compiled Rust structs with `serde` defaults; every option validated with clear errors. No runtime config file. |
| Versioning | Before 1.0, any new public config field or new `Action` variant is a minor bump (breaking for struct-literal users); new IPC types are additive. |
| Product | Strict tiling: no floating toplevels. Animations short (100–200 ms) and functional. Stateless across restarts. Multi-output: popups belong to the output whose bar opened them. |
| Robustness | A crash of a GUI client must not affect the compositor; supervised clients restart with backoff. Unreachable services hide their widgets instead of failing. |
| Idle cost | An idle session commits nothing except clock ticks; GUI elements must not poll or redraw while unchanged. |
| Testing | Everything testable without a GPU: PNG paint snapshots (`insta`) at scale 1 and 2 with a fixture font, navigation tables, provider tests against private `dbus-daemon` and fake services, end-to-end tests of the real bar binary against a headless compositor. PipeWire is checked by hand. |
| Build | All builds and tests run in a Docker dev container (`make build|test|lint|ci`, `make nested` for a nested session). |
| Process | Every change starts with a written plan in `docs/plans/changes/NNN-*.md` and bumps the version. |

## 8. Gaps relevant to this research

| Needed for | Missing today |
| --- | --- |
| Any rich popup | 2D widget layout inside a popup, hover/pressed states, focus ring, drag (slider), pointer motion tracking outside menus, animations in the bar. |
| Keyboard use | xkb in the bar (only raw evdev codes), text entry. |
| Volume panel | Per-application streams, device list and default device switching, balance, input monitoring levels; all need more of the PipeWire graph than the two default nodes. |
| Calendar | Month grid, navigation, week numbers, locale first weekday, any event source (ICS files, CalDAV, Evolution Data Server, khal). |
| Notifications | An `org.freedesktop.Notifications` server, popup stack on a layer surface, actions, urgency, timeouts, do-not-disturb, history, inline replies, images. |
| OSD | A way for volume/brightness keys to show feedback (IPC request or D-Bus), and a brightness provider (no backlight widget exists). |
| Theming | System theme (GTK/portal colour scheme, accent) is not read. |
| Accessibility | No AT-SPI, no screen reader support in the bar. |

## 9. Research request

### 9.1 Elements to cover

1. Volume and audio panel opened from the `volume` / `microphone`
   widgets: master slider, mute toggle, per-app streams, output and input
   device selection, optional OSD on volume keys.
2. Calendar popup opened from the `clock` widget: month grid, month and
   year navigation, today marker, week numbers, time zones (several
   clocks may be configured), optional event list.
3. Notifications: daemon, popup stack, actions, history panel, do not
   disturb indicator in the bar.
4. Shared primitives: button, toggle, slider (horizontal and vertical),
   list with selection, scrollable area, separators, icons, progress bar,
   optionally text entry.
5. Optionally: media (MPRIS) panel with artwork and seek, network and
   Bluetooth panels, power menu.

### 9.2 Questions to answer

1. **Architecture.** Extend the bar's own engine (tiny-skia + cosmic-text
   + layer-shell popups) into a small retained widget layer, or adopt a
   Rust GUI toolkit for popups (iced, egui, Slint, Xilem/Masonry,
   cosmic's libcosmic, gtk4-layer-shell via gtk-rs, others)? Judge each
   by license, async runtime (tokio is banned), layer-shell and
   `xdg_popup`-from-layer support, CPU vs GPU rendering, binary size,
   memory, startup time, idle wakeups, HiDPI and fractional scale, text
   shaping, theming, accessibility, and testability without a GPU (PNG
   snapshots).
2. **Process boundaries.** Should panels live in `locus-bar`, in a new
   first-party client (for example `locus-shell` or `locus-notify`) with
   its own supervisor, or in the compositor? Where does the notification
   server belong, given the bar may restart?
3. **Surface model.** Popup (`xdg_popup` of the bar, grab, dismissed on
   outside click) versus layer surface (`top`/`overlay`, on-demand
   keyboard) per element; how notifications stack per output; which output
   gets a notification; behaviour with the session locked and with
   fullscreen scratchpads.
4. **Interaction design.** Open/close gestures (click, hover, keybinding,
   IPC), keyboard navigation and focus order, slider behaviour (wheel
   step, drag, click to jump, fine adjustment), dismissal rules, how
   animations fit 100–200 ms, how panels look with powerline, pill and box
   decorations.
5. **Data sources.** PipeWire objects and properties needed for streams
   and device switching (compare `wpctl`, WirePlumber, `pavucontrol`,
   `pwvucontrol`); calendar data options and their dependencies; the
   freedesktop notification spec version and capabilities to implement.
6. **Configuration API.** Rust struct shapes that fit section 5
   (`#[serde(default)]`, per-widget options, `WidgetStyle` overrides,
   validation errors), with the smallest breaking surface; whether a
   panel's options belong inside the widget's options (`VolumeOptions {
   panel: Option<VolumePanel> }`) or in a separate section.
7. **IPC.** New requests or events needed (e.g. `show_osd`,
   `toggle_panel`, notification counts for the bar), kept additive.
8. **Theming.** Reuse `BarStyle` colours, read the system colour scheme
   through the XDG desktop portal, or both.
9. **Accessibility and locale.** Screen reader support (AccessKit,
   AT-SPI), first weekday and month names from the locale, RTL text.
10. **Prior art.** What Waybar, eww, AGS/Astal, ironbar, swaync, mako,
    dunst, SwayOSD, COSMIC applets and niri-based setups do well or badly
    for each element.

### 9.3 Expected deliverables

- A comparison table of the architecture options in 9.2.1 with a
  recommendation and why.
- Per element: a wireframe (ASCII is fine), states (closed, open, hover,
  pressed, disabled, muted, empty), keyboard and pointer behaviour, data
  needed and its source.
- A proposed Rust config API for each element and the shared style, in
  the shape of section 5.
- Proposed IPC additions, if any.
- A phased plan small enough for one change request per phase, each with
  its risks and how it would be tested without a GPU.
- Sources for every library, spec and prior-art claim, with versions and
  dates.

## 10. Glossary

| Term | Meaning |
| --- | --- |
| Layer shell | `zwlr_layer_shell_v1`: surfaces anchored to output edges in fixed layers, used by bars, docks, notifications, lock screens. |
| `xdg_popup` | Short-lived surface positioned relative to a parent (here the bar's layer surface), usually with a grab. |
| Exclusive zone | Area a layer surface reserves; tiles stay out of it. |
| Provider | A bar data source (PipeWire, D-Bus, sysfs, timer, IPC) feeding `SystemState`. |
| Widget | A pure view over `View { output, system }` that measures, paints and maps clicks to `Click`. |
| Hand-off | JSON the compositor writes to a client's stdin at spawn (`BarHandoff`). |
| SNI | StatusNotifierItem, the D-Bus tray protocol. |
| dbusmenu | `com.canonical.dbusmenu`, the D-Bus menu protocol tray items export. |
| MPRIS | D-Bus media player interface. |
| calloop | The callback-based event loop used by Smithay and the bar. |

## 11. References

In the repository:

- `README.md`: what Locus is.
- `docs/architecture/scope.md`: product decisions.
- `docs/architecture/workspace.md`: crates and dependency DAG.
- `docs/architecture/bar.md`: bar engine, widgets, providers, menus.
- `docs/architecture/compositor.md`: protocols, focus, popups, layers.
- `docs/architecture/ipc.md`: wire protocol and `locusctl`.
- `docs/architecture/config.md`: config crate and validation.
- `docs/architecture/deferred.md`: deferred items.
- `crates/locus-config/src/bar.rs`: bar config schema.
- `crates/locus-bar/src/engine/`, `crates/locus-bar/src/transport/`:
  painting and the popup transport.
- `config-template/src/main.rs`: the shipped example config.

External specifications:

- wlr layer shell: https://wayland.app/protocols/wlr-layer-shell-unstable-v1
- xdg shell (popups, positioner): https://wayland.app/protocols/xdg-shell
- Desktop notifications: https://specifications.freedesktop.org/notification-spec/latest/
- StatusNotifierItem: https://www.freedesktop.org/wiki/Specifications/StatusNotifierItem/
- MPRIS: https://specifications.freedesktop.org/mpris-spec/latest/
- PipeWire: https://docs.pipewire.org/
