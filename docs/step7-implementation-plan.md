# Step 7 Implementation Plan — Config

Detailed plan for `locus-config`, `locus::default_config()` and the
`config-template/` crate per [implementation-plan.md](implementation-plan.md).
Builds on [step 6](step6-implementation-plan.md) (its deviations table is
the baseline). Background: [ARCHITECTURE.md](ARCHITECTURE.md) sections 1
(product scope: workspaces with labels, bindings, scratchpads, visuals),
2 (DAG), 5 (rules), 6 (`WmConfig`), 7 (`AnimationConfig`), 8
(configuration), 12 (bar receives its config section), 13 (errors read
like a compiler) and 14 (testing).

## Scope recap

Step 7 turns the plain-data settings the pure crates already accept into
one user-facing config with a builder and loud validation. Covered:

- **Schema types** in `locus-config`, all `Serialize + Deserialize`:
  `Config` = `WmConfig` + rules + key bindings + workspace labels/icons +
  appearance (borders, corner radius, colours) + keyboard (xkb names,
  repeat) + autostart + bar section skeleton.
- **Keys:** `xkeysym::Keysym` re-exported as `Key`, `Modifiers` as
  `bitflags` (`SUPER`, `ALT`, `CTRL`, `SHIFT`).
- **Builder API** (plain functions, no macros): `Config::builder()`,
  `Scratchpad::new`, `Rule::app_id(..)` sugar over `locus_rules::Rule`,
  `cmd([..])`. Fallible inputs never panic; their errors surface from
  `validate()` with the caller's source location.
- **`Config::validate() -> Result<ValidConfig, ConfigErrors>`**: every
  check the type system cannot do, all errors collected, rendered like
  compiler output. `ValidConfig` owns the compiled `RuleSet`.
- **Step 5/6 deferrals closed:** duplicate scratchpad names, rules or
  bindings naming undefined pads, out-of-range workspace numbers, defined
  pads no rule can claim, animation/timeout ranges.
- **`locus` crate:** `prelude`, `default_config()`, `run(Config) ->
  ExitCode` (validates, prints errors; the compositor call lands in
  step 8).
- **`config-template/`** starter crate with `config_is_valid`, checked in
  CI against the workspace `locus` via a path patch.

