# Change 014 Implementation Plan — Template icons, off-state colour

Change request: pick the best icons for every template bar widget
except `layout` and `keyboard_layout`. Also, a muted `volume` or
`microphone` widget draws its text in the bar's `dim` colour, which the
template sets to `GRAY1`, near invisible on the widgets' grey
segments; a muted widget should keep the widget's foreground like the
unmuted one; the same for a disconnected `network` (the user's
follow-up). `volume` and `microphone` draw their on and off icons at
one size (second follow-up), and a muted one is laid out like the
unmuted one, `{icon} {percent}%` with an off icon picked like the on
icons (third follow-up). Listed in [roadmap.md](../../roadmap.md#change-requests).
Builds on change 012 and [bar.md](../../architecture/bar.md).

## Scope recap

### Icons

Material Design glyphs of the template's `JetBrainsMono Nerd Font`
(names from Nerd Fonts' `glyphnames.json`, each checked present in the
installed font):

| Widget | Before | After |
|---|---|---|
| `network` wifi | `fa-wifi`, one icon | `md-wifi_strength_outline`, `_1` … `_4` by strength |
| `network` other | `md-shield_lock` | `md-vpn` |
| `network` disconnected | `md-lan_disconnect` | `md-network_off_outline` |
| `net_speed` | default `{down} ↓↑ {up}` | `md-download {down} md-upload {up}` |
| `bluetooth` | `md-bluetooth` | `md-bluetooth_connect` (shown only while connected) |
| `volume` | `fa-volume_high`, one icon, `icon_size` 24 | `md-volume_low` / `_medium` / `_high` by volume, bar's `icon_size` 18 |
| `temperature` | `md-fire` | `md-thermometer_low` / `md-thermometer` / `md-thermometer_high` by heat |
| `battery` | `md-battery_high`, one icon | `md-battery_outline`, `_10` … `_90`, `md-battery` by charge |
| `battery` charging | same as discharging | `md-battery_charging` |
| `cpu` | bar's `icon_size` 18 | `icon_size` 20 (the user's follow-up) |
| `microphone` | `icon_size` 16 | bar's `icon_size` 18, as `volume` (second follow-up) |

Kept: `ethernet`, `microphone` (on/off), `cpu`, `memory`, both clocks.

### Muted icons

`VolumeOptions` (`volume`, `microphone`) gains `icons_muted:
Vec<String>`: the `{icon}` values while muted, picked by level like
`icons`; empty, the default, keeps `icons`, so existing configs draw
as before. The template's muted formats become `{icon} {percent}%`,
icons `md-volume_off` (`f0581`, same 18-unit box as
`md-volume_high`) and `md-microphone_off`.

### Off-state colour

`volume` and `microphone` (one function, `widgets/system.rs`) draw a
muted state, and `network` a disconnected one, in the widget's
resolved foreground, not `bar.style.dim`. The state's own format
(`format_muted`, `format_disconnected`) already tells it apart.

Out of scope: the other `dim` users (`bluetooth` off, `mpris` paused,
workspaces).

## Sources of truth

- `config-template/src/main.rs`.
- `crates/locus-bar/src/widgets/system.rs` (volume, network label colour).
- Nerd Fonts `glyphnames.json` (master), installed
  `JetBrainsMonoNerdFont-Regular.ttf` charset.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Icon set | Material Design (`md-`) only | One family draws at one size and weight; the FA glyphs needed their own `icon_size`. |
| Level icons | Lists by level where the widget supports them | Strength, volume, heat and charge show at a glance. |
| Volume and microphone icon size | Both on the bar's `icon_size` 18, no override | One size for on and off icons of both widgets. Each widget's on and off glyphs already share one scale in the font (MD 24-unit grid, checked by bounding box), so the widgets' differing `icon_size` was the mismatch. |
| Muted icons | New `icons_muted` list, empty falls back to `icons` | `format_muted` with literal glyphs can't follow the level and lays out apart from `format`; a list makes muted `{icon} {percent}%` match the unmuted widget. No validation: empty is valid. |
| Off-state colour | Widget foreground for muted volume/microphone and disconnected network, no new option | The user's request; the glyph already shows the state. A new colour option is more API for no gain. |
| Version | `0.5.1`, patch, tagged | `icons_muted` is a backwards-compatible config builder addition, so a feature: patch before 1.0, and a section with `### Added` is tagged. Template tags move to `v0.5.1`; IPC protocol 1 and log format 1 unchanged. |

## Files created / modified

- `config-template/src/main.rs`: icons, formats, volume and
  microphone `icon_size`.
- `crates/locus-config/src/bar.rs`: `VolumeOptions::icons_muted`.
- `crates/locus-bar/src/widgets/system.rs`: off-state colour, muted
  icon list.
- `config-template/Cargo.toml`, `config-template/README.md`: tag
  `v0.5.1`.
- `crates/locus-bar/tests/system.rs` for the off-state colour and
  `icons_muted`.
- `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`, `docs/roadmap.md`,
  `docs/architecture/bar.md` (if it states muted is dim);
  `~/.config/locus` copied from the template.

## Phase A — Off-state colour

Muted volume/microphone and disconnected network use
`cx.resolve(&options.style).foreground`.

## Phase B — Template icons, docs, version

## Tests

- Muted `volume` and `microphone` and disconnected `network` labels
  take the widget's foreground, not `dim`.
- Muted `volume` picks `{icon}` from `icons_muted` by level; empty
  `icons_muted` falls back to `icons`.
- `config_is_valid` in the template.

## Definition of done

- `make ci` green; template builds.
- `Cargo.toml` at `0.5.1`; `CHANGELOG.md` `## [0.5.1] - 2026-10-16`
  (tagged, IPC protocol version 1) with `### Added` (`icons_muted`),
  `### Changed` (template icons) and `### Fixed` (off-state colour).
- `config-template/` tags at `v0.5.1`.
- Roadmap row `done`; `~/.config/locus` updated.

## Open risks to watch during implementation

- MD volume glyphs at 18 may look smaller than the old FA one at 24;
  check on hardware.
- Users who relied on dim to spot mute or disconnect lose that cue;
  the state's glyph stays.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Muted formats were literal glyphs; 0.5.1 untagged | `icons_muted` option, muted `{icon} {percent}%`; 0.5.1 tagged with template tags moved | User's follow-up: the running bar showed the muted icon missing and the mic off icon apart from the on one; muted should draw like unmuted |
| Microphone kept `icon_size` 16 | Dropped for the bar's 18, as `volume` | User's follow-up: on and off icons of both widgets one size |
| Tests in `system.rs` only | Also re-recorded `paint__{native_widgets,network_kinds,volume_levels}`: `MIC OFF`, `OFF`, `MUTE` now in the foreground | Those snapshots draw the off states |
| No wire snapshot change | Re-recorded `default_config__default_config_wire_format` and `serde__default_bar_wire_format`: one added `"icons_muted": []` each; `MicrophoneOptions` serde mirror gained the field | The config serializes every field; additive with `#[serde(default)]`, so older configs still parse |

## Status

Done, 0.5.1. `make ci` green: 912 tests, 0 failures. `~/.config/locus`
updated from the template and built in the dev container. Manual check
on hardware pending: icons by level, volume and microphone icon size
at 18, muted and disconnected widgets readable. Microphone `icon_size`
follow-up and `icons_muted` included in that run.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| `bluetooth` off and `mpris` paused still draw in `dim` | Not asked; the template hides bluetooth off and has no `mpris` | Same foreground rule |
