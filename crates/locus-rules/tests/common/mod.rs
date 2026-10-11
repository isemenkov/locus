#![allow(dead_code, reason = "each test binary uses a subset")]
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::cell::RefCell;
use std::collections::HashMap;

use globset::{GlobBuilder, GlobMatcher};
use locus_core::{LayoutKind, WindowProps, WindowRole, WorkspaceNumber};
use locus_rules::{Matcher, Pattern, ResolvedPlacement, Rule, RuleEffects, RuleExample, RuleName};
use proptest::prelude::*;
use regex::Regex;

pub(crate) const STRINGS: [&str; 5] = ["a", "b", "ab", "A", ""];
const GLOBS: [&str; 6] = ["a*", "*", "?", "[ab]", "A*", "*b"];
const REGEXES: [&str; 5] = ["a", "^a$", "(?i)a", "b$", ""];

pub(crate) fn name(s: &str) -> RuleName {
    RuleName::new(s).unwrap()
}

pub(crate) fn ws(n: u8) -> WorkspaceNumber {
    WorkspaceNumber::new(n).unwrap()
}

pub(crate) fn props(app_id: Option<&str>, title: Option<&str>, role: WindowRole) -> WindowProps {
    WindowProps {
        app_id: app_id.map(str::to_owned),
        title: title.map(str::to_owned),
        role,
        parent: None,
        min_size: None,
        max_size: None,
    }
}

pub(crate) fn no_app_id() -> WindowProps {
    props(None, None, WindowRole::Toplevel)
}

/// Every props value the strategies can produce.
pub(crate) fn props_space() -> Vec<WindowProps> {
    let values: Vec<Option<&str>> = std::iter::once(None)
        .chain(STRINGS.iter().copied().map(Some))
        .collect();
    let mut all = Vec::new();
    for &app_id in &values {
        for &title in &values {
            for role in [WindowRole::Toplevel, WindowRole::Dialog] {
                all.push(props(app_id, title, role));
            }
        }
    }
    all
}

fn opt_string() -> impl Strategy<Value = Option<&'static str>> {
    prop_oneof![1 => Just(None), 5 => proptest::sample::select(&STRINGS[..]).prop_map(Some)]
}

pub(crate) fn props_strategy() -> impl Strategy<Value = WindowProps> {
    (
        opt_string(),
        opt_string(),
        prop_oneof![Just(WindowRole::Toplevel), Just(WindowRole::Dialog)],
    )
        .prop_map(|(app_id, title, role)| props(app_id, title, role))
}

fn pattern_strategy() -> impl Strategy<Value = Pattern> {
    prop_oneof![
        3 => proptest::sample::select(&STRINGS[..]).prop_map(Pattern::exact),
        2 => proptest::sample::select(&GLOBS[..]).prop_map(Pattern::glob),
        1 => proptest::sample::select(&REGEXES[..]).prop_map(Pattern::regex),
    ]
}

pub(crate) fn matcher_strategy() -> impl Strategy<Value = Matcher> {
    let leaf = prop_oneof![
        4 => pattern_strategy().prop_map(Matcher::AppId),
        1 => pattern_strategy().prop_map(Matcher::Title),
        1 => prop_oneof![Just(WindowRole::Toplevel), Just(WindowRole::Dialog)].prop_map(Matcher::Role),
    ];
    leaf.prop_recursive(3, 16, 3, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 1..=3).prop_map(Matcher::All),
            proptest::collection::vec(inner.clone(), 1..=3).prop_map(Matcher::Any),
            inner.prop_map(|m| Matcher::Not(Box::new(m))),
        ]
    })
}

fn effects_strategy() -> impl Strategy<Value = RuleEffects> {
    (
        proptest::option::of(1..=3u8),
        proptest::option::of(proptest::sample::select(&LayoutKind::ALL[..])),
        any::<bool>(),
    )
        .prop_map(|(workspace, layout, focus)| RuleEffects {
            workspace: workspace.map(ws),
            layout,
            ..RuleEffects::default().focus(focus)
        })
}

/// 0..=20 valid rules; each gets the first matching props from
/// [`props_space`] as its example, rules nothing matches are dropped.
pub(crate) fn rules_strategy() -> impl Strategy<Value = Vec<Rule>> {
    proptest::collection::vec((matcher_strategy(), effects_strategy()), 0..=20).prop_map(|raw| {
        let space = props_space();
        raw.into_iter()
            .enumerate()
            .filter_map(|(i, (when, then))| {
                let example = space.iter().find(|p| naive_matches(&when, p))?.clone();
                Some(
                    Rule::new(name(&format!("r{i}")), when, then)
                        .example(RuleExample::matches(example)),
                )
            })
            .collect()
    })
}

thread_local! {
    static GLOBS_CACHE: RefCell<HashMap<String, GlobMatcher>> = RefCell::default();
    static REGEX_CACHE: RefCell<HashMap<String, Regex>> = RefCell::default();
}

fn naive_pattern(pattern: &Pattern, s: Option<&str>) -> bool {
    let Some(s) = s else { return false };
    match pattern {
        Pattern::Exact(p) => p == s,
        Pattern::Glob(p) => GLOBS_CACHE.with_borrow_mut(|cache| {
            cache
                .entry(p.clone())
                .or_insert_with(|| {
                    GlobBuilder::new(p)
                        .literal_separator(false)
                        .build()
                        .unwrap()
                        .compile_matcher()
                })
                .is_match(s)
        }),
        Pattern::Regex(p) => REGEX_CACHE.with_borrow_mut(|cache| {
            cache
                .entry(p.clone())
                .or_insert_with(|| Regex::new(p).unwrap())
                .is_match(s)
        }),
    }
}

pub(crate) fn naive_matches(matcher: &Matcher, props: &WindowProps) -> bool {
    match matcher {
        Matcher::AppId(p) => naive_pattern(p, props.app_id.as_deref()),
        Matcher::Title(p) => naive_pattern(p, props.title.as_deref()),
        Matcher::Role(r) => props.role == *r,
        Matcher::All(xs) => xs.iter().all(|x| naive_matches(x, props)),
        Matcher::Any(xs) => xs.iter().any(|x| naive_matches(x, props)),
        Matcher::Not(x) => !naive_matches(x, props),
    }
}

/// Full scan in declaration order, no prefilter.
pub(crate) fn naive_resolve(rules: &[Rule], props: &WindowProps) -> ResolvedPlacement {
    let mut placement = ResolvedPlacement::default();
    for rule in rules.iter().filter(|r| naive_matches(&r.when, props)) {
        placement.effects.merge(&rule.then);
        placement.matched.push(rule.name.clone());
    }
    placement
}
