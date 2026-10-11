# Step 3 Implementation Plan — Rules

Detailed plan for the `locus-rules` step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 3 (core data model), 5 (window
rules), 6 (dialog handling, scratchpad claim), 8 (config builder), 13
(errors) and 14 (testing).

## Scope recap

Step 3 = declarative window rules as data: `Rule`, `Matcher`, `Pattern`,
`RuleEffects`, `RuleExample`; `RuleSet::compile` turns a `Vec<Rule>` into
compiled matchers (`regex`, `globset`) with an app-id prefilter index, or
fails with every problem named by rule; `RuleSet::resolve` folds all
matching rules in declaration order into a `ResolvedPlacement`. Pure, no
state beyond the compiled set, no `Clock`, no I/O. Tested with unit tests,
example replay, `proptest` equivalence of the prefilter against a naive
scan, and `insta` snapshots of error messages.

Out of scope: acting on a placement (step 5: workspace/output/width/focus
on map; step 6: dialog overlay, scratchpad claim, output routing), dialog
*detection* heuristics (parent, fixed size; `wm` combines them with
`as_dialog`, step 6), checking that a named scratchpad or output exists
(step 7 `validate()`, and `wm` at runtime for outputs), re-resolving on
`WindowPropsChanged` (step 5 decides), the ergonomic config builder
(`Rule::app_id("firefox").workspace(1)` in §8 is step 7 sugar over this
crate's constructors), rule performance tuning beyond the prefilter (step
16).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Rule name | `RuleName(Arc<str>)`: non-empty, no control chars, `new() -> Result<_, RuleError>`, `serde(try_from = "String")`. Unique within a `RuleSet`. `Rule.name: RuleName` replaces `&'static str`. | §8: config derives `Deserialize` from day one, so a `'static` borrow cannot hold. Unique names are what every error and `matched` list points at; two rules both called `"firefox"` make an error ambiguous. ARCHITECTURE.md §5 updated. |
| Pattern semantics | `Exact`: whole string, case-sensitive. `Glob`: whole string via `globset`, `literal_separator(false)` (`*` crosses `/`, titles contain paths), case-sensitive. `Regex`: unanchored `is_match`, flags inline (`(?i)`, `^…$`). | Exact and glob are whole-string by nature; regex users expect search semantics (`regex` crate, niri, sway). Case-insensitivity is one `(?i)` away, so no `ExactNoCase` variant. |
| Missing props | A pattern never matches `None` (`app_id`/`title` absent). `Not(AppId(_))` therefore matches a window without app id. | No implicit `""` substitution: an empty-string glob `*` matching windows with no app id surprises. Stated in doc comments with an example. |
| Empty combinators | `All(vec![])` and `Any(vec![])` rejected at compile (`EmptyCombinator`). | Vacuous truth (`All[] = true`) silently turns a half-written rule into "match everything". Loud failure, §5. A catch-all rule is written `Not(Any[..])` or with an explicit pattern (`Glob("*")`). |
| Effects merge | `ResolvedPlacement { effects: RuleEffects, matched: Vec<RuleName> }`. Fold in declaration order; each `Some(_)` field of a later rule overwrites. `matched` lists every matching rule in order. | §5 determinism, no priority score. `matched` feeds `tracing` and `locusctl debug state` ("why did this window go to 3?"). |
| Rule validity | Compile rejects: empty or duplicate name; invalid regex/glob; empty combinator; a rule whose effects are all `None` (`NoEffects`); a single rule setting `scratchpad` together with `workspace` or `output` (`ConflictingEffects`); no example with `should_match: true` (`NoPositiveExample`); an example the rule's matcher disagrees with (`ExampleMismatch`). | Each is a rule that cannot do what its author meant. Requiring a positive example catches typos (`firefx`) that would otherwise never match and never fail. Cross-rule combinations (rule A sets workspace, rule B scratchpad) are legal; `wm` gives `scratchpad` precedence (step 6). |
| Error collection | `compile` returns `Result<RuleSet, RuleErrors>`; `RuleErrors(Vec<RuleError>)` holds every problem in declaration order, `Display` one per line. | A config with three bad rules should show three errors in one `cargo test`, like a compiler. Step 7's `ConfigError` wraps `RuleErrors`. |
| `verify_examples` | Folded into `compile`; no separate public method. Examples check the rule's own matcher, not the whole set's resolution. | §5 already says compile fails on a disagreeing example, so a compiled `RuleSet` has verified examples by construction; a second entry point would only re-run them. Template `config_is_valid` (§8) still exercises them through `validate()` → `compile`. ARCHITECTURE.md §5 and implementation-plan step 3 updated. |
| Example shape | `RuleExample { props: WindowProps, should_match: bool }` with `RuleExample::matches(props)` / `::rejects(props)`. | §5 shape; constructors read better in config than a bool literal. Asserting the resolved effects of an example is not needed: effects are plain data on the same rule. |
| Prefilter | Compute each rule's *required app-ids*: `AppId(Exact(s))` → `{s}`; `All(xs)` → the set of the first child that has one; `Any(xs)` → union if every child has one, else none; `Title`, `Role`, `Not`, non-exact patterns → none. Indexed rules go into `HashMap<Box<str>, Vec<u32>>` (one rule may sit in several buckets), the rest into `unindexed: Vec<u32>`. `resolve` merges the window's bucket with `unindexed` by rule index (both sorted). | §5's "matcher contains an Exact app-id" is unsound for `Any`/`Not`: `Not(AppId(Exact("x")))` must not be bucketed under `"x"`. Required-set analysis is exact for the cases that matter and falls back to "always evaluate" otherwise. Merging by index keeps declaration order. |
| Compiled form | Private `CompiledMatcher` tree mirroring `Matcher` with `regex::Regex` / `globset::GlobMatcher` / `Box<str>` leaves. Source `Rule`s are kept in the set for `Debug` and errors. | One compile per pattern, then matching is allocation-free. A combined `GlobSet`/`RegexSet` across rules is a step 16 optimisation if profiling asks for it. |
| `RuleEffects` construction | `RuleEffects::default()` plus `with_workspace`, `with_output`, `with_layout`, `with_width`, `with_scratchpad`, `as_dialog`, `focus` setters; `Rule::new(name, when, then)` + `example(RuleExample)`. | Plain data first; step 7's builder sugar calls these. Fields stay `pub` (§5), setters are for readability only. |
| serde | `Rule`, `RuleName`, `Matcher`, `Pattern`, `RuleEffects`, `RuleExample`, `ResolvedPlacement` derive `Serialize + Deserialize`; enums `rename_all = "snake_case"`, externally tagged. `RuleSet` does not derive (it is built by `compile`). | Config (step 7) deserializes rules; `ResolvedPlacement` appears in `StateSnapshot` (step 6) over IPC. |
| Errors | `RuleError` variants: `InvalidName(String)`, `DuplicateName(RuleName)`, `InvalidRegex { rule, pattern, source: regex::Error }`, `InvalidGlob { rule, pattern, source: globset::Error }`, `EmptyCombinator { rule }`, `NoEffects { rule }`, `ConflictingEffects { rule }`, `NoPositiveExample { rule }`, `ExampleMismatch { rule, index, expected: bool }`. Each with `code()`. `RuleErrors::codes()` for tests. | §13: one `thiserror` enum, stable codes. Every variant except `InvalidName` names the rule; `InvalidName` carries the offending string. |
| Regex engine limits | `regex::RegexBuilder` with the default size limit; no look-around (crate does not support it). | §5: linear time is the guarantee. Rule authors get the crate's own error text for unsupported syntax. |

