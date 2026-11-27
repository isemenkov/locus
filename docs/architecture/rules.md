# Window rules (`locus-rules`)

The analogue of morphly's declarative rule engine: rules are data, compiled
and validated once, and every rule carries examples that run as tests.

```rust
pub struct RuleName(Arc<str>); // non-empty, no control chars, unique per set

pub struct Rule {
    pub name: RuleName,
    pub when: Matcher,
    pub then: RuleEffects,
    pub examples: Vec<RuleExample>,
}

pub enum Matcher {
    AppId(Pattern),
    Title(Pattern),
    Role(WindowRole),
    All(Vec<Matcher>),
    Any(Vec<Matcher>),
    Not(Box<Matcher>),
}

pub enum Pattern { Exact(String), Glob(String), Regex(String) }

pub struct RuleEffects {
    pub workspace: Option<WorkspaceNumber>,
    pub output: Option<OutputName>,
    pub layout: Option<LayoutKind>,
    pub width: Option<ColumnWidth>,
    pub scratchpad: Option<ScratchpadName>,
    pub as_dialog: Option<bool>,
    pub focus: Option<bool>,
    pub above_scratchpad: Option<bool>,
    pub slot: Option<u8>,
}

pub struct RuleExample { pub props: WindowProps, pub should_match: bool }

pub struct ResolvedPlacement {
    pub effects: RuleEffects,
    pub matched: Vec<RuleName>, // declaration order
}

pub struct RuleSet { /* compiled: regex::Regex, globset, prefilter index */ }

impl RuleSet {
    pub fn compile(rules: Vec<Rule>) -> Result<Self, RuleErrors>;
    pub fn empty() -> Self;
    pub fn resolve(&self, props: &WindowProps) -> ResolvedPlacement;
}
```

- **Fail loudly at compile time:** `compile` collects every problem, each
  naming its rule, into `RuleErrors` (one `RuleError` per problem, stable
  `code()`): empty or duplicate name, invalid regex/glob, empty `All`/`Any`,
  a rule with no effect, `scratchpad` together with `workspace`/`output` in
  one rule, no example with `should_match`, or an example its own matcher
  disagrees with. A compiled `RuleSet` therefore has verified examples by
  construction; the config template's test suite reaches them through
  `validate()` → `compile`, so `cargo test` in `~/.config/locus` catches a
  bad rule before the user rebuilds.
- **Pattern semantics:** all case-sensitive. `Exact` and `Glob` match the
  whole string (glob `*` also crosses `/`); `Regex` is unanchored, with
  `^…$` and `(?i)` inline. A pattern never matches an absent property, so
  `Not(AppId(_))` matches a window without an app id.
- **Deterministic resolution:** every matching rule applies in declaration
  order, and a later rule's `Some(_)` field overrides an earlier one. There
  is no hidden priority score.
- **Prefilter:** each rule's *required app ids* are computed (`Exact`
  app id → itself; `All` → the first child that has a set; `Any` → the
  union if every child has one; anything else → none). Rules with a set are
  indexed under each id. Of the rest, each rule's *required title regex*
  (`Title` `Regex` → itself; `Title` `Exact` → `^escaped$`; `All` → the
  first child that has one; `Any` → the alternation of its children's,
  each in a group so flags stay inside, if every child has one; anything
  else, globs included → none) goes into one `RegexSet`, and the rules
  without either are always evaluated. A window evaluates its app id's
  bucket, the always-evaluated rules and the rules whose title regex the
  set matched, by declaration index, so the result is identical to a full
  scan. The three lists are each ascending and disjoint and are merged
  as they are read, without allocating. A set over the size limit falls back to evaluating those rules
  always. Budget: under 5 µs at 1000 rules, half app ids and half title
  regexes (step 16: 0.4 µs).
- **`above_scratchpad`** is kept at map for tiles only (`WindowEntry`):
  while such a tile is its active workspace's track focus and a
  scratchpad is open on its output, it is drawn above the scratchpad and
  takes the keyboard (see [wm.md](wm.md)). Dialogs and scratchpad
  windows ignore it. Meant for Flameshot's capture overlay; fullscreen
  windows without it stay under the scratchpad.
- **`slot`** fixes a tile's position in its track at map: it is inserted
  before the first column whose window has a higher slot, so windows
  opened by autostart keep their order however fast each app starts.
  Kept on the `WindowEntry` for later inserts to compare; columns
  without a slot are skipped. Dialogs and scratchpad windows ignore it;
  moves after map do not re-sort (see [wm.md](wm.md)).
- **Preset matchers** (change 052) are rules too, `preset:<name>/<n>`,
  but each is compiled alone and kept by its preset, not in the global
  `RuleSet`: it only picks the window a launched preset app claims and
  never places other windows. Its effects override the global rules'
  for that window (see [wm.md](wm.md)).
- The `regex` crate (linear time, no backtracking) is the only regex
  engine. Look-around is intentionally unavailable.
