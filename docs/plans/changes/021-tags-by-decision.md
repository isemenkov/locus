# Change 021 Implementation Plan — Tag-due rules, tags on request

Change request: a version is tagged when the maintainer asks for it.
Written rules say when a tag is due; `make ci` warns about a due tag
instead of failing, and the maintainer decides. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[process.md](../../process.md#versioning) and plan
[019](019-local-ci.md).

## Scope recap

- **Tags on request.** Any version may stay `(untagged)`. Dropping the
  marker and running `make release` happens when the maintainer asks;
  the agent never does it on its own.
- **A tag is due** when any untagged version since the last tag has:
  1. a **Breaking:** entry: configs pinned to the old tag must move
     deliberately;
  2. a `### Security` section, or a fix for a crash or data loss that
     users on the last tag hit;
  3. a wire format change: the IPC protocol version differs from the
     one the last tagged section states, or the event log `VERSION`
     changed;
  4. a `config-template/` change that uses an API or option the last
     tag lacks: a fresh config from the template does not build on
     that tag.
- **`make ci` warns** (prints `tag due: <version>: <reason>`, passes)
  for rules 1, 2 (`### Security` only) and 3 (IPC protocol). Crash fixes
  and rule 4 are judged by hand: the agent states "tag due" and why in
  its report when a change hits one.
- **`### Added` alone no longer needs a tag**; the current "must be
  tagged" failure goes.
- **Unchanged:** `release-check` and `dist` refuse an untagged version;
  a tagged version moves the `config-template/` tags and states `IPC
  protocol version N`; untagged ones leave the template on the last tag.
- **Docs:** the rule in `process.md` and its copy in `CLAUDE.md`; the
  status of plans 006 and 007, which wait for a CI auto-tag that cannot
  happen since 019.

Out of scope:

- Versions marked tagged in `CHANGELOG.md` but never tagged in git
  (`0.1.4`, `0.2.0`, `0.3.0`, `0.4.0`, `0.5.0`, `0.5.1`; only `v0.1.0`
  is on `origin`). See open risks.
- Detecting rule 4 automatically: needs building the template against
  the last tag's sources, a fetch and a second build per `make ci`.

## Sources of truth

- `xtask/src/release.rs` (`section_problems`, `needed_tag`,
  `latest_tag`, `check`, `protocol_version`; tests
  `features_and_breaking_changes_must_be_tagged`,
  `the_needed_tag_follows_the_section`, `this_checkout_names_one_tag`).
- `xtask/src/main.rs` (`ci` steps).
- `docs/process.md` § Versioning, `CLAUDE.md` § Every change bumps the
  version.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Who tags | The maintainer, on request | User decision. |
| When a tag is due | Rules 1–4 above | Each one leaves users of the last tag on something broken, unsafe or out of step with the template; features alone do not. |
| CI on a due tag | Warn, pass | User decision: the warning informs, the maintainer decides. |
| Sections checked | Every untagged section above the last tagged one | A breaking entry in `0.5.3` is still unreleased at `0.5.6`. |
| Rule 3 check | IPC protocol from `crates/locus-ipc/src/lib.rs` vs `IPC protocol version N` in the last tagged section | Already parsed by `check`; the event log version is not stated in the changelog, so it is judged by hand. |
| Date check | Kept | Unrelated to tagging. |
| Version | Patch, untagged: next free after the last landed change | Tooling: no config API, `locusctl`, IPC or behaviour change. |

## Files created / modified

- `xtask/src/release.rs`: `section_problems` without the tag rule; new
  `tag_due` returning the reasons; tests.
- `xtask/src/main.rs`: `ci` prints the `tag_due` warnings.
- `docs/process.md`, `CLAUDE.md`.
- `docs/plans/changes/006-version-per-change.md`,
  `docs/plans/changes/007-native-bar-widgets.md`: status only.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`.

## Phase A — xtask

- `section_problems`: date check only.
- `tag_due(changelog, protocol) -> Vec<String>`: walks sections from the
  top until the first tagged one; one reason per hit (`0.5.3: breaking
  change`, `0.5.4: security fix`, `IPC protocol 2, last tag states 1`).
- `ci` calls it after the checks and prints each as `tag due: …`.

## Phase B — Docs

- `process.md` and `CLAUDE.md`: tags on request; the four rules;
  `make ci` warns for 1–3; the agent reports crash fixes and rule 4.
  Remove "`make ci` fails on an untagged section that needs a tag".
- Plan 006 status and roadmap row: "first auto-tag pending" becomes
  "first `make release` pending (CI tagging removed in 019)".
- Plan 007 status: note that CI tagging was removed in 019 and
  `v0.1.4` was never tagged.

## Tests

- Unit (xtask): untagged `### Added` section gives no problem and no
  warning; **Breaking:** entry two sections below the top warns naming
  that version; `### Security` warns; a mention of **Breaking:** inside
  an entry does not; IPC protocol differing from the last tagged
  section warns; the walk stops at the first tagged section;
  `needed_tag` returns `None` for an untagged `### Added` section.
- `this_checkout_names_one_tag` passes with `0.5.6 (untagged)` holding
  `### Added`.
- `make ci` green; on this checkout it prints no warning (no breaking,
  security or protocol change since `0.5.1`).

## Definition of done

- `make ci` green.
- `Cargo.toml` bumped one patch; `CHANGELOG.md` section `(untagged)`
  with `### Changed`: tags are made on request; `make ci` warns when a
  tag is due (breaking change, security fix, IPC protocol change)
  instead of requiring one for every feature.
- Docs updated; roadmap rows 006 and 021 updated.

## Open risks to watch during implementation

- `config-template/` names `v0.5.1`, which does not exist on `origin`,
  so a fresh config from the template fails to fetch `locus`. Not
  fixed here: tagging `v0.5.1` (or moving the template to `v0.1.0`)
  is the maintainer's call.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Rule 3 checks the IPC protocol only; event log version judged by hand | `tag_due` also compares `locus_wm::log::VERSION` with `event log format version N` in the last tagged section; `process.md` and `CLAUDE.md` name it in the tagged section's statement | Every tagged section already states it; maintainer approved. |
| `tag_due(changelog, protocol)` | `tag_due(changelog, Formats)` with IPC protocol and event log version; `ci` calls `warn_tag_due(root)` | Second wire format. |
| No `tag due` warning on this checkout | `tag due: 0.5.3: security fix` | The plan missed 0.5.3's `### Security` section. |
| Roadmap row 021 | Duplicate stale 021 row removed | Left from an earlier draft of the plan. |

## Status

Done, version `0.5.7` (untagged). `make ci` green. On this checkout it
warns `tag due: 0.5.3: security fix` (the
`### Security` entry for the removed unmaintained zbus crates), not
nothing as planned: rule 2 counts every `### Security` section. New
xtask tests:
`an_untagged_section_only_needs_a_date`, `a_feature_is_no_reason_to_tag`,
`breaking_and_security_entries_below_the_top_are_due`,
`wire_formats_other_than_the_last_tag_states_are_due`,
`without_a_tagged_section_only_entries_count`;
`features_and_breaking_changes_must_be_tagged` removed.

| Deferred | Why | Where it would go |
|---|---|---|
| Missing git tags for changelog-tagged versions | Release decision | `make release` on those commits, or a template change |
| Automatic check of rule 4 | Needs a template build against the last tag | `xtask template` against a fetched tag |
