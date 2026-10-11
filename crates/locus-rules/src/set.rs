use std::collections::{HashMap, HashSet};

use locus_core::WindowProps;
use serde::{Deserialize, Serialize};

use regex::RegexSet;

use crate::matcher::{CompiledMatcher, required_app_ids, required_title};
use crate::{Rule, RuleEffects, RuleError, RuleErrors, RuleName};

/// Validated, compiled rules ready for [`RuleSet::resolve`].
///
/// Built only by [`RuleSet::compile`], so every rule in a set has a unique
/// name, valid patterns, at least one effect and examples that agree with
/// its matcher.
#[derive(Debug)]
pub struct RuleSet {
    rules: Vec<Rule>,
    compiled: Vec<CompiledMatcher>,
    index: HashMap<Box<str>, Vec<u32>>,
    /// Rules without a required app id or title: evaluated for every
    /// window.
    unindexed: Vec<u32>,
    /// Rules without a required app id but with a required title regex,
    /// evaluated only when `title_set` matches; `title_rules[k]` is the rule of
    /// pattern `k`.
    title_rules: Vec<u32>,
    title_set: RegexSet,
}

/// The folded effects of every rule that matched a window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPlacement {
    pub effects: RuleEffects,
    /// Names of the matching rules, in declaration order.
    pub matched: Vec<RuleName>,
}

impl RuleSet {
    /// Validates and compiles `rules`.
    ///
    /// Each rule is checked for a unique name, valid regexes and globs,
    /// non-empty `all`/`any`, at least one effect, no `scratchpad` together
    /// with `workspace` or `output`, at least one positive example, and
    /// examples that agree with the rule's own matcher.
    ///
    /// # Errors
    ///
    /// [`RuleErrors`] with every problem found, in declaration order.
    pub fn compile(rules: Vec<Rule>) -> Result<Self, RuleErrors> {
        if u32::try_from(rules.len()).is_err() {
            return Err(RuleErrors(vec![RuleError::TooManyRules {
                count: rules.len(),
            }]));
        }

        let mut errors = Vec::new();
        let mut seen = HashSet::new();
        let mut compiled = Vec::with_capacity(rules.len());
        for rule in &rules {
            if !seen.insert(rule.name.as_str()) {
                errors.push(RuleError::DuplicateName(rule.name.clone()));
            }
            let matcher = CompiledMatcher::compile(&rule.when, &rule.name, &mut errors);
            check_effects(rule, &mut errors);
            check_examples(rule, matcher.as_ref(), &mut errors);
            compiled.extend(matcher);
        }
        if !errors.is_empty() {
            return Err(RuleErrors(errors));
        }

        let mut index: HashMap<Box<str>, Vec<u32>> = HashMap::new();
        let mut unindexed = Vec::new();
        let mut title_rules = Vec::new();
        let mut patterns = Vec::new();
        for (i, rule) in (0..).zip(&rules) {
            if let Some(ids) = required_app_ids(&rule.when) {
                for id in ids {
                    index.entry(id.into()).or_default().push(i);
                }
            } else if let Some(pattern) = required_title(&rule.when) {
                title_rules.push(i);
                patterns.push(pattern);
            } else {
                unindexed.push(i);
            }
        }
        // Each pattern compiled on its own above; together they can still
        // exceed the set's size limit, and then they are scanned one by one.
        let title_set = RegexSet::new(&patterns).unwrap_or_else(|_| {
            unindexed.append(&mut title_rules);
            unindexed.sort_unstable();
            RegexSet::empty()
        });

        Ok(Self {
            rules,
            compiled,
            index,
            unindexed,
            title_rules,
            title_set,
        })
    }

    #[must_use]
    pub fn empty() -> Self {
        Self {
            rules: Vec::new(),
            compiled: Vec::new(),
            index: HashMap::new(),
            unindexed: Vec::new(),
            title_rules: Vec::new(),
            title_set: RegexSet::empty(),
        }
    }

    /// Applies every rule matching `props` in declaration order; a later
    /// rule's `Some(_)` field overrides an earlier one.
    ///
    /// Only rules that can match the window's app id and title are
    /// evaluated, with a result identical to evaluating every rule.
    #[must_use]
    pub fn resolve(&self, props: &WindowProps) -> ResolvedPlacement {
        let bucket = props
            .app_id
            .as_deref()
            .and_then(|id| self.index.get(id))
            .map_or(&[][..], Vec::as_slice);
        let mut candidates: Vec<u32> = bucket.iter().chain(&self.unindexed).copied().collect();
        if let Some(title) = props.title.as_deref()
            && !self.title_rules.is_empty()
        {
            candidates.extend(
                self.title_set
                    .matches(title)
                    .iter()
                    .map(|k| self.title_rules[k]),
            );
        }
        candidates.sort_unstable();
        let mut placement = ResolvedPlacement::default();
        for i in candidates {
            let i = i as usize;
            if self.compiled[i].matches(props) {
                let rule = &self.rules[i];
                placement.effects.merge(&rule.then);
                placement.matched.push(rule.name.clone());
            }
        }
        placement
    }

    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

impl Default for RuleSet {
    fn default() -> Self {
        Self::empty()
    }
}

fn check_effects(rule: &Rule, errors: &mut Vec<RuleError>) {
    let then = &rule.then;
    if then.is_empty() {
        errors.push(RuleError::NoEffects {
            rule: rule.name.clone(),
        });
    } else if then.scratchpad.is_some() && (then.workspace.is_some() || then.output.is_some()) {
        errors.push(RuleError::ConflictingEffects {
            rule: rule.name.clone(),
        });
    }
}

fn check_examples(rule: &Rule, matcher: Option<&CompiledMatcher>, errors: &mut Vec<RuleError>) {
    if !rule.examples.iter().any(|e| e.should_match) {
        errors.push(RuleError::NoPositiveExample {
            rule: rule.name.clone(),
        });
    }
    let Some(matcher) = matcher else { return };
    for (index, example) in rule.examples.iter().enumerate() {
        if matcher.matches(&example.props) != example.should_match {
            errors.push(RuleError::ExampleMismatch {
                rule: rule.name.clone(),
                index,
                expected: example.should_match,
            });
        }
    }
}
