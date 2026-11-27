# Change 046 Implementation Plan — Scratchpad icon and label

Change request: the bar's scratchpad zone shows the scratchpad terminal
as "T", the first letter of its name `term` uppercased
(`crates/locus-bar/src/widgets/workspaces.rs`). Workspaces can show an
icon or a label instead of their number; scratchpads cannot. The
maintainer wants an icon there in the user config and the template.
Listed in [roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) and
[config.md](../../architecture/config.md).

## Scope recap

`Scratchpad::icon(..)` and `Scratchpad::label(..)` in the config
builder. The bar's scratchpad item shows the icon (drawn as an icon
line, like a workspace icon), else the label, else today's first
letter uppercased. The name stays the id used by rules, keys and
`locusctl`. The user config and `config-template/` give the scratchpad
terminal an icon.

Out of scope:

- Icon or label per scratchpad status (open / closed).
- Showing the scratchpad's window title or app icon.

## Sources of truth

- `crates/locus-config/src/builder.rs` (`Scratchpad`, `scratchpad`).
- `crates/locus-wm/src/config.rs` (`ScratchpadDef`), already handed to
  the bar through `BarHandoff.scratchpads` (`crates/locus-config/src/bar.rs`).
- `crates/locus-bar/src/model.rs` (`PadView`, `OutputView::new`),
  `src/widgets/workspaces.rs` (workspace icon / label text, pad text).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| API | `Scratchpad::icon(impl Into<String>)`, `Scratchpad::label(impl Into<String>)` | Mirrors `ConfigBuilder::icon` / `label` for workspaces |
| Storage | `ScratchpadDef.icon` and `.label: Option<String>`, `#[serde(default)]` | The bar already reads `ScratchpadDef` from the handoff; no new handoff field |
| Precedence | icon, then label, then first letter uppercased | Same as workspaces (icon over label over number); unset keeps today's look |
| Drawing | Icon through `Line::icon` (icon font and `icon_size`), label through `Line::from` | Same as workspace items |
| Validation | None beyond the type | Workspace icon and label have none |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` unchanged: the fields are optional with defaults, the snapshot does not change | Additive |
| Version | patch `0.5.32` (untagged) | New backwards-compatible feature, before 1.0 |
| Tag | due (already due since 0.5.31): the template uses `.icon(..)` on a scratchpad, which tag v0.5.28 cannot build | Template change the last tag cannot build |
| Icon | `\u{f018d}` (nf-md console) for `term` in both configs | Material Design glyph like the template's other bar icons |

## Files created / modified

- `crates/locus-wm/src/config.rs`, `tests/common/mod.rs` and other
  `ScratchpadDef` literals (`locus-config/tests`, `locus-bar/tests`,
  `locus-render/tests/plan.rs`)
- `crates/locus-config/src/builder.rs`, `tests/builder.rs`
- `crates/locus-bar/src/model.rs`, `src/widgets/workspaces.rs`, tests
- `config-template/src/main.rs`, `~/.config/locus/src/main.rs`
- `docs/architecture/bar.md`, `config.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Config

`ScratchpadDef` fields, builder methods, carried into the def in
`ConfigBuilder::scratchpad`. Literal `ScratchpadDef`s gain the fields.

## Phase B — Bar

`PadView.icon` / `.label` from the handoff def by name; the workspaces
widget picks the pad text by the precedence above.

## Phase C — Configs and docs

Icon on the `term` pad in the template and the user config (user
config built on request). `bar.md` workspace items paragraph,
`config.md` scratchpad paragraph. Changelog, version, roadmap row,
status.

## Tests

- Builder: `.icon("x").label("y")` lands in the `ScratchpadDef`; unset
  stays `None`.
- Bar model: `OutputView` pad carries the def's icon and label.
- Bar widget: pad text is the icon line when set, the label when only
  that is set, the uppercased first letter otherwise.
- Serde: a `ScratchpadDef` without the fields deserializes with `None`
  (an older compositor's handoff).

## Definition of done

- Phases A–C landed; `make ci` green; template builds against the
  workspace (`cargo xtask template` only if asked).
- `Cargo.toml` at `0.5.32`; `CHANGELOG.md` `## [0.5.32] - <date>
  (untagged)`, Added: `Scratchpad::icon` and `Scratchpad::label`: the
  bar shows them instead of the name's first letter; the template's
  scratchpad terminal has an icon.
- Roadmap row 046 `done`; status filled; icon seen in the bar live.

## Open risks to watch during implementation

- The default-config wire format snapshot may list scratchpad fields;
  update it if the default config has pads.
- The glyph must exist in the bar's fonts (JetBrainsMono Nerd Font in
  the template's fallback list); check it renders, not a tofu box.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |

## Status

done: live-checked by the maintainer in daily use, no bugs found
(2026-11-27).

implemented, live check pending. Phases A–C landed at `0.5.32`
(untagged); `make ci` green (1144 tests), template builds against the
workspace. The default config wire format snapshot gained `"icon":
null, "label": null` on its pad. Left: build the user config and see
the icon (not a tofu box) in the bar. Tag due: the template uses
`Scratchpad::icon`, which v0.5.28 cannot build.

| Deferred | Why | Where it would go |
| --- | --- | --- |
