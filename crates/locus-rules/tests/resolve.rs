#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{name, no_app_id, props_space, ws};
use locus_core::{ColumnWidth, WindowProps};
use locus_rules::{Matcher, Pattern, ResolvedPlacement, Rule, RuleEffects, RuleExample, RuleSet};

fn app(s: &str) -> Matcher {
    Matcher::app_id(Pattern::exact(s))
}

fn rule(n: &str, when: Matcher, then: RuleEffects, example: WindowProps) -> Rule {
    Rule::new(name(n), when, then).example(RuleExample::matches(example))
}

#[test]
fn no_match_is_default() {
    let set = RuleSet::compile(vec![rule(
        "a",
        app("a"),
        RuleEffects::default().focus(true),
        WindowProps::toplevel("a"),
    )])
    .unwrap();
    assert_eq!(
        set.resolve(&WindowProps::toplevel("b")),
        ResolvedPlacement::default()
    );
    assert_eq!(set.resolve(&no_app_id()), ResolvedPlacement::default());
    assert_eq!(
        RuleSet::empty().resolve(&WindowProps::toplevel("a")),
        ResolvedPlacement::default()
    );
}

#[test]
fn later_rule_overrides_earlier_keeps_unset_fields() {
    let set = RuleSet::compile(vec![
        rule(
            "browser",
            Matcher::app_id(Pattern::glob("fire*")),
            RuleEffects::default()
                .with_workspace(ws(1))
                .with_width(ColumnWidth::FULL),
            WindowProps::toplevel("firefox"),
        ),
        rule(
            "firefox",
            app("firefox"),
            RuleEffects::default().with_workspace(ws(2)),
            WindowProps::toplevel("firefox"),
        ),
    ])
    .unwrap();
    let placement = set.resolve(&WindowProps::toplevel("firefox"));
    assert_eq!(
        placement.effects,
        RuleEffects::default()
            .with_workspace(ws(2))
            .with_width(ColumnWidth::FULL)
    );
    assert_eq!(placement.matched, [name("browser"), name("firefox")]);
}

#[test]
fn indexed_rule_after_unindexed_applies_after_it() {
    let set = RuleSet::compile(vec![
        rule(
            "exact-first",
            app("a"),
            RuleEffects::default().with_workspace(ws(1)),
            WindowProps::toplevel("a"),
        ),
        rule(
            "glob",
            Matcher::app_id(Pattern::glob("*")),
            RuleEffects::default().with_workspace(ws(2)),
            WindowProps::toplevel("a"),
        ),
        rule(
            "exact-last",
            app("a"),
            RuleEffects::default().with_workspace(ws(3)),
            WindowProps::toplevel("a"),
        ),
    ])
    .unwrap();
    let placement = set.resolve(&WindowProps::toplevel("a"));
    assert_eq!(placement.effects.workspace, Some(ws(3)));
    assert_eq!(
        placement.matched,
        [name("exact-first"), name("glob"), name("exact-last")]
    );
}

#[test]
fn any_of_exacts_fires_once_for_each() {
    let set = RuleSet::compile(vec![rule(
        "ab",
        Matcher::any(vec![app("a"), app("b")]),
        RuleEffects::default().focus(false),
        WindowProps::toplevel("a"),
    )])
    .unwrap();
    for id in ["a", "b"] {
        assert_eq!(
            set.resolve(&WindowProps::toplevel(id)).matched,
            [name("ab")]
        );
    }
    assert_eq!(
        set.resolve(&WindowProps::toplevel("c")),
        ResolvedPlacement::default()
    );
}

#[test]
fn title_rule_fires_for_any_app_id() {
    let set = RuleSet::compile(vec![rule(
        "pip",
        Matcher::title(Pattern::exact("Picture-in-Picture")),
        RuleEffects::default().as_dialog(true),
        WindowProps::toplevel("firefox").with_title("Picture-in-Picture"),
    )])
    .unwrap();
    for app_id in [Some("firefox"), Some("mpv"), None] {
        let props = WindowProps {
            app_id: app_id.map(str::to_owned),
            ..WindowProps::toplevel("").with_title("Picture-in-Picture")
        };
        assert_eq!(set.resolve(&props).matched, [name("pip")], "{app_id:?}");
    }
}

#[test]
fn serde_round_trip_resolves_identically() {
    let rules = vec![
        rule(
            "term",
            Matcher::all(vec![
                app("foot"),
                Matcher::not(Matcher::title(Pattern::regex("(?i)scratch"))),
            ]),
            RuleEffects::default().with_workspace(ws(2)),
            WindowProps::toplevel("foot"),
        )
        .example(RuleExample::rejects(
            WindowProps::toplevel("foot").with_title("Scratch"),
        )),
        rule(
            "any-a",
            Matcher::app_id(Pattern::glob("a*")),
            RuleEffects::default().focus(false),
            WindowProps::toplevel("a"),
        ),
    ];
    let json = serde_json::to_string(&rules).unwrap();
    let back: Vec<Rule> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, rules);

    let original = RuleSet::compile(rules).unwrap();
    let decoded = RuleSet::compile(back).unwrap();
    let mut space = props_space();
    space.push(WindowProps::toplevel("foot"));
    space.push(WindowProps::toplevel("foot").with_title("my scratchpad"));
    for props in &space {
        assert_eq!(original.resolve(props), decoded.resolve(props), "{props:?}");
    }

    let placement = original.resolve(&WindowProps::toplevel("foot"));
    let json = serde_json::to_string(&placement).unwrap();
    assert_eq!(
        serde_json::from_str::<ResolvedPlacement>(&json).unwrap(),
        placement
    );
}
