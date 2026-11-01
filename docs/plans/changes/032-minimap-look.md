# Change 032 Implementation Plan — Minimap colours and label gap

Change request: in the workspaces widget the minimap is near invisible.
Its columns take the bar's `dim` and its focused column the bar's
`accent`; with the maintainer's palette `dim` equals the widget
background (GRAY1) and `accent` (GRAY2) is one step off the active
item's background (GRAY3), so unfocused columns vanish and the focused
one barely shows. Also the label sits almost on the minimap (bar 24 px:
text centred at 12, minimap top at 17). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[029](029-workspace-item-style.md), [030](030-minimap-above-underline.md).

## Scope recap

- `WorkspacesOptions` gets `minimap_style: MinimapStyle`:
  - `background: Option<Color>` — fill behind the strip; `None` draws
    none (asked by the maintainer in review of this plan).
  - `column: Option<Color>` — unfocused columns; `None` keeps `dim`.
  - `focused: Option<Color>` — the focused column; `None` keeps `accent`.
  - `viewport: Option<Color>` — the viewport outline; `None` keeps the
    widget's foreground.
  - `height: f32` (default 3) and `bottom: f32` (default 2): the strip's
    thickness and its distance above the bottom line (today's constants).
  - `label_gap: Option<f32>` — with `Some(g)` the minimap item's label
    is centred in the space from the bar's top to `g` logical px above
    the strip; `None` keeps today's centring on the bar.
- Paint: `Cx::draw` gains a vertical centre argument (or a sibling
  `draw_at`) so the workspaces widget can place its minimap item's
  text; other widgets unchanged.
- Validation: colours as elsewhere; `height`, `bottom` finite and
  `>= 0`, `label_gap` finite and `>= 0` (`InvalidBarStyle`, field
  `<group>[i].minimap_style.<field>`).
- `MinimapStyle` exported from `locus::prelude`.
- Template and the maintainer's config set `minimap_style` (background
  GRAY1, column GRAY5, focused WHITE1, viewport FOREGROUND, height 2,
  bottom 1, label_gap 2); not built.

Out of scope: minimap on inactive workspaces, rounded segments.

## Sources of truth

- `crates/locus-config/src/bar.rs`, `crates/locus-config/src/validate.rs`.
- `crates/locus-bar/src/widgets/{mod,workspaces}.rs`.
- `docs/architecture/bar.md` (workspaces widget paint order).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Colours | Own `MinimapStyle` with `None` → today's palette | Minimap colours currently borrowed from `dim` / `accent`, which also colour labels; a palette that suits labels can hide the strip |
| Strip geometry | `height` / `bottom` options from today's constants | Lets a 24 px bar trade strip size for label room |
| Label gap | Only the minimap item's label moves up, centred in `[0, strip top - label_gap]` | Other items keep their centre; moving all labels would shift text in bars without a minimap. Risk: active label sits higher than neighbours (see Open risks) |
| Defaults | Everything unset reproduces 0.5.18 pixels | No visible change for existing configs; snapshot tests stay |
| Version | patch, `0.5.19` (untagged) | New backwards-compatible options |
| Tag | due, not new (template already needs options newer than `v0.5.13`) | Rule 4 |

## Files created / modified

- `crates/locus-config/src/bar.rs`, `crates/locus-config/src/validate.rs`
- `crates/locus-config/tests/{validate,serde}.rs` (+ snapshot if the
  wire format snapshot shows defaults)
- `crates/locus-bar/src/widgets/{mod,workspaces}.rs`
- `crates/locus-bar/tests/paint.rs` (+ snapshot)
- `crates/locus/src/prelude.rs`, `config-template/src/main.rs`
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Config

`MinimapStyle`, field, defaults, doc comments, validation and tests.

## Phase B — Bar

Constants replaced by options; segment colours from `MinimapStyle`;
text y for the minimap item; `Cx::draw` vertical position.

## Phase C — Docs and user config

`bar.md`, changelog, version, roadmap row, status. Then the
maintainer's `~/.config/locus/src/main.rs` values (not built unless
asked).

## Tests

- Paint: custom `column` / `focused` / `viewport` colours appear in the
  strip pixels; defaults keep the existing snapshot.
- Paint: with `label_gap` the minimap item's text pixels end at least
  `label_gap` above the strip; other items' text unchanged.
- Validate: negative / NaN `height`, `bottom`, `label_gap` rejected.
- Serde: default options round-trip, unset fields not serialized.

## Definition of done

- Options work, defaults pixel-identical, `make ci` passes.
- `0.5.19` in `Cargo.toml`, `## [0.5.19] - 2026-11-01 (untagged)` in
  `CHANGELOG.md`.
- `bar.md`, roadmap row, status filled.

## Open risks

- Raised active label looks misaligned with neighbours; if so, the
  alternative is a taller bar or a thinner, lower strip (`height` 2,
  `bottom` 1) with `label_gap` unset.

## Deviations

- `background` colour added and the template set (maintainer's
  follow-ups before implementation); `MinimapStyle` added to the
  prelude so configs can name it.
- `Cx::draw_at` beside `Cx::draw` (position as `(x, centre)`) rather
  than a new argument on `draw`, so other widgets are untouched.

## Status

done, `0.5.19` (untagged). Defaults are pixel-identical (existing
snapshots unchanged). Not built: the template (builds against its tag,
which predates the option, as with 029 and 031) and the maintainer's
config. `make ci` passes; one earlier run failed
`locus-compositor::xwayland xterm_maps_as_a_tile` (code untouched by
this change), which passed alone and on the next full run.

| Deferred | Why | Where it would go |
| --- | --- | --- |