Out of scope: runtime config file / hot reload (§16). Output settings
(mode, scale, position, primary): need real outputs, step 13. Bar widget
options beyond the skeleton (steps 11–12 extend it). System theme colours
(follow-up once render exists). Key binding *lookup* and xkb keymap
compilation (step 8). Any Wayland or I/O.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| DAG | Unchanged: `locus-config` → core, wm. `locus-wm` re-exports its building blocks as modules: `pub use locus_rules as rules; pub use locus_layout as layout; pub use locus_anim as anim;`. | Config needs `Rule`, `LayoutStyle`, `AnimationConfig`; adding three edges to the table for types `wm` already exposes in `WmConfig` would only widen the graph. |
| New deps | `xkeysym` (pure, no I/O; the type Smithay/xkbcommon use, so step 8 needs no conversion) and `bitflags` 2 with `serde`, both in `[workspace.dependencies]`; versions pinned at implementation. `cargo xtask deps` purity check must still pass. | §8 "keys are `xkeysym` constants, modifiers are `bitflags`". |
| `Config` shape | `Config { wm: WmConfig, rules: Vec<Rule>, bindings: Vec<Binding>, workspaces: Vec<WorkspaceDef>, appearance: Appearance, keyboard: KeyboardConfig, autostart: Vec<Command>, bar: BarConfig }`, `#[serde(default)]`, `Default` = empty rules/bindings, no labels. Scratchpad *definitions* stay in `WmConfig::scratchpads`; their keys are ordinary bindings to `ToggleScratchpad`. | One source of truth per fact: `wm` already owns pads; a pad key is just a binding, so duplicate-key detection covers it. |
| `Binding` | `{ mods: Modifiers, key: Key, action: Action }`. Identity for duplicates = `(mods, key.to_lower())` — `Shift` is part of `mods`, so `SUPER+SHIFT+a` and `SUPER+SHIFT+A` collide. | xkb reports the shifted keysym; normalising here means step 8's lookup can normalise the same way. |
| `WorkspaceDef` | `{ number: WorkspaceNumber, label: Option<String>, icon: Option<String> }`; same labels on every output. Missing number → bar shows the number. | §1 "numbered + optional label/icon". Per-output labels add config surface nobody asked for. |
| `Appearance` | `{ border: Border { width: f64, active: Color, inactive: Color, urgent: Color }, corner_radius: f64, background: Color }`. `Color` = straight-alpha RGBA `u8`s; serde as `"#rrggbb"` / `"#rrggbbaa"`; `Color::hex("#..")` for the builder. Gaps stay in `wm.style`. | Render (step 9) and bar need these; a typed colour now saves a breaking change later. |
| `KeyboardConfig` | `{ layout, variant, options, model: String (xkb RMLVO, empty = default), repeat_rate: u32, repeat_delay_ms: u32 }`. Not validated against xkb here (needs xkbcommon, I/O); step 8 fails startup naming the bad field. | Step 8 needs it to build the keymap; validating needs data files a pure crate cannot read. |
| `BarConfig` skeleton | `{ enabled: bool, position: Top\|Bottom, height: u32, font: Vec<String> (font stack), left/center/right: Vec<WidgetConfig> }`; `WidgetConfig` is `#[non_exhaustive]` enum with unit-like variants for every §12 widget plus `CustomScript { command, interval_ms }` and `IpcText { name }`. Default layout = workspaces, title \| clock \| tray, volume, battery. | Unblocks step 11 (implementation-plan dependency notes). Widget options and decorations are added by steps 11–12 behind `#[serde(default)]`, never by renaming. |
| Builder errors | Builder methods take plain inputs (`&str`, `u8`, arrays) and record a `ConfigError` with `#[track_caller]`'s `Location` instead of panicking or returning `Result`. Stored in `Config` as `#[serde(skip)] pending: Vec<ConfigError>`; `validate()` reports them first. `build()` returns `Config` (§8 example unchanged). | A chain of 40 builder calls with `?` or `unwrap` everywhere is the ergonomics problem §8 wants to avoid; the location makes `scratchpad name "my term" … at src/main.rs:14:10` read like a compiler error. |
| Builder sugar | `Config::builder()` → `ConfigBuilder` with `workspaces(n)`, `label(n, s)`, `icon(n, s)`, `layout(kind)`, `default_width(..)`, `gaps(inner, outer)`, `animation(..)`, `bind(mods, key, action)`, `scratchpad(Scratchpad)`, `rule(RuleBuilder)`, `autostart(cmd)`, `appearance(..)`, `keyboard(..)`, `bar(..)`. `Scratchpad::new(name, cmd).key(mods, key).output(name)` expands into a `ScratchpadDef`, a binding and — unless `.no_rule()` — an auto rule `scratchpad:<name>` matching `.app_id(..)` if given. `Rule::app_id(p)` / `title(p)` / `role(r)` + `.all/any/not` combinators, effect setters, `.name(s)` (default name derived from the matcher, e.g. `app_id=firefox`), `.example_match(ex)` / `.example_reject(ex)` where `&str` converts to an app-id-only `WindowProps`. | §8 sample compiles as written. The auto rule closes the "pad nobody claims" trap below for the common case. |
| `cmd` | `cmd(["foot", ...]) -> Command`; empty argv records `empty_command` at the call site and yields a placeholder that `validate` never lets through. | `Command::new` is fallible; same builder-error path. |
| Validation | Collect all, in declaration order, each naming what it is about: rule errors (wrapped `RuleErrors`, one entry each); `duplicate_binding` (both locations/indices); `duplicate_scratchpad`; `undefined_scratchpad` (rule effect or `ToggleScratchpad` binding); `unclaimed_scratchpad` (no rule's effect names it — it could never get a window); `workspace_out_of_range` (rule effect, `FocusWorkspace`/`SendToWorkspace` `Number` binding, label/icon); `duplicate_workspace_def`; `animation_duration` (> 1000 ms); `scratchpad_timeout` (0 or > 60 s); `invalid_appearance` (negative/non-finite width or radius); `bar_height` (0); `empty_font_stack` when the bar is enabled. Plus builder errors. | Every deferral from steps 3–6 that said "step 7 rejects". Ranges are §1 "100–200 ms functional animations" with headroom, not taste. |
| Not errors | No `Quit` binding, no bindings at all, a rule `output` naming any output, unknown xkb names. | Nested/IPC use is legitimate; output names are machine-specific (step 6 risk); xkb is step 8. |
| `ConfigError` | `thiserror` enum, stable `code()`, `Option<&'static Location>` where the builder knew one. `ConfigErrors(Vec<ConfigError>)`, never empty, `Display` = one `error[code]: message` per line, `--> file:line:col` when located. | §13 "`ConfigError` renders with rule/binding names … like a compiler error"; same collection shape as `RuleErrors`. |
| `ValidConfig` | Private fields `{ config: Config, rules: RuleSet }`, only from `validate()`. Borrowing accessors `wm()`, `bindings()`, `appearance()`, `keyboard()`, `bar()`, `autostart()`, `workspaces()`, `rules()`; `into_parts(self) -> (WmConfig, RuleSet, ShellConfig)` for the compositor, which builds `wm::State` exactly once. No `Deserialize`. | Parse, don't validate (§8); rules compile once and `State::new` already takes `RuleSet` by value, so no `Arc` and no `wm` signature change. |
| Serde forms | `Key` as raw `u32` keysym (`xkeysym` `serde` feature if it has one, else a `with` module); `Modifiers` via bitflags' text form (`"SUPER \| SHIFT"`); `Color` as hex string; durations as `_ms` integers like `wm`/`anim`. | A runtime file loader (§16) can be added later without changing the schema; key *names* can be added then with an untagged `name \| raw` form. |
| `locus` crate | `pub mod prelude` (Config, builder types, `Key`, `Modifiers` consts, `Action` and its refs, `LayoutKind`, `ColumnWidth`, `cmd`, `Color`); `pub fn default_config() -> Config` (9 workspaces, Scroll, a full keymap: focus/move/resize, workspace 1–9 focus/send, layouts, close, quit, spawn `foot`, one `term` scratchpad); `pub fn run(config: Config) -> ExitCode`: validate, print `ConfigErrors` to stderr and return failure; on success print "compositor not implemented yet" and return failure until step 8 wires `Compositor::new(valid).run()`. `main.rs` = `run(default_config())`. | §8. A stub `run` with the final signature lets the template compile and test now. |
| `config-template/` | Repo-root directory, own `[workspace]` table (so Cargo does not treat it as a member), `locus = { git = "https://github.com/isemenkov/locus", tag = "v0.1.0" }`, `src/main.rs` close to §8's example, `#[test] config_is_valid`. `cargo xtask template` copies it to a temp dir and runs `cargo test --config 'patch."https://github.com/isemenkov/locus".locus.path="<root>/crates/locus"'`; part of `xtask ci`. | Users copy it as-is; CI proves it builds against the current tree, not a stale tag. The tag only resolves after step 16's release; the patch makes that irrelevant for CI. |

## Files created / modified

```
crates/locus-config/src/
  lib.rs          re-exports, crate docs (validation list, builder-error rule)
  config.rs       Config, WorkspaceDef, KeyboardConfig, Default, serde
  keys.rs         Key (= xkeysym::Keysym), Modifiers (bitflags), Binding, serde
  appearance.rs   Appearance, Border, Color (hex parse/format)
  bar.rs          BarConfig, BarPosition, WidgetConfig
  builder.rs      ConfigBuilder, Scratchpad, RuleBuilder, Example, cmd
  validate.rs     Config::validate, ValidConfig
  error.rs        ConfigError (+ code, location), ConfigErrors
crates/locus-config/tests/
  builder.rs      §8 sample, sugar → plain data equality
  validate.rs     one test per error code + multi-error ordering
  serde.rs        default config JSON round trip + insta wire snapshot
  snapshots/      error rendering + wire format
crates/locus-wm/src/lib.rs     pub use locus_rules as rules (+ layout, anim)
crates/locus/src/
  lib.rs          prelude, default_config, run
  main.rs         run(default_config())
crates/locus/tests/default_config.rs   validates; covers every Action kind
config-template/
  Cargo.toml, src/main.rs, README.md
xtask/src/main.rs   `template` command, added to `ci`
Cargo.toml          xkeysym, bitflags in [workspace.dependencies]
```

Modified docs: `ARCHITECTURE.md` §2 (config-template layout, wm
re-exports), §8 (schema, builder-error rule, validation list, `run` stub),
§12 (bar skeleton), §14 (template CI); `implementation-plan.md` (step 7
status); `deny.toml` only if a new license appears.

---

## Phase A — Schema types

`keys.rs`, `appearance.rs`, `bar.rs`, `config.rs` with serde and
`Default`; wm re-exports. Unit tests: `Color` hex parse/format (3 invalid
forms rejected), modifiers text round trip, key `to_lower` identity.

```rust
pub struct Config {
    pub wm: WmConfig,
    pub rules: Vec<Rule>,
    pub bindings: Vec<Binding>,
    pub workspaces: Vec<WorkspaceDef>,
    pub appearance: Appearance,
    pub keyboard: KeyboardConfig,
    pub autostart: Vec<Command>,
    pub bar: BarConfig,
    #[serde(skip)]
    pending: Vec<ConfigError>,
}
```

## Phase B — Errors and validation

`ConfigError`/`ConfigErrors`, `validate()` over a hand-built `Config`
(no builder yet), `ValidConfig`. Each check is a small function pushing
into one `Vec`, run in a fixed order (builder errors, wm, workspaces,
bindings, scratchpads, rules, appearance, bar) so output is deterministic.

## Phase C — Builder

`builder.rs` producing exactly the plain data Phase B validates. Test:
the §8 sample builds, validates, and equals a hand-written `Config`.

## Phase D — `locus` crate

`prelude`, `default_config`, `run` stub, `main`. Test: default config
validates; every binding's action round-trips through serde; every
`Action` variant except `Spawn`-only ones has a default binding.

## Phase E — Template + CI

`config-template/`, `xtask template`, added to `xtask ci`; verify it runs
in the dev container (`make ci`) and that the patch overrides the git
source with no network access.

## Phase F — Docs

ARCHITECTURE.md and implementation-plan.md updates, deviations table.

---

## Tests

- `validate.rs`: one case per error code, asserting code and that the
  message names the offending rule/binding/pad/workspace; a config with
  five independent problems reports all five in phase order; a valid
  config yields a `ValidConfig` whose `rule_set()` resolves an example.
- `insta`: rendered `ConfigErrors` for a multi-error config (the
  "compiler output" users see) and the default config's JSON (schema
  diffs show in review, as §11).
