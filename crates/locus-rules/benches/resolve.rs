#![allow(clippy::unwrap_used, missing_docs, reason = "benchmark fixtures")]

use locus_core::{WindowProps, WorkspaceNumber};
use locus_rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleName, RuleSet};

fn main() {
    divan::main();
}

/// `n` rules: half match an app id exactly (indexed), half a title regex
/// (scanned for every window).
fn rules(n: usize) -> RuleSet {
    let effects = RuleEffects::default().with_workspace(WorkspaceNumber::new(2).unwrap());
    let rules = (0..n)
        .map(|i| {
            let name = RuleName::new(format!("rule-{i}")).unwrap();
            if i % 2 == 0 {
                let app = format!("app-{i}");
                Rule::new(
                    name,
                    Matcher::AppId(Pattern::exact(app.clone())),
                    effects.clone(),
                )
                .example(RuleExample::matches(WindowProps::toplevel(app)))
            } else {
                let title = format!("project-{i}");
                Rule::new(
                    name,
                    Matcher::Title(Pattern::regex(format!("^{title} - "))),
                    effects.clone(),
                )
                .example(RuleExample::matches(
                    WindowProps::toplevel("editor").with_title(format!("{title} - main.rs")),
                ))
            }
        })
        .collect();
    RuleSet::compile(rules).unwrap()
}

/// A window no rule names: every title regex runs, no indexed rule does.
#[divan::bench(args = [10, 100, 1000])]
fn unmatched_app_id(bencher: divan::Bencher, n: usize) {
    let set = rules(n);
    let props = WindowProps::toplevel("firefox").with_title("Mozilla Firefox — a page title");
    bencher.bench_local(|| set.resolve(divan::black_box(&props)));
}

/// A window an indexed rule names.
#[divan::bench(args = [10, 100, 1000])]
fn indexed_app_id(bencher: divan::Bencher, n: usize) {
    let set = rules(n);
    let props = WindowProps::toplevel("app-4").with_title("project-x - main.rs");
    bencher.bench_local(|| set.resolve(divan::black_box(&props)));
}

/// App id rules only: the prefilter skips all but one bucket.
#[divan::bench(args = [10, 100, 1000])]
fn app_ids_only(bencher: divan::Bencher, n: usize) {
    let effects = RuleEffects::default().with_workspace(WorkspaceNumber::new(2).unwrap());
    let set = RuleSet::compile(
        (0..n)
            .map(|i| {
                let app = format!("app-{i}");
                Rule::new(
                    RuleName::new(format!("rule-{i}")).unwrap(),
                    Matcher::AppId(Pattern::exact(app.clone())),
                    effects.clone(),
                )
                .example(RuleExample::matches(WindowProps::toplevel(app)))
            })
            .collect(),
    )
    .unwrap();
    let props = WindowProps::toplevel("firefox").with_title("Mozilla Firefox");
    bencher.bench_local(|| set.resolve(divan::black_box(&props)));
}
