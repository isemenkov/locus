# Change 012 Implementation Plan — Icons as their own pieces, hide options

Change request: some bar icons follow `icon_size` and some do not. Every
icon in every widget must be drawn apart from the widget's text so its
size can change independently, with a per-widget `icon_size` over the
bar's. Widgets with nothing to show (no Bluetooth device connected, a
full battery, …) get options that hide them entirely. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on change 011 and
[bar.md](../../architecture/bar.md) (widgets, text engine).

## Scope recap

### Audit: which icons follow `icon_size` today

Change 011 finds icons by codepoint: a character in the Private Use
Areas or the emoji blocks is drawn at the icon size, anything else at
the text size, wherever it came from.

| Widget | Icon source | Follows `icon_size` today |
|---|---|---|
| `workspaces` | `WorkspaceDef::icon` | only for PUA/emoji glyphs |
| `layout` | `{icon}` from `icons` | only for PUA/emoji glyphs |
| `keyboard_layout` | `{icon}` from `icons`, falling back to `{short}` | only for PUA/emoji glyphs |
| `battery`, `volume`, `microphone`, `network`, `bluetooth`, `temperature`, `cpu`, `memory` | `{icon}` from `icons`; defaults are ASCII (`BAT`, `VOL`, `MIC`, `WIFI`, `BT`, `TEMP`, `CPU`, `MEM`) | only for PUA/emoji glyphs: the defaults and symbols such as `⏻` U+23FB, `↓↑` U+2193/2191, `⌨` U+2328 stay at the text size |
| `clock`, `net_speed`, `mpris` | glyphs written literally in `format` (no `{icon}` placeholder) | only for PUA/emoji glyphs |
| `custom_script`, `ipc_text` | glyphs in the printed / sent text | only for PUA/emoji glyphs (`↓↑` in the user's net-speed script does not) |
| `tray` | images sized `bar.height - 2 * padding` | **never**: ignores both `icon_size` fields |
| `title` | none | — |

The per-widget override already exists for every widget as
`style.icon_size` (change 011); it is kept as the one place to set it.

### Icons as pieces

- A widget's line becomes a list of pieces, each text or icon, instead
  of one string. An `{icon}` placeholder always renders as an icon
  piece, whatever its characters (so `BAT`, `⏻` and flag emoji all take
  the icon size); so does a workspace's `icon`. Text pieces (literal
  format text, other placeholders, script and IPC output) keep the
  codepoint split, so a Nerd Font glyph written into a format or printed
  by a script is still an icon.
- Each icon piece is measured and drawn as its own run at the icon size,
  vertically centred, as runs are today; the text size no longer decides
  whether pieces are split.
- `tray` takes `style.icon_size`, else `bar.style.icon_size`, else
  today's `bar.height - 2 * padding`; the tray provider fetches pixmaps
  at that size.

### Hide options

Already hidden today with no option: every widget whose source is absent
(no battery, no sound server or source, no `NetworkManager`, no BlueZ
adapter, no sensor, no player, no layout reported, no tray item, empty
title, unset IPC text, no script output), and any widget whose rendered
format is empty (`format_none: ""` hides `bluetooth` with nothing
connected). The new options name the states where a widget has a source
but nothing worth showing, following i3status-rust's `hide_full` /
`hide_missing` style: `hide_<state>`, `bool`, default `false` (today's
look).

| Widget | Option | Hides when | Format it replaces |
|---|---|---|---|
| `bluetooth` | `hide_disconnected` | adapter powered, no device connected | `format_none` |
| `bluetooth` | `hide_off` | no adapter powered | `format_off` |
| `battery` | `hide_full` | status `Full` or `NotCharging` (plugged in, not charging: also a charge threshold) | `format_full` / `format` |
| `network` | `hide_disconnected` | no primary connection | `format_disconnected` |
| `volume`, `microphone` | `hide_muted` | muted | `format_muted` |
| `mpris` | `hide_paused` | player paused or stopped | `format` |

No option for: `workspaces`, `layout`, `title`, `clock`, `tray` (hidden
when empty), `temperature`, `cpu`, `memory`, `net_speed` (always have a
value once sampled), `custom_script`, `ipc_text` (empty output hides).

Out of scope: `keyboard_layout` hidden with a single layout (the bar is
not told how many layouts there are); threshold hiding for
`temperature`/`cpu`/`memory`/`net_speed` (hide below `warning`, below a
rate); marking icons in script / IPC output beyond the codepoint split.

## Sources of truth

- `crates/locus-bar/src/engine/{text,format}.rs` (`pieces`, `is_icon`,
  `render`, `icon`), `crates/locus-bar/src/widgets/*.rs` (`Label`, `Cx`).
- `crates/locus-bar/src/widgets/tray.rs`, `engine/paint.rs`
  (`tray_icon_size`), `transport/layer_shell.rs`, `providers/dbus/mod.rs`
  (tray pixmap size).
- `crates/locus-config/src/{bar,validate}.rs`.
- i3status-rust block docs (`battery.hide_full`, `hide_missing`) for
  option naming.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where per-widget icon size lives | Keep `style.icon_size` (exists on every widget since 011) | One override path with `font`, `foreground`, …; no new field needed. |