- `builder.rs`: builder errors carry the test file's location; scratchpad
  sugar emits def + binding + auto rule; `.no_rule()` without another
  claiming rule → `unclaimed_scratchpad`; auto rule names unique across
  pads.
- `serde.rs`: `Config` JSON round trip (proptest over small generated
  configs: bindings, labels, colours, widget lists); unknown widget kind
  fails to deserialize with the field path.
- Template: `config_is_valid` via `xtask template`.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container
  (fmt, clippy `-D warnings`, deps DAG unchanged, purity check with the
  two new crates, nextest, deny, template).
- Every `ConfigError` variant has a test and a distinct snake_case
  `code()`.
- `cargo doc -p locus-config -p locus` without warnings; crate docs list
  every validation check and the builder-error rule.
- No `unwrap`/`expect`/panic reachable from builder calls with any input.
- ARCHITECTURE.md §2, §8, §12, §14 and implementation-plan.md updated;
  deviations recorded below.

## Open risks to watch during implementation

- **xkeysym API surface:** whether it has a `serde` feature and a
  case-folding helper is unchecked; fall back to a `with` module and a
  local ASCII/Latin-1 lowercase table. Name-based key serde waits for the
  runtime loader.
- **Shift normalisation vs xkb:** step 8 must normalise the pressed
  keysym the same way (`mods` from the effective state minus consumed
  modifiers, keysym lowercased) or bindings with `SHIFT` silently miss.
  Write that contract into §8 now.