## Files created / modified

```
crates/locus-rules/Cargo.toml        deps: locus-core, regex, globset, serde, thiserror;
                                     dev: proptest, insta, serde_json
crates/locus-rules/src/
  lib.rs          #![forbid(unsafe_code)], module decls, re-exports
  rule.rs         Rule, RuleName, RuleEffects, RuleExample
  matcher.rs      Matcher, Pattern, CompiledMatcher, CompiledPattern, required_app_ids
  set.rs          RuleSet::compile, RuleSet::resolve, ResolvedPlacement, prefilter index
  error.rs        RuleError, RuleErrors
crates/locus-rules/tests/
  common/mod.rs   proptest strategies (props, matchers, rule sets), naive resolver
  resolve.rs      resolution cases (declaration order, overrides, matched list)
  compile.rs      error cases + insta snapshots of RuleErrors Display
  prefilter.rs    proptest: indexed resolve == naive resolve
  snapshots/      insta snapshots
```

Modified: root `Cargo.toml` (`[workspace.dependencies]`: `regex`,
`globset`), `deny.toml` if `globset`'s tree needs it (see Phase A),
`docs/ARCHITECTURE.md` (§5 per decisions above), `docs/implementation-plan.md`
(step 3 text: no `verify_examples`, status).

---

## Phase A — Dependencies and types

