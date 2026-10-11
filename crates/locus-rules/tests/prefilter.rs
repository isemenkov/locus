#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{naive_resolve, props_space, props_strategy, rules_strategy};
use locus_rules::RuleSet;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "proptest-regressions/prefilter.txt",
        ))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn indexed_resolve_equals_full_scan(rules in rules_strategy(), props in props_strategy()) {
        let set = RuleSet::compile(rules.clone()).unwrap();
        prop_assert_eq!(set.resolve(&props), naive_resolve(&rules, &props));
    }

    #[test]
    fn indexed_resolve_equals_full_scan_everywhere(rules in rules_strategy()) {
        let set = RuleSet::compile(rules.clone()).unwrap();
        for props in props_space() {
            prop_assert_eq!(set.resolve(&props), naive_resolve(&rules, &props), "{:?}", props);
        }
    }

    #[test]
    fn matched_follows_declaration_order(rules in rules_strategy(), props in props_strategy()) {
        let set = RuleSet::compile(rules.clone()).unwrap();
        let matched = set.resolve(&props).matched;
        let mut declared = rules.iter().map(|r| &r.name);
        for name in &matched {
            prop_assert!(declared.any(|d| d == name), "{:?} out of order in {:?}", name, matched);
        }
    }

    #[test]
    fn resolve_is_deterministic(rules in rules_strategy(), props in props_strategy()) {
        let set = RuleSet::compile(rules).unwrap();
        prop_assert_eq!(set.resolve(&props), set.resolve(&props));
    }
}
