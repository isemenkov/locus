#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{name, ws};
use std::collections::HashMap;

use locus_core::{LayoutKind, OutputName, ScratchpadName, WindowProps};
use locus_rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleSet};

fn app(s: &str) -> Matcher {
    Matcher::app_id(Pattern::exact(s))
}

fn ok_rule(n: &str, id: &str) -> Rule {
    Rule::new(
        name(n),
        app(id),
        RuleEffects::default().with_workspace(ws(1)),
    )
    .example(RuleExample::matches(WindowProps::toplevel(id)))
}

fn codes(rules: Vec<Rule>) -> Vec<&'static str> {
    RuleSet::compile(rules).unwrap_err().codes()
}

#[test]
fn duplicate_name() {
    assert_eq!(
        codes(vec![
            ok_rule("a", "a"),
            ok_rule("a", "b"),
            ok_rule("a", "c")
        ]),
        ["duplicate_name", "duplicate_name"]
    );
}

#[test]
fn invalid_regex() {
    let mut rule = ok_rule("r", "a");
    rule.when = Matcher::all(vec![app("a"), Matcher::title(Pattern::regex("(?<=x)y"))]);
    assert_eq!(codes(vec![rule]), ["invalid_regex"]);
}

#[test]
fn invalid_glob() {
    let mut rule = ok_rule("r", "a");
    rule.when = Matcher::app_id(Pattern::glob("[a"));
    assert_eq!(codes(vec![rule]), ["invalid_glob"]);
}

#[test]
fn empty_combinators() {
    for when in [Matcher::all(vec![]), Matcher::not(Matcher::any(vec![]))] {
        let mut rule = ok_rule("r", "a");
        rule.when = when;
        assert_eq!(codes(vec![rule]), ["empty_combinator"]);
    }
}

#[test]
fn no_effects() {
    let mut rule = ok_rule("r", "a");
    rule.then = RuleEffects::default();
    assert_eq!(codes(vec![rule]), ["no_effects"]);
}

#[test]
fn conflicting_effects() {
    let pad = || RuleEffects::default().with_scratchpad(ScratchpadName::new("term").unwrap());
    for then in [
        pad().with_workspace(ws(1)),
        pad().with_output(OutputName::new("DP-1").unwrap()),
    ] {
        let mut rule = ok_rule("r", "a");
        rule.then = then;
        assert_eq!(codes(vec![rule]), ["conflicting_effects"]);
    }
    let mut rule = ok_rule("r", "a");
    rule.then = pad().focus(true);
    assert!(RuleSet::compile(vec![rule]).is_ok());
}

#[test]
fn no_positive_example() {
    let mut rule = ok_rule("r", "a");
    rule.examples = vec![];
    assert_eq!(codes(vec![rule.clone()]), ["no_positive_example"]);
    rule.examples = vec![RuleExample::rejects(WindowProps::toplevel("b"))];
    assert_eq!(codes(vec![rule]), ["no_positive_example"]);
}

#[test]
fn example_mismatch() {
    let rule = ok_rule("r", "firefox")
        .example(RuleExample::matches(WindowProps::toplevel("firefx")))
        .example(RuleExample::rejects(WindowProps::toplevel("firefox")));
    let errors = RuleSet::compile(vec![rule]).unwrap_err();
    assert_eq!(errors.codes(), ["example_mismatch", "example_mismatch"]);
}

#[test]
fn examples_skipped_when_matcher_fails() {
    let mut rule = ok_rule("r", "a");
    rule.when = Matcher::app_id(Pattern::regex("("));
    assert_eq!(codes(vec![rule]), ["invalid_regex"]);
}

fn bad_set() -> Vec<Rule> {
    let mut bad_regex = ok_rule("editor", "code");
    bad_regex.when = Matcher::all(vec![
        app("code"),
        Matcher::title(Pattern::regex("(unclosed")),
    ]);
    let mut empty = ok_rule("nothing", "a");
    empty.then = RuleEffects::default();
    empty.examples.clear();
    let typo = ok_rule("browser", "firefox")
        .example(RuleExample::matches(WindowProps::toplevel("firefx")));
    let mut pad = ok_rule("term", "foot");
    pad.then = pad
        .then
        .with_scratchpad(ScratchpadName::new("term").unwrap());
    vec![
        ok_rule("fine", "mpv"),
        bad_regex,
        empty,
        typo,
        pad,
        ok_rule("fine", "imv"),
    ]
}

#[test]
fn every_error_reported_in_declaration_order() {
    assert_eq!(
        codes(bad_set()),
        [
            "invalid_regex",
            "no_effects",
            "no_positive_example",
            "example_mismatch",
            "conflicting_effects",
            "duplicate_name",
        ]
    );
}

#[test]
fn errors_hold_every_problem_and_join_with_one_newline() {
    let mut empty = ok_rule("nothing", "a");
    empty.then = RuleEffects::default();
    let mut regex = ok_rule("broken", "b");
    regex.when = Matcher::app_id(Pattern::regex("("));
    let errors = RuleSet::compile(vec![empty, regex]).unwrap_err();
    let codes = errors.codes();
    assert_eq!(codes, ["no_effects", "invalid_regex"]);
    let listed: Vec<_> = errors
        .errors()
        .iter()
        .map(locus_rules::RuleError::code)
        .collect();
    assert_eq!(listed, codes);
    let messages: Vec<String> = errors.errors().iter().map(ToString::to_string).collect();
    assert_eq!(errors.to_string(), messages.join("\n"));
    let owned: Vec<_> = errors
        .into_vec()
        .iter()
        .map(locus_rules::RuleError::code)
        .collect();
    assert_eq!(owned, codes);
}

#[test]
fn rule_names_are_found_by_str() {
    let map = HashMap::from([(name("browser"), 1)]);
    assert_eq!(map.get("browser"), Some(&1));
}

#[test]
fn layout_effect_resolves() {
    let rule = Rule::new(
        name("grid"),
        app("gimp"),
        RuleEffects::default().with_layout(LayoutKind::Grid),
    )
    .example(RuleExample::matches(WindowProps::toplevel("gimp")));
    let set = RuleSet::compile(vec![rule]).unwrap();
    let placement = set.resolve(&WindowProps::toplevel("gimp"));
    assert_eq!(placement.effects.layout, Some(LayoutKind::Grid));
}

#[test]
fn errors_read_like_compiler_output() {
    insta::assert_snapshot!(RuleSet::compile(bad_set()).unwrap_err().to_string());
}

#[test]
fn valid_sets_compile() {
    let set = RuleSet::compile(vec![]).unwrap();
    assert!(set.is_empty());

    let set = RuleSet::compile(vec![ok_rule("one", "a")]).unwrap();
    assert_eq!(set.len(), 1);
    assert!(!set.is_empty());

    let rules: Vec<Rule> = (0..100)
        .map(|i| {
            let id = format!("app{i}");
            let mut rule = ok_rule(&format!("r{i}"), &id);
            match i % 4 {
                0 => {}
                1 => rule.when = Matcher::app_id(Pattern::glob(format!("{id}*"))),
                2 => rule.when = Matcher::any(vec![app(&id), Matcher::title(Pattern::regex("x"))]),
                _ => rule.when = Matcher::all(vec![Matcher::not(app("other")), app(&id)]),
            }
            rule
        })
        .collect();
    let set = RuleSet::compile(rules).unwrap();
    assert_eq!(set.len(), 100);
    assert_eq!(set.rules()[42].name, name("r42"));
    assert_eq!(
        set.resolve(&WindowProps::toplevel("app7")).matched,
        [name("r7")]
    );
}