Root `[workspace.dependencies]`, versions current at implementation time:

```toml
regex = { version = "<current>", default-features = false, features = ["std", "perf", "unicode"] }
globset = { version = "<current>", default-features = false }
```

- `globset` default features add `log`; not needed. It already depends on
  `regex-automata`/`aho-corasick`/`bstr`, so `regex` adds little.
- Licenses: `regex*`, `aho-corasick`, `memchr`, `bstr` are MIT/Apache or
  MIT/Unlicense. Check `Unlicense` is in `deny.toml`'s allowlist; add it
  with a comment if not.
- `regex-syntax` may already be in the graph via proptest (dev) at a
  different version; `cargo xtask deny` decides whether a `skip` is needed.
- `cargo xtask deps`: `locus-rules` stays `core`-only in the workspace DAG;
  `regex`/`globset` are not in the banned I/O list.

### `rule.rs`

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RuleName(Arc<str>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub name: RuleName,
    pub when: Matcher,
    pub then: RuleEffects,
    pub examples: Vec<RuleExample>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleEffects {
    pub workspace: Option<WorkspaceNumber>,
    pub output: Option<OutputName>,
    pub layout: Option<LayoutKind>,
    pub width: Option<ColumnWidth>,
    pub scratchpad: Option<ScratchpadName>,
    pub as_dialog: Option<bool>,
    pub focus: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleExample { pub props: WindowProps, pub should_match: bool }
```

`RuleEffects::is_empty()`, `RuleEffects::merge(&mut self, later: &Self)`
(per-field `if later.x.is_some() { self.x = later.x.clone() }`).

### `matcher.rs`

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matcher {
    AppId(Pattern),
    Title(Pattern),
    Role(WindowRole),
    All(Vec<Matcher>),
    Any(Vec<Matcher>),
    Not(Box<Matcher>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pattern { Exact(String), Glob(String), Regex(String) }
```

Convenience constructors: `Matcher::app_id(Pattern)`, `Matcher::title`,
`Matcher::all`, `Matcher::any`, `Matcher::not` (avoids `Box::new` in
config), `Pattern::exact`, `::glob`, `::regex`.

### `set.rs`

```rust
#[derive(Debug)]
pub struct RuleSet { /* rules, compiled, index, unindexed */ }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPlacement {
    pub effects: RuleEffects,
    pub matched: Vec<RuleName>,
}

impl RuleSet {
    pub fn compile(rules: Vec<Rule>) -> Result<Self, RuleErrors>;
    pub fn empty() -> Self;
    pub fn resolve(&self, props: &WindowProps) -> ResolvedPlacement;
    pub fn rules(&self) -> &[Rule];
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

`RuleSet::empty()` so `wm` scenario tests (step 5) need no dummy rule.

---

## Phase B — Compile

`RuleSet::compile(rules)`:

1. Names: collect into a `HashSet`; a repeat → `DuplicateName` (reported
   once per extra occurrence). `RuleName` validity is already guaranteed
   by its constructor/deserializer.
2. Per rule, compile the matcher tree recursively, collecting every
   `InvalidRegex`/`InvalidGlob`/`EmptyCombinator` in the tree (not just
   the first).
3. Effects: `is_empty()` → `NoEffects`; `scratchpad.is_some() &&
   (workspace.is_some() || output.is_some())` → `ConflictingEffects`.
4. Examples: none with `should_match` → `NoPositiveExample`. If the
   matcher compiled, evaluate each example; a disagreement →
   `ExampleMismatch { rule, index, expected }`. Skipped when the matcher
   failed to compile (its error is already reported).
5. Any error → `Err(RuleErrors(all))`, declaration order, then per-rule
   check order above.
6. Build the index from `required_app_ids` (decision table); rule
   indices are `u32` (`try_from` the length; > `u32::MAX` rules is not a
   real config, error code `too_many_rules` rather than a panic).

Glob compile: `GlobBuilder::new(p).literal_separator(false)
.case_insensitive(false).build()?.compile_matcher()`. Regex compile:
`RegexBuilder::new(p).build()`.

---

## Phase C — Resolve

`RuleSet::resolve(props)`:

1. Bucket = `index.get(app_id)` if `props.app_id` is `Some`, else empty.
2. Walk bucket and `unindexed` in merged ascending index order (two
   pointers, no allocation).
3. For each rule whose compiled matcher matches: `effects.merge(&rule.then)`,
   push `rule.name.clone()` onto `matched`.

Matching is total: no panics, no errors at resolve time. `Not`/`All`/`Any`
short-circuit; `All` evaluates children in declaration order.

---

## Tests

### Unit tests (in modules)

- `RuleName::new` rejects empty and control chars, also through
  `serde_json::from_str`.
- Pattern semantics: `Exact` is whole-string and case-sensitive; `Glob("fire*")`
  matches `firefox`, not `Firefox`; `Glob("*")` does not match `None`;
  glob `*` crosses `/`; `Regex("fox")` matches `firefox` (unanchored),
  `Regex("^fox$")` does not; `(?i)` works.
- `Not(AppId(..))` matches a window with `app_id: None`.
- `required_app_ids`: table of matcher → expected set, including
  `Not(Exact)` → none, `Any[Exact a, Glob b]` → none, `Any[Exact a, Exact b]`
  → `{a, b}`, `All[Title, Exact a]` → `{a}`.
- `RuleEffects::merge`: later `Some` wins, later `None` keeps earlier.
- `RuleError::code` distinct `snake_case` (same pattern as `CoreError`).

### `tests/compile.rs`

One case per `RuleError` variant, asserting `RuleErrors::codes()`; one
set with several bad rules asserting all are reported in order; an
`insta` snapshot of `RuleErrors` `Display` for that set (the
"reads like a compiler error" check from §13). Valid sets: empty,
one rule, 100 rules with mixed indexable/unindexable matchers.

### `tests/resolve.rs`

- No match → `ResolvedPlacement::default()`.
- Two matching rules, later overrides `workspace`, earlier `width` kept;
  `matched` in declaration order.
- Indexed rule declared after an unindexed one still applies after it.
- `Any[Exact a, Exact b]` rule fires for both `a` and `b`, once each.
- Title-only rule fires for any app id and for `None`.
- serde round-trip of a `Vec<Rule>` through `serde_json`, then compile
  succeeds and resolves identically.

### `tests/prefilter.rs` (proptest)

Strategies in `tests/common`: app ids and titles from a small alphabet
(`{"a","b","ab","A",""}` plus `None`) so matches are frequent; matchers
up to depth 3 mixing all variants with `Exact`/`Glob` (and a few fixed
valid regexes); 0..=20 rules, each given a generated positive example
by searching the props space for one that matches (rules with none are
dropped from the generated set).

- `resolve` equals a naive resolver in `tests/common` that evaluates
  every rule in order with an independent recursive evaluator.
- `matched` is a subsequence of declaration order.
- `resolve` is deterministic (same props → same result).

## Definition of done

- `cargo xtask ci` green natively and `make ci` green in the dev
  container (lint incl. `deps`, nextest + doctests, deny).
- Public API matches this plan or every difference is in the deviations
  table.
- Proptest suite passes at the default case count; regression file
  persisted to `proptest-regressions/` via `FileFailurePersistence::Direct`
  (step 2 lesson) and committed if one is written.
- Snapshots reviewed and committed.
- `cargo doc -p locus-rules` builds without warnings; doc comments state
  pattern semantics (anchoring, case, `None`), merge order, and the
  prefilter guarantee (result identical to a full scan).
- `docs/ARCHITECTURE.md` §5 updated: `RuleName`, `verify_examples`
  folded into `compile`, `RuleErrors`, `ResolvedPlacement` shape,
  required-app-id prefilter, pattern semantics.
- Step 3 marked done in `docs/implementation-plan.md`.

## Open risks to watch during implementation

- **Titles at map time:** many clients set the title after the first
  commit, so a title rule may see `None` on `WindowMapped`. Rules stay a
  pure function; step 5 decides whether `WindowPropsChanged` re-resolves
  (and which effects are safe to re-apply: `width` yes, moving a mapped
  window to another workspace probably not).
- **`globset` dependency weight:** if its tree triggers `deny` duplicates
  or license work out of proportion, translate globs to `regex` locally
  (`*`, `?`, `[...]`, `{a,b}`) instead; the public `Pattern::Glob`
  semantics stay the same.
- **`ResolvedPlacement` over IPC:** `matched: Vec<RuleName>` makes the
  snapshot grow with rule count per window. Fine at config scale; if
  step 10's `debug state` gets large, switch to indices + a rule table.
- **`as_dialog` vs. `scratchpad`:** a window resolved to both is
  contradictory across rules. Not rejected here (only a full resolve
  shows it); step 6 must define precedence (scratchpad wins) and test it.
- **Unicode case folding in `(?i)`** pulls `unicode-case` tables; it is in
  the `unicode` feature already enabled. If binary size matters later,
  revisit features, not semantics.
- **Example props verbosity:** `WindowProps` has six fields; examples in
  config are mostly app id (+ title). Step 7 sugar
  (`example_match("firefox")`) should build them via
  `WindowProps::toplevel`, not ask users for full structs.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `RuleError` variant list | Adds `TooManyRules { count }` (code `too_many_rules`), returned alone before any other check. | Phase B names the code but the decision table had no variant for it. |
| `RuleErrors(Vec<RuleError>)` | Field is crate-private; `errors()`, `codes()`, `into_vec()` accessors; implements `std::error::Error`. | A public field would let callers build an empty `RuleErrors`, which `compile` never returns. |
| `RuleErrors` `Display` one error per line | One error per entry, but `InvalidRegex` spans several lines: it embeds the `regex` crate's own message with the pattern and a caret. | The caret output is the most useful part of a regex error; flattening it would lose the position. Visible in the `compile` snapshot. |
| `RuleEffects` serde | `#[serde(default)]` on the struct. | Config writes only the effects a rule sets; requiring all seven keys as `null` is noise. |
| Constructors | Also `Matcher::role` and `impl Default for RuleSet` (= `empty()`). | Symmetry with the other `Matcher` constructors; `Default` for `wm` state structs that hold a set. |
| Prefilter proptest: resolve one generated props | Also `indexed_resolve_equals_full_scan_everywhere`: every generated set checked against all 72 values of the props space. | Cheap and exhaustive over the alphabet. Verified the suite fails when `Not(Exact)` is bucketed. |
| Naive evaluator independent of the crate | Still independent, but caches compiled globs/regexes in a `thread_local` map. | Recompiling per evaluation took the suite from ~1 s to ~27 s in debug builds. |
| — | Unit test building a real `regex::Error` carries `#[allow(clippy::invalid_regex)]`. | The invalid pattern is the point of the test. |
| `deny.toml`: maybe add `Unlicense` | No change. | `memchr`/`aho-corasick` are `Unlicense OR MIT`; `cargo deny` takes MIT. No duplicate-version findings. |

## Status

Done. `make ci` green in the dev container (fmt, clippy `-D warnings`,
deps DAG, nextest 98/98 + doctests, deny). Natively: `cargo clippy
--workspace --all-targets -D warnings`, `cargo test --workspace`,
`cargo doc -p locus-rules` with `-D warnings` green. One insta snapshot
(`compile__errors_read_like_compiler_output`) reviewed. No proptest
regression file written.
