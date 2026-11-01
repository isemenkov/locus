# Change 031 Implementation Plan — Padding per widget

Change request: the bar's `style.padding` (room left and right inside
each widget) is one value for every widget. Add a per-widget override,
so one widget (the maintainer's workspaces widget, to 0) gets its own
padding while the rest keep the bar's. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) (widget style chain) and
[029](029-workspace-item-style.md) (`item_padding`).

## Scope recap

- `WidgetStyle` gets `padding: Option<f32>`: logical px left and right
  inside this widget, instead of the bar's `style.padding`. `None`
  (default) keeps today's behaviour.
- `Look` gets `padding: f32`, resolved by `Cx::resolve` like the other
  fields (widget's, else bar's). Every widget that pads reads
  `look.padding` instead of `Cx::padding()`:
  - text widgets through the shared `Label` impl (clock, battery,
    volume, network, script, ipc, stats, mpris, ...);
  - `title`, `layout`;
  - `tray` (outer edges and the gap between icons);
  - `workspaces`: outer edges, and the fallback of `item_padding` when
    that is unset.
- The tray's default icon size (`height - 2 · padding` when no icon
  size is set) uses the tray widget's resolved padding, found the same
  way as its own `icon_size` today.
- `Cx::padding()` is removed once unused.
- Validation: each widget's `style.padding` finite and `>= 0`, as the
  bar's (`InvalidBarStyle`, field `<group>[i].style.padding`).
- Template: the workspaces widget sets `style.padding: Some(0.0)`
  (the maintainer's request); other widgets unchanged.

Out of scope: separate left / right padding, vertical padding, menu
padding (menus keep the bar's), per-layout window width (asked
separately, not decided).

## Sources of truth

- `crates/locus-config/src/bar.rs` (`WidgetStyle`),
  `crates/locus-config/src/validate.rs`.
- `crates/locus-bar/src/widgets/` (`mod.rs` `Cx`, `Look`, `Label`;
  `tray.rs`, `title.rs`, `layout.rs`, `workspaces.rs`).
- `docs/architecture/bar.md` (style chain).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where | `WidgetStyle.padding`, beside `icon_size` / `icon_gap` | Same override chain as the other style fields; every widget kind already has a `style` |
| Resolution | In `Look`, read by widgets | One place resolves the chain; no widget can forget the override |
| Workspaces `item_padding` unset | Falls back to the widget's padding | Today it falls back to "the bar's padding", which was the only padding; the widget's own is the nearer one |
| Tray icon default size | From the tray's own padding | Padding and icon size stay one look per widget |
| Menus | Keep the bar's padding | Popups, not widgets; no style of their own |
| Version | patch, `0.5.18` (untagged) | New backwards-compatible option |
| Tag | due, not new: the template already needs options newer than `v0.5.13` (change 029) | Rule 4 |

## Files created / modified

- `crates/locus-config/src/bar.rs`, `crates/locus-config/src/validate.rs`
- `crates/locus-config/tests/validate.rs`, `crates/locus-config/tests/serde.rs` (if literals need it)
- `crates/locus-bar/src/widgets/{mod,tray,title,layout,workspaces}.rs`
- `crates/locus-bar/tests/paint.rs` (+ snapshot)
- `config-template/src/main.rs`
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Config

Field, doc comment, validation with its test.

## Phase B — Bar

`Look.padding`, widgets switched, `Cx::padding()` removed, tray icon
size from its padding.

## Phase C — Template and docs

Template workspaces padding 0; `bar.md` style chain gains `padding`;
changelog, version, roadmap row, this plan's status.

## Tests

- Validation: negative and non-finite widget `style.padding` rejected
  with the field path; `0` accepted.
- Width: a label widget with `style.padding: Some(p)` measures
  `text + 2p`; unset measures as today (bar padding).
- Workspaces with `style.padding: Some(0.0)` and `item_padding` unset:
  items take 0 too; with `item_padding` set, outer edges 0 and items
  `item_padding`.
- Pixel snapshot: workspaces widget at padding 0 next to a widget at
  the bar's padding.
- Existing snapshots unchanged (no padding set anywhere).
- `make ci` passes.

## Definition of done

- Phases A–C landed, `make ci` passes.
- `Cargo.toml` at `0.5.18`; `CHANGELOG.md` `## [0.5.18] - 2026-11-01
  (untagged)` with the option under Added.
- Roadmap row and this plan's status filled.

## Open risks to watch during implementation

- Powerline decorations draw their arrow inside the widget's span; at
  padding 0 the text may run into the arrow. Check the snapshot; if it
  does, record it rather than add an arrow margin in this change.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| `serde.rs` literals only if needed | `serde__default_bar_wire_format` and `locus` `default_config_wire_format` snapshots gain `"padding": null` per widget style | Additive `#[serde(default)]` field; literals needed no change |

## Status

done, `0.5.18` (untagged). The open risk did not occur: a powerline's
arrow is added outside the widget's content (`decor::extra_width`), so
text at padding 0 does not reach it. Not built: the template (builds
against its tag, which predates the option, as with 029) and the
user config. `make ci` passes.

| Deferred | Why | Where it would go |
| --- | --- | --- |
