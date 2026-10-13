# Change 002 Implementation Plan — Documentation reorganization

Change request: the documentation is messy; reorganize it. Agreed scope:
restructure `docs/`, split `ARCHITECTURE.md` into one file per section,
add entry points, give the process rules one home while `CLAUDE.md`
keeps a short copy. Listed in
[roadmap.md](../../roadmap.md#change-requests).

## Scope recap

The problems this change fixes:

- **`docs/` is flat and mixes four kinds of file:** the living
  architecture doc, the roadmap, 17 historical step plans, and 5 raw
  research files (330 KB of `.txt`/`.markdown` with spaces and curly
  quotes in their names). Change plans have their own folder; step plans
  do not.
- **No entry point:** there is no root `README.md` and no index of
  `docs/`. The only user guide is `config-template/README.md`.
- **Process rules exist in three places:** `CLAUDE.md`,
  `implementation-plan.md` ("Change requests") and `ARCHITECTURE.md`
  §17. The versioning rules exist only in `CLAUDE.md`.
- **Stale text:** `ARCHITECTURE.md` opens with "No code exists yet";
  the `implementation-plan.md` header says step 13 is implemented and the
  other crates are empty; §17's ten-item build order does not match the
  17 steps that were run.
- **`ARCHITECTURE.md` is 1,770 lines (114 KB)** in one file, with a
  `12a` section.
- **`implementation-plan.md` does three jobs:** roadmap, status tracker
  and process rules.

Out of scope: rewriting the content of architecture sections beyond
stale sentences and cross-reference links; editing the text of
historical step and change plans beyond their links; the content of the
research files; `config-template/README.md` beyond links; a docs site
generator (mdBook etc.).

## Sources of truth

- `CLAUDE.md` and `implementation-plan.md` "Change requests": the
  current process and versioning rules, merged into `docs/process.md`
  without changing their meaning.
- `ARCHITECTURE.md` as of `9691c22`: the content split into
  `docs/architecture/`.
- `git tag` (`v0.1.0`) and `Cargo.toml` (`0.1.1`): the version state.
- `xtask/src/install.rs`, `dist/`, `config-template/README.md`: what the
  root README says about installing and configuring.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Target layout | See "Files created / modified" | One folder per kind of doc; the folder name says what it is. |
| Architecture split | `docs/architecture/<topic>.md`, one per section, no numbers in file names; `docs/architecture/README.md` holds the intro, the structural model and the ordered table of contents | Topic names survive adding a section (no more `12a`); the index keeps reading order. |
| Old `§N` references in historical plans | Left as written; the architecture index carries an "old section → file" table | Plans are records of their time; one mapping table keeps every old reference resolvable. |
| §17 "Build order" | Its history goes to the roadmap intro, its process paragraph to `process.md`; the section is dropped | It is history and process, not architecture. |
| Roadmap file | `implementation-plan.md` → `docs/roadmap.md`, holding the step table, change-request table and dependency notes; process text removed | The name says what it is; process lives in one place. |
| Step and change plans | `docs/plans/steps/NN-<slug>.md`, `docs/plans/changes/NNN-<slug>.md` (no `-implementation-plan` suffix) | The folder says they are plans; slugs make the list readable. |
| Research files | `docs/research/` with kebab-case names, content unchanged, `.markdown` → `.md` | No spaces or curly quotes in paths; links no longer need `<…>` or `%20`. |
| Process home | `docs/process.md`: plan workflow, plan format, versioning, where docs go | One full copy; `CLAUDE.md` keeps a short version linking to it (user choice). |
| Root `README.md` | What Locus is, status, build and install, configure, doc map | No entry point exists today. |
| Code references | `xtask/src/deps.rs` message → `docs/architecture/workspace.md`; `xwayland/mod.rs` comment → `docs/architecture/compositor.md` | The only two places code points into the docs. |
| Moves | `git mv` | History follows the files. |
| Version | No bump: `0.1.1` is already a patch ahead of `v0.1.0`; docs are a patch. Changelog line under `## [Unreleased]` → Changed | CLAUDE.md versioning rule. |

## Files created / modified

```
README.md                              new
CLAUDE.md                              paths, short rules + link to process.md
CHANGELOG.md                           Unreleased → Changed
xtask/src/deps.rs                      DAG error message path
crates/locus-compositor/src/xwayland/mod.rs  doc comment path
config-template/README.md              links (if any point into docs/)
docs/
  README.md                            new: index
  process.md                           new
  roadmap.md                           ← implementation-plan.md
  architecture/
    README.md                          intro, structural model, contents, old § map
    scope.md          (§1)    workspace.md   (§2)    core.md     (§3)
    layout.md         (§4)    rules.md       (§5)    wm.md       (§6)
    animation.md      (§7)    config.md      (§8)    compositor.md (§9)
    render.md         (§10)   ipc.md         (§11)   bar.md      (§12)
    wallpaper.md      (§12a)  diagnostics.md (§13)   testing.md  (§14)
    morphly-map.md    (§15)   deferred.md    (§16)
  plans/
    steps/00-scaffolding.md … 16-hardening.md   ← stepN-implementation-plan.md
    changes/001-wallpaper.md, 002-docs-reorg.md ← changes/NNN-*-implementation-plan.md
  research/
    design-chat.txt, concept-analysis-chat.txt, compositor-research-chat.txt,
    hci-evaluation.md, architecture-blueprint.md
Removed: docs/ARCHITECTURE.md, docs/implementation-plan.md, docs/changes/
```

Step slugs: 00-scaffolding, 01-core, 02-layout, 03-rules, 04-animation,
05-wm-track, 06-wm-overlays, 07-config, 08-compositor, 09-render, 10-ipc,
11-bar-engine, 12-bar-widgets, 13-udev, 14-protocols, 15-xwayland,
16-hardening.

## Phase A — Moves

`git mv` the plans and research files to their new paths; rename
`implementation-plan.md` → `roadmap.md`.

## Phase B — Architecture split

Split `ARCHITECTURE.md` at its `## N.` headings into the topic files
(heading becomes `# <Title>`, `###` → `##`, content otherwise verbatim);
write `architecture/README.md`; rewrite "section N" / "§N" in the split
files as links to the topic file; fix the stale intro; move §17 out.

## Phase C — New docs and process

Write `docs/process.md`, `docs/README.md`, root `README.md`; trim the
roadmap to roadmap content and fix its stale header; update `CLAUDE.md`.

## Phase D — Links and code references

Script-rewrite every relative link in `docs/`, `README.md`,
`CLAUDE.md`, `CHANGELOG.md`, `config-template/README.md` to the new
paths; update the two code references; changelog line.

## Tests

- A link check over every `*.md`: each relative link target exists
  (anchors into the architecture files included).
- `grep` finds no `ARCHITECTURE.md`, `implementation-plan.md` or
  `docs/changes/` outside the historical text the old-§ map explains.
- Split check: the concatenated topic files contain every non-heading
  line of the old `ARCHITECTURE.md` §1–§16.
- `cargo xtask deps` and `cargo check -p xtask` in docker (string
  change only).

## Definition of done

- Layout as above; no file left in `docs/` root but `README.md`,
  `process.md`, `roadmap.md`.
- Link check clean.
- `CLAUDE.md` rules point at the new paths; `process.md` matches them.
- Version stays `0.1.1`; `CHANGELOG.md` `## [Unreleased]` → Changed has
  the reorganization line.

## Open risks to watch during implementation

- **Broken anchors:** heading text changes on split (`## 9. Compositor
  shell` → `# Compositor shell`); links with `#anchors` into the old
  file need re-pointing.
- **Large research files:** moved, not edited; a diff tool may show them
  as delete + add if `git mv` similarity drops (it should not: content
  unchanged).
- **Tools or habits pointing at `docs/ARCHITECTURE.md`:** only the two
  code references found; personal notes elsewhere are not tracked.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Two code references | Three: `deny.toml`'s `tokio` ban reason also cited `ARCHITECTURE.md §9, §12` | Found by the stale-reference grep. |
| `docs/process.md` adds "docs" to the change kinds needing a plan | Kept the `CLAUDE.md` list (feature, fix, refactor, dependency bump, tooling change) | The move must not change the rules. |
| `cargo xtask deps`, `cargo check -p xtask` in docker | Full `make ci` instead, after change 003 | The first run failed only in `release::tests::this_checkout_names_one_tag`, failing on `master` since `8e862ea` and unrelated to the docs; fixed in [003](003-release-test-between-releases.md). |

## Status

Implemented 2026-10-13, phases A–D. Link check over every tracked
`*.md` (targets and anchors): clean. Split check: every non-heading
line of the old §1–§16 is in `docs/architecture/`, except the 8 lines
whose cross-references became links. No `ARCHITECTURE.md`,
`implementation-plan.md` or `docs/changes/` references left outside the
historical plans and the old-section table. `make ci` green (with
change 003): 829 nextest tests, doctests, `cargo deny`, template.

| Deferred | Why | Where it would go |
|---|---|---|
| Rewriting `§N` and old paths in historical plans' text | Plans are records; the old-section table resolves them | — |
| A docs site (mdBook) | Not asked | `docs/book.toml` |