- **Bar skeleton churn:** if step 11 finds the group/widget model wrong,
  it changes a schema nobody persists yet — acceptable, but keep
  `#[non_exhaustive]` and `#[serde(default)]` so user crates do not break
  on additions.
- **Auto scratchpad rules:** a user rule that also matches the pad's
  app id with `workspace` set conflicts (`conflicting_effects` only fires
  within one rule). Resolution order makes the later rule win; document
  "declare pads last" or check pairwise against each pad rule's examples.
- **`run` stub returning failure** could confuse anyone running the
  binary before step 8; the message says so explicitly.
- **Template tag:** `v0.1.0` does not exist until step 16; users copying
  the template earlier need a `path`/`branch` dependency. README states it.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `ConfigError` is a `thiserror` enum with a location in each variant | `ConfigError { kind: ConfigErrorKind, location }`; `ConfigErrorKind` is the `thiserror` enum. | One location field instead of one per variant. Kinds wrapping `CoreError`, `LayoutError`, `RuleError` keep the wrapped error's `code()`, so builder errors read the same as the underlying type's. |
| Builder errors stored as `pending: Vec<ConfigError>` | `pending: Vec<(BuildError, Location)>` plus private `Origins` (builder call site per binding, rule, pad, workspace def, autostart entry), both `#[serde(skip)]`; `Config: PartialEq` compares data only. | `RuleError` is not `Clone`, and `Config` should be. Origins give locations to validate-time errors (duplicate binding with both sites, rule errors, unclaimed pads); they are used only while a vector's length still matches, so a hand-edited config loses locations rather than getting wrong ones. |
| `Scratchpad` auto rule unless `.no_rule()` | Auto rule `scratchpad:<name>` exactly when `.app_id(..)` is given; no `.no_rule()`. A duplicate pad name gets no auto rule. | Without an app id there is nothing to match, so `.no_rule()` had no meaning left. A pad nobody claims is `unclaimed_scratchpad`. |
| §8 sample unchanged | Sample adds `.app_id("scratch-term")`, uses `BarConfig::default()` instead of `Bar::default_layout()`, and the test panics with the rendered errors instead of `unwrap()`. | Without the app id the sample's pad is unclaimed; `unwrap()` prints `Debug`, not the compiler-style output. |
| `Color::hex` for the builder | `Color::hex` returns `Result`; the builder has `.border(width, active, inactive, urgent)`, `.corner_radius(..)`, `.background(..)` taking hex strings and recording `invalid_color`. `.appearance(Appearance)` takes typed colours (`Color::rgb`). | A fallible `hex` inside a struct literal has no error path back to the builder. |
| — | `Width` input (`f32` = proportion, `Width::Fixed(px)`, or `ColumnWidth`) for `default_width`/rule `width`; extra builder methods `focus_new`, `.icon`; extra error kinds `no_workspaces`, `invalid_workspace_number`, `invalid_width`, `invalid_color`. | Builder inputs need their own codes; `ColumnWidth` construction is fallible. |
| `.all/any/not` combinators | `RuleBuilder::all/any(impl IntoIterator<Item = Matcher>)`, `not(Matcher)`, `when(Matcher)`; `locus-rules` gains `From<&str>/From<String> for Pattern` (exact) and `Matcher::app_id/title(impl Into<Pattern>)`. | Lets `Matcher::app_id("a")` be written without `Pattern::exact`; source-compatible for existing callers. |
| Template CI via `--config 'patch."…".locus.path=…'` | `xtask template` copies the template to a temp dir, rewrites the copy's `locus = { git = … }` line to a path dependency, copies the workspace `Cargo.lock`, then runs `cargo fmt --check` and `cargo test` (target dir `target/template`). | Cargo fetches a patched git source anyway, and fails on the missing `v0.1.0` tag. Verified with `CARGO_NET_OFFLINE=true`. |
| Risk: auto pad rule vs a later user rule setting `workspace` | No check added. | `wm` gives a free pad precedence over `workspace`/`output` in the merged effects (`place.rs`), so the window still lands in the pad; a full pad tiles it on that workspace. |
| Risk: shift normalisation "minus consumed modifiers" | Contract written as "every held modifier + the key's unshifted (level 1) keysym, lowercased" (§8, `Binding::chord` docs). | With consumed modifiers removed, `SUPER+SHIFT+1` would arrive as `SUPER+exclam` and never match. |
| `serde.rs`: unknown widget kind fails "with the field path" | Asserts serde_json's `unknown variant `weather`` message (line/column, no path). | A path needs `serde_path_to_error`; belongs to the runtime loader (§16). |
| `insta` snapshots in `validate.rs` / `serde.rs` | Rendered errors in `tests/render.rs`; default config JSON in `crates/locus/tests/default_config.rs`. | Snapshot contains test-file line numbers, so it lives in a small file; `locus-config` cannot see `default_config()`. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG unchanged with `xkeysym` 0.2.1 and `bitflags` 2.13.2 passing the
purity check, nextest 277/277 + doctests, deny, template). Natively: same
minus nextest/deny (not installed), `cargo doc -p locus-config -p locus`
with `-D warnings`, `cargo xtask template` offline. `locus-config`: 14 unit
tests (colour parse/format, modifier text, key folding, widget wire forms,
error codes exhaustive), `builder.rs` 6, `validate.rs` 19 (every error code,
locations, rule errors located per rule including duplicates, check order,
hand-edited configs), `render.rs` snapshot, `serde.rs` 4 incl. proptest
round trip. `locus`: default config validates, binds every `Action` kind,
JSON round trip + wire snapshot, the §8 sample through the prelude, `run`
failing on an invalid config. Template mutation check: changing its rule
to `.workspace(12)` fails `xtask template` with
`error[workspace_out_of_range] … --> src/main.rs:24:10`.
