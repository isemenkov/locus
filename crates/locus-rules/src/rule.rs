use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use locus_core::{
    ColumnWidth, LayoutKind, OutputName, ScratchpadName, WindowProps, WorkspaceNumber,
};
use serde::{Deserialize, Serialize};

use crate::{Matcher, RuleError};

/// Non-empty, without control characters. Unique within a
/// [`RuleSet`](crate::RuleSet).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RuleName(Arc<str>);

impl RuleName {
    /// # Errors
    ///
    /// [`RuleError::InvalidName`] if `name` is empty or contains control
    /// characters.
    pub fn new(name: impl Into<Arc<str>>) -> Result<Self, RuleError> {
        let name = name.into();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(RuleError::InvalidName(name.to_string()));
        }
        Ok(Self(name))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Borrow<str> for RuleName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RuleName {
    type Error = RuleError;

    fn try_from(name: String) -> Result<Self, RuleError> {
        Self::new(name)
    }
}

impl From<RuleName> for String {
    fn from(name: RuleName) -> Self {
        name.0.to_string()
    }
}

/// A named matcher with the effects it applies and the examples that prove
/// it matches what its author meant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub name: RuleName,
    pub when: Matcher,
    pub then: RuleEffects,
    pub examples: Vec<RuleExample>,
}

impl Rule {
    #[must_use]
    pub fn new(name: RuleName, when: Matcher, then: RuleEffects) -> Self {
        Self {
            name,
            when,
            then,
            examples: Vec::new(),
        }
    }

    #[must_use]
    pub fn example(mut self, example: RuleExample) -> Self {
        self.examples.push(example);
        self
    }
}

/// What a rule does to a matching window. `None` leaves the field to
/// earlier rules or the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleEffects {
    pub workspace: Option<WorkspaceNumber>,
    pub output: Option<OutputName>,
    /// Layouts are per workspace: mapping a matching window switches its
    /// target workspace to this layout.
    pub layout: Option<LayoutKind>,
    pub width: Option<ColumnWidth>,
    pub scratchpad: Option<ScratchpadName>,
    pub as_dialog: Option<bool>,
    pub focus: Option<bool>,
    /// While the window is the focused tile of its workspace it is drawn
    /// above an open scratchpad and takes the keyboard from it.
    pub above_scratchpad: Option<bool>,
    /// A tile is inserted before the first column of its track whose
    /// window has a higher slot, so slotted windows keep this order
    /// whatever order they map in. Applies at map only.
    pub slot: Option<u8>,
}

impl RuleEffects {
    #[must_use]
    pub fn with_workspace(mut self, workspace: WorkspaceNumber) -> Self {
        self.workspace = Some(workspace);
        self
    }

    #[must_use]
    pub fn with_output(mut self, output: OutputName) -> Self {
        self.output = Some(output);
        self
    }

    #[must_use]
    pub fn with_layout(mut self, layout: LayoutKind) -> Self {
        self.layout = Some(layout);
        self
    }

    #[must_use]
    pub fn with_width(mut self, width: ColumnWidth) -> Self {
        self.width = Some(width);
        self
    }

    #[must_use]
    pub fn with_scratchpad(mut self, scratchpad: ScratchpadName) -> Self {
        self.scratchpad = Some(scratchpad);
        self
    }

    #[must_use]
    pub fn as_dialog(mut self, as_dialog: bool) -> Self {
        self.as_dialog = Some(as_dialog);
        self
    }

    #[must_use]
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = Some(focus);
        self
    }

    #[must_use]
    pub fn above_scratchpad(mut self, above: bool) -> Self {
        self.above_scratchpad = Some(above);
        self
    }

    #[must_use]
    pub fn with_slot(mut self, slot: u8) -> Self {
        self.slot = Some(slot);
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Overwrites every field that `later` sets; fields `later` leaves
    /// `None` keep their current value.
    pub fn merge(&mut self, later: &Self) {
        fn set<T: Clone>(field: &mut Option<T>, later: Option<&T>) {
            if let Some(v) = later {
                *field = Some(v.clone());
            }
        }
        set(&mut self.workspace, later.workspace.as_ref());
        set(&mut self.output, later.output.as_ref());
        set(&mut self.layout, later.layout.as_ref());
        set(&mut self.width, later.width.as_ref());
        set(&mut self.scratchpad, later.scratchpad.as_ref());
        set(&mut self.as_dialog, later.as_dialog.as_ref());
        set(&mut self.focus, later.focus.as_ref());
        set(&mut self.above_scratchpad, later.above_scratchpad.as_ref());
        set(&mut self.slot, later.slot.as_ref());
    }
}

/// Window properties a rule must match (`should_match`) or must not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleExample {
    pub props: WindowProps,
    pub should_match: bool,
}

impl RuleExample {
    #[must_use]
    pub fn matches(props: WindowProps) -> Self {
        Self {
            props,
            should_match: true,
        }
    }

    #[must_use]
    pub fn rejects(props: WindowProps) -> Self {
        Self {
            props,
            should_match: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_name_validation() {
        assert_eq!(
            RuleName::new("Firefox PiP").unwrap().as_str(),
            "Firefox PiP"
        );
        for bad in ["", "nl\n", "bell\u{7}"] {
            assert!(
                matches!(RuleName::new(bad), Err(RuleError::InvalidName(s)) if s == bad),
                "{bad:?}"
            );
            let json = serde_json::to_string(bad).unwrap();
            assert!(serde_json::from_str::<RuleName>(&json).is_err(), "{bad:?}");
        }
        assert_eq!(
            serde_json::from_str::<RuleName>(r#""term""#).unwrap(),
            RuleName::new("term").unwrap()
        );
    }

    #[test]
    fn merge_later_some_wins_later_none_keeps() {
        let ws = |n| WorkspaceNumber::new(n).unwrap();
        let mut acc = RuleEffects::default()
            .with_workspace(ws(1))
            .with_width(ColumnWidth::FULL);
        acc.merge(
            &RuleEffects::default()
                .with_workspace(ws(3))
                .focus(false)
                .above_scratchpad(true)
                .with_slot(2),
        );
        assert_eq!(
            acc,
            RuleEffects::default()
                .with_workspace(ws(3))
                .with_width(ColumnWidth::FULL)
                .focus(false)
                .above_scratchpad(true)
                .with_slot(2)
        );
        acc.merge(&RuleEffects::default().above_scratchpad(false));
        assert_eq!(acc.above_scratchpad, Some(false));
        assert_eq!(acc.slot, Some(2));
        acc.merge(&RuleEffects::default().with_slot(0));
        assert_eq!(acc.slot, Some(0));
    }

    #[test]
    fn empty_effects() {
        assert!(RuleEffects::default().is_empty());
        assert!(!RuleEffects::default().as_dialog(false).is_empty());
        assert!(!RuleEffects::default().above_scratchpad(true).is_empty());
        assert!(!RuleEffects::default().with_slot(0).is_empty());
    }

    #[test]
    fn effects_deserialize_with_missing_fields() {
        let effects: RuleEffects = serde_json::from_str(r#"{"workspace":2}"#).unwrap();
        assert_eq!(
            effects,
            RuleEffects::default().with_workspace(WorkspaceNumber::new(2).unwrap())
        );
    }
}