| What is an icon | `{icon}` values and workspace icons always; elsewhere PUA/emoji by codepoint | Placeholders are known icons; free text has no other marker. |
| Line type | `Line(Vec<(String, bool)>)` in `engine::text`; `render` returns it, marking placeholders named in a widget's icon list | Smallest change to `Label` and `Cx::{measure,draw}`. |
| Tray size | `style.icon_size` → `bar.style.icon_size` → `height - 2 * padding` | "All icons" includes tray icons; the fallback keeps today's look. Changes the tray size of configs that already set `bar.style.icon_size` (the user's: 16 → 18 px). |
| Hide option names | `hide_<state>` per state, `bool`, default `false` | Self-describing, maps one-to-one to the `format_<state>` it suppresses; precedent in i3status-rust. A single shared `hide` would mean something different on each widget. |
| `battery.hide_full` covers `NotCharging` | Yes | A threshold-limited laptop on AC reports `NotCharging` forever; hiding only `Full` would never trigger. |
| Version | `0.4.0`, minor; tagged; template moves to `v0.4.0`; section states `IPC protocol version 1` | New public fields on option structs break exhaustive struct literals (change 011 precedent); tray size change is a default-behaviour change. |

## Files created / modified

- `crates/locus-config/src/bar.rs`: hide fields on `BatteryOptions`,
  `VolumeOptions` (+ `MicrophoneOptions` remote), `NetworkOptions`,
  `BluetoothOptions`, `MprisOptions`; docs of `icon_size`.
- `crates/locus-bar/src/engine/{text,format}.rs`: `Line`, icon-marking
  `render`.
- `crates/locus-bar/src/widgets/{mod,system,layout,keyboard,workspaces,
  clock,title,tray}.rs`: lines instead of strings; hide options; tray
  size.
- `crates/locus-bar/src/engine/paint.rs`,
  `transport/layer_shell.rs`, `providers/dbus/mod.rs`: tray size source.
- Tests (below); `config-template/` (tag, README),
  `~/.config/locus` built against it.
- `docs/architecture/{bar,config}.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml`, default-config wire snapshot.

## Phase A — Icon pieces

`Line`, `render` marking icons, `Label` and the custom widgets on lines,
`Cx` always splitting icon runs. Paint snapshots with `icon_size: None`
unchanged.

## Phase B — Tray size

Size resolution, provider fetch size, layer-shell refresh.

## Phase C — Hide options

Config fields, widget checks, validation untouched (bools).

## Phase D — Template, docs, version

## Tests

- `locus-bar` unit: `render` marks `{icon}` pieces; ASCII and non-PUA
  icons come out as icon pieces; literal glyphs still split by codepoint.
- `locus-bar/tests/icons.rs`: battery with `icons: ["BAT"]` and
  `icon_size` larger than the text measures wider than without;
  per-widget `style.icon_size` beats the bar's; workspace icon `W`
  scaled; tray measure follows `icon_size` and falls back unchanged.
- `locus-bar/tests/system.rs`: each hide option hides in its state and
  shows otherwise (bluetooth none/off, battery full/not charging/
  discharging, network disconnected, volume/microphone muted, mpris
  paused/stopped/playing).
- `locus-config/tests`: serde defaults (`false`), round trip, wire
  snapshot.

## Definition of done

- `make ci` green.
- `Cargo.toml` at `0.4.0`; `CHANGELOG.md` `## [0.4.0] - <date>` with
  `### Added` (hide options), `### Changed` (icon pieces, tray size,
  **Breaking:** new option fields), `IPC protocol version 1`.
- Template on `v0.4.0`; roadmap row `done`; architecture docs updated;
  `~/.config/locus` builds.

## Open risks to watch during implementation

- Splitting icon runs at equal sizes changes run boundaries; shaping
  across a split (ligatures, kerning between icon and text) may move
  pixels in existing snapshots.
- Tray pixmaps re-fetch on size change; check the provider handles a
  config-driven size like a scale change.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Pieces always shaped as separate runs | One run when the icon size equals the text size | Separate runs moved glyphs by sub-pixels in three paint snapshots; one run keeps bars without `icon_size` pixel-identical. |
| Bluetooth hide flags to be confirmed | `hide_disconnected` and `hide_off`, as proposed | Agreed with the user. |
| Template unchanged apart from the tag | Template `bluetooth` sets `hide_disconnected` and `hide_off` instead of `format_none`/`format_off` | User request during implementation. |
| `LayoutIcons` defaults unchanged | Carousel, card-multiple and grid Material Design glyphs; template per-widget icon sizes for `layout`, `keyboard_layout`, `volume` | User requests during implementation. |
| Tray provider and layer-shell changes | None needed | Both already take the size from `widgets::tray_icon_size`. |

## Status

Done, 0.4.0. `make ci` green: 906 tests, 0 failures. `~/.config/locus`
builds and its test passes. Manual check on hardware pending: tray and
`{icon}` sizes at `icon_size` 18, hide options toggling live.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| `keyboard_layout.hide_single` | Bar does not know the layout count | `KeyboardLayout` in IPC state |
| Threshold hiding for `temperature`/`cpu`/`memory`/`net_speed` | Not requested | `hide_below` per widget |
