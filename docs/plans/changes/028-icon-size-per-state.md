# Change 028 Implementation Plan — Icon size per widget state

Change request: in the template, draw the volume icon 2 px smaller
(18 → 16) without changing the muted volume icon's size; hide the level
of muted volume and microphone. A widget's `style.icon_size` covers
every state, so the muted icon cannot keep its size; the user's answer:
add icon sizes for every icon type of every widget. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on changes 011,
012 and 014 and [bar.md](../../architecture/bar.md) (widgets, text
engine).

## Scope recap

- Every widget option struct with state formats gets one
  `icon_size_<state>: Option<f32>` per extra `format_<state>`, sizing
  every icon piece of the line drawn in that state (`{icon}` and icon
  glyphs written in the format). `None` keeps today's chain:
  `style.icon_size`, then the bar's.
  - `volume`, `microphone`: `icon_size_muted`.
  - `battery`: `icon_size_charging`, `icon_size_full`.
  - `network`: `icon_size_wifi`, `icon_size_ethernet`,
    `icon_size_other`, `icon_size_disconnected` (no base `format`, so
    every state has its own).
  - `bluetooth`: `icon_size_none`, `icon_size_off`.
- Per-icon sizes for widgets whose icons differ by value, not state:
  `layout` gets `icon_sizes: LayoutIconSizes` (`scroll`, `stack`,
  `grid`, each `Option<f32>`), `keyboard_layout` gets
  `icon_sizes: BTreeMap<String, f32>` by short name, beside `icons`.
- `Line` carries an optional icon size over the look's; `Cx::runs`
  (measure and draw) uses `line.icon_size.or(look.icon_size)`.
- Validation: every new size finite and `> 0`, like `style.icon_size`.
- Template: volume `style.icon_size: Some(16.0)`,
  `icon_size_muted: Some(18.0)`; volume and microphone
  `format_muted: "{icon}"`.

Out of scope: per-state colours or fonts, sizes by level inside one
icon list (`icons` picked by volume, charge, strength), workspace
number icons, tray icons (sized by `style.icon_size` already), widgets
with one format and no icon map (`clock`, `cpu`, `memory`,
`temperature`, `net_speed`, `mpris`, `title`, `custom_*`).

## Sources of truth

- `crates/locus-config/src/{bar,validate}.rs` (option structs,
  `MicrophoneOptions` remote mirror, size validation).
- `crates/locus-bar/src/engine/text.rs` (`Line`),
  `crates/locus-bar/src/widgets/{mod,system,keyboard,layout}.rs`
  (`Cx::runs`, labels).
- `config-template/src/main.rs`, `config-template/README.md`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Naming | `icon_size_<state>` next to `format_<state>` | Mirrors `format_<state>` and `hide_<state>` (change 012); one option per state the user can see |
| Where the size lives | `Line::icon_size: Option<f32>`, set by the label | One field reaches measure and draw through `Cx::runs`; no `Label` trait change |
| Fallback | `None` → `style.icon_size` → bar's | Existing configs unchanged |
| Layout / keyboard maps | Separate `icon_sizes` beside `icons` | Keeps `icons` types unchanged, so no breaking config change |
| Version | patch, `0.5.15` (untagged) | New backwards-compatible options |
| Tag | due (rule 4) | The template uses `icon_size_muted`, which the last tag lacks |

## Files created / modified

- `crates/locus-config/src/bar.rs`, `crates/locus-config/src/validate.rs`
- `crates/locus-config/tests/{serde,validate}.rs`
- `crates/locus-bar/src/engine/text.rs`
- `crates/locus-bar/src/widgets/{mod,system,keyboard,layout}.rs`
- `crates/locus-bar/tests/{icons,system}.rs`
- `config-template/src/main.rs`, `config-template/README.md`
- `docs/architecture/bar.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml` (version)

## Phase A — Config schema

New fields with `None` / empty defaults, the microphone mirror, serde
round trip, validation of every new size.

## Phase B — Bar

`Line::icon_size`, `Cx::runs` fallback, each label sets the size of its
state; layout and keyboard layout look up their per-icon size.

## Phase C — Template and docs

Template values above, README icon size paragraph, `bar.md` widget
notes, changelog, version.

## Tests

- Config: defaults serialize to nothing new; each new size rejected
  when not finite or `<= 0`, with its field path.
- Bar: for volume muted/unmuted, battery charging/full, network each
  state, bluetooth none/off, layout and keyboard layout, the line's
  icon size is the state's option, else `None`; measured width grows
  with a larger state size.
- Template builds (`make ci`).

## Definition of done

- Phases A–C landed, `make ci` passes.
- `Cargo.toml` at `0.5.15`; `CHANGELOG.md` `## [0.5.15] - <date>
  (untagged)` with the new options under Added and the template change
  under Changed.
- Roadmap row and this plan's status filled; report says "tag due"
  (rule 4).

## Open risks to watch during implementation

- Release test checking the template against the last tag may fail
  once the template uses a new field; check how change 014 handled
  `icons_muted`.
- `Cx::runs` fast path compares icon and text size; it must use the
  line's size.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Template volume `style.icon_size` 16 | Volume and microphone `style.icon_size` 17, both `icon_size_muted` 18 | Maintainer asked for 17 after trying 16 |

## Status

done (2026-11-01, `0.5.15` untagged; tag due: the template uses
`icon_size_muted`, which the last tag lacks)

| Deferred | Why | Where it would go |
| --- | --- | --- |
