# Change 011 Implementation Plan — Bar icon size, layout icons, keyboard layout widget

Change request: icons in bar widgets are drawn at the text size and
cannot be made bigger; the `layout` widget only shows the layout's name.
Let icons be drawn at their own size, give `layout` an icon form, and add
a `keyboard_layout` widget showing the active xkb layout as text or as an
icon. Listed in [roadmap.md](../../roadmap.md#change-requests). Builds
on [bar.md](../../architecture/bar.md) (widgets, text engine, model),
[ipc.md](../../architecture/ipc.md) (events, `state`) and
[compositor.md](../../architecture/compositor.md) (seat keyboard).

## Scope recap

- **Icon size.** Icons in the bar are font glyphs: Nerd Font glyphs in
  `icons` lists, literal glyphs in `format` strings, workspace icons.
  The text engine splits every string it draws into text and icon runs
  and draws icon runs at the icon size, each run centred vertically. An
  icon is a character in the Private Use Areas (U+E000–U+F8FF,
  U+F0000–U+10FFFD; every Nerd Font glyph) or in the emoji blocks
  (U+1F1E6–U+1F1FF regional indicators, U+1F300–U+1FAFF, U+2600–U+27BF).
  `BarStyle::icon_size: Option<f32>` sets it for the bar (logical
  pixels; `None` = the text size, today's look), `WidgetStyle::icon_size`
  overrides it per widget.
- **`layout` icons.** `LayoutOptions` gains `format` (default `{name}`,
  today's look) with placeholders `{name}` and `{icon}`, and
  `icons: LayoutIcons { scroll, stack, grid }`. `format: "{icon}"` is
  the icon form, `"{icon} {name}"` both.
- **`keyboard_layout` widget.** New `WidgetConfig::KeyboardLayout(
  KeyboardLayoutOptions)`, kind `keyboard_layout`. Placeholders
  `{short}` (the layout's entry in `keyboard.layout`, e.g. `us`),
  `{name}` (xkb's name, e.g. `English (US)`), `{icon}` (from
  `icons: BTreeMap<String, String>` keyed by `{short}`, falling back to
  `{short}`). Default format `{short}`. Left click and wheel switch to
  the next / previous layout; click commands override as for other
  widgets. Hidden until the compositor reports a layout.
- **Compositor → bar.** The compositor reads the active layout from
  smithay's xkb state after every key and after config reload, and on a
  change sends `Event::KeyboardLayoutChanged { layout }` on a new topic
  `keyboard`. `Message::State` gains `keyboard: Option<KeyboardLayout>`
  (`#[serde(default)]`) so a fresh subscriber has the current value.
  `KeyboardLayout { index, short, name }`.
- **Switching.** New `Action::NextKeyboardLayout` and
  `Action::PrevKeyboardLayout` (bindable, used by the widget's clicks),
  through smithay's `KeyboardHandle::with_xkb_state` → `set_layout`.

Out of scope: tray icon size (tray icons are images sized to the bar
height less padding; a separate option if wanted); a `locusctl`
command to switch layouts (`locusctl action` already runs any action if
it supports the new variants — checked during Phase C, deferred if not);
per-window layouts.

## Sources of truth

- smithay 0.7.0 `input/keyboard/mod.rs`: `KeyboardHandle::with_xkb_state`,
  `XkbContext::{set_layout, cycle_next_layout}`,
  `Xkb::{active_layout, layout_name, layouts}`.
- cosmic-text 0.x `Buffer`, already wrapped by
  `crates/locus-bar/src/engine/text.rs` (`Run`, `measure`, `draw`).
- `crates/locus-bar/src/widgets/{mod,layout,system}.rs`,
  `crates/locus-bar/src/engine/format.rs` (`render`, `icon`).
- `crates/locus-config/src/{bar,config,validate}.rs`.
- `crates/locus-ipc/src/{message,request}.rs`, `Event::BarTextChanged`
  as the pattern for a compositor-level (non-`StateChange`) event.
- `crates/locus-compositor/src/{input,ipc_server,state}.rs`.
- Nerd Fonts glyph ranges (all in the PUA).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| What counts as an icon | PUA + emoji codepoint ranges above, detected per character in `Cx::measure` / `Cx::draw` | Covers `{icon}` placeholders and glyphs written literally in formats and workspace names, with no config change. |
| Icon size unit | Logical pixels, `Option<f32>`, bar-wide in `BarStyle`, per widget in `WidgetStyle` | Matches `padding`/`spacing`; `None` keeps today's rendering exactly. Validation: `> 0` and `<= bar.height`. |
| Truncation with icons | Runs are drawn left to right; the width limit cuts the run it falls in with `…` and drops the rest | Only `title` and `mpris` shrink; keeps one ellipsis. |
| Layout icons type | Struct `LayoutIcons { scroll, stack, grid }`, default Nerd Font glyphs | One field per `LayoutKind`; default format `{name}` keeps the glyphs unused unless asked for. |
| Keyboard icons type | `BTreeMap<String, String>` keyed by short name | Layouts are user-defined strings. |
| `{short}` source | The `index`-th comma-separated entry of `keyboard.layout`; xkb's name if the list is shorter or empty | xkb exposes only long names. |
| Layout tracking | `LocusState` keeps the last `KeyboardLayout`; compared after each `keyboard.input` and after the keymap is set | Cheap; catches xkb group-switch options (`grp:alt_shift_toggle`) and our actions alike. |
| IPC | New event variant, topic and optional `state` field; no `PROTOCOL_VERSION` bump | Additive: `Event` and `Message` are `non_exhaustive`, unknown fields ignored; no protocol bumps before 1.0. |
| Version | `0.2.1`, patch: new backwards-compatible features. Tagged (`### Added`); template moves to `v0.2.1`; section states `IPC protocol version 1` | Process rules. Adding fields to `LayoutOptions` and `BarStyle`/`WidgetStyle` follows the precedent of change 004 (struct literals use `..Default::default()`); the template's `LayoutOptions` literal gets `..Default::default()`. |

## Files created / modified

- `crates/locus-config/src/bar.rs`: `icon_size` on `BarStyle` and
  `WidgetStyle`; `LayoutOptions::{format, icons}`, `LayoutIcons`;
  `KeyboardLayoutOptions`, `WidgetConfig::KeyboardLayout`, kind name.
- `crates/locus-config/src/validate.rs`: `icon_size`, layout and
  keyboard formats' placeholders.
- `crates/locus-core/src/action.rs`: `NextKeyboardLayout`,
  `PrevKeyboardLayout`.
- `crates/locus-ipc/src/{message,request}.rs`: `KeyboardLayout`,
  event, topic, `State::keyboard`.
- `crates/locus-compositor/src/{input,state,ipc_server}.rs`: track,
  publish, switch.
- `crates/locus-bar/src/engine/text.rs`, `widgets/mod.rs`: icon runs.
- `crates/locus-bar/src/widgets/{layout,keyboard}.rs`, `widgets/mod.rs`,
  `model.rs`, `providers/locus_ipc.rs`: layout format, new widget, model
  field fed from `state` and the event.
- `crates/locus/src/prelude.rs`: `KeyboardLayoutOptions`, `LayoutIcons`.
- `crates/locusctl/src/print.rs`: print the new event.
- Tests (below); `config-template/src/main.rs` (`..Default::default()`
  on `LayoutOptions`, a `keyboard_layout` widget, tag `v0.3.0`),
  `config-template/{Cargo.toml,README.md}`.
- `docs/architecture/{bar,ipc,compositor,config}.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml`, wire-format snapshot of the default
  config.

## Phase A — Icon size

Config fields and validation; icon/text run split in the text engine;
`Cx::measure`/`Cx::draw` use it. With `icon_size: None` every paint
snapshot is unchanged.

## Phase B — `layout` format and icons

`LayoutOptions` fields, widget renders through `format::render`.

## Phase C — Keyboard layout end to end

Actions, compositor tracking and IPC, bar model and provider, widget,
`locusctl` printing.

## Phase D — Template and docs

## Tests

- `locus-bar` unit: run splitting (PUA, emoji, mixed, empty).
- `locus-bar/tests/paint.rs`: a widget with `icon_size` larger than the
  text measures wider and paints taller glyph pixels; existing snapshots
  unchanged.
- `locus-bar/tests/layout.rs`: `{icon}`, `{name}`, both.
- `locus-bar/tests/model.rs` / `ipc_provider.rs`: `keyboard` from
  `state` and from the event; widget hidden while `None`; clicks map
  to the actions; `{short}`/`{icon}` fallback.
- `locus-config/tests`: serde round trip, bare `"keyboard_layout"`,
  `icon_size` validation, unknown placeholders.
- `locus-ipc`: event/topic declaration-order tests extended.
- `locus-compositor/tests/keys.rs`: a two-layout keymap; the actions
  switch the layout and publish one event each; a no-op switch on a
  single layout publishes nothing; `state` carries the layout.

## Definition of done

- `make ci` green.
- `Cargo.toml` at `0.3.0`; `CHANGELOG.md` `## [0.3.0] - <date>` with
  `### Added` (icon size, layout icons, keyboard layout widget,
  actions, IPC event) and `IPC protocol version 1`.
- Template on `v0.3.0`; roadmap row `done`; architecture docs updated.
- Manual check on hardware: icons larger, layout switches update the bar
  with `grp:` options and with clicks.

## Open risks to watch during implementation

- Vertical centring of runs at two sizes may look off for fonts whose
  glyph boxes are not centred; may need baseline alignment instead.
- Emoji fonts are bitmap (Noto Color Emoji); cosmic-text scales them,
  but colour glyph rendering in `draw` must be confirmed.
- smithay may not expose a layout-changed callback; polling after each
  key is the fallback already planned.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `locusctl` switch command deferred | `locusctl action next-keyboard-layout` / `prev-keyboard-layout` added | `locusctl` tests require a subcommand per action; two lines each. |
| Actions handled by the compositor directly | `wm` turns them into `Effect::SwitchKeyboardLayout { forward }`, the compositor runs it | Same path as `PowerOutputs`; actions stay recorded in the event log. |
| — | Layout switch actions do not key-repeat and run without an output | Holding the key would spin through layouts; switching needs no output. |
| — | `widget_options` network branch moved to `network_options` | Clippy `too_many_lines` after the new branches. |
| Version `0.2.1`, a patch | Minor, `0.3.0`, with **Breaking:** entries | New public fields on `BarStyle`, `WidgetStyle` and `LayoutOptions` and new `Action` variants break configs written with exhaustive struct literals or matches; the user's config hit it. |
| Template: `keyboard_layout` in the right group, `icon_size` 16 | In the left group after `layout`, `{icon}` as `us`/`ua` flag emoji, `icon_size` 18; title moved to the center group | User requests during implementation. |

## Status

Done, 0.3.0. `make ci` green: 900 tests, 0 failures. Manual checks on
hardware pending: icon size at 18 px in the template bar, colour flag
emoji rendering (needs an emoji font such as Noto Color Emoji), layout
switches from `grp:` options and from clicks updating the bar.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| Tray icon size option | Not glyphs; separate request | `TrayOptions::icon_size` |
