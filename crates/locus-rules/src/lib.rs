#![forbid(unsafe_code)]
//! Declarative window rules: data in, placement out.
//!
//! [`RuleSet::compile`] validates a list of [`Rule`]s once and fails loudly,
//! naming every bad rule. [`RuleSet::resolve`] is then a pure, total
//! function from [`WindowProps`](locus_core::WindowProps) to a
//! [`ResolvedPlacement`].

mod error;
mod matcher;
mod rule;
mod set;

pub use error::{RuleError, RuleErrors};
pub use matcher::{Matcher, Pattern};
pub use rule::{Rule, RuleEffects, RuleExample, RuleName};
pub use set::{ResolvedPlacement, RuleSet};
