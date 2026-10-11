use std::collections::BTreeSet;

use globset::{GlobBuilder, GlobMatcher};
use locus_core::{WindowProps, WindowRole};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::{RuleError, RuleName};

/// A predicate over [`WindowProps`].
///
/// A pattern never matches an absent property: `AppId(Glob("*"))` does not
/// match a window without an app id, so `Not(AppId(..))` does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matcher {
    AppId(Pattern),
    Title(Pattern),
    Role(WindowRole),
    /// Every child matches. Must not be empty.
    All(Vec<Matcher>),
    /// At least one child matches. Must not be empty.
    Any(Vec<Matcher>),
    Not(Box<Matcher>),
}

impl Matcher {
    #[must_use]
    pub fn app_id(pattern: impl Into<Pattern>) -> Self {
        Self::AppId(pattern.into())
    }

    #[must_use]
    pub fn title(pattern: impl Into<Pattern>) -> Self {
        Self::Title(pattern.into())
    }

    #[must_use]
    pub fn role(role: WindowRole) -> Self {
        Self::Role(role)
    }

    #[must_use]
    pub fn all(matchers: Vec<Matcher>) -> Self {
        Self::All(matchers)
    }

    #[must_use]
    pub fn any(matchers: Vec<Matcher>) -> Self {
        Self::Any(matchers)
    }

    #[must_use]
    #[allow(
        clippy::should_implement_trait,
        reason = "constructor, not negation of a value"
    )]
    pub fn not(matcher: Matcher) -> Self {
        Self::Not(Box::new(matcher))
    }
}

/// How a string property is compared. All variants are case-sensitive.
///
/// - `Exact`: the whole string equals the pattern.
/// - `Glob`: the whole string matches; `*` also matches `/`.
/// - `Regex`: the pattern matches anywhere in the string (unanchored); use
///   `^…$` to anchor and `(?i)` for case-insensitivity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Exact(String),
    Glob(String),
    Regex(String),
}

impl Pattern {
    #[must_use]
    pub fn exact(s: impl Into<String>) -> Self {
        Self::Exact(s.into())
    }

    #[must_use]
    pub fn glob(s: impl Into<String>) -> Self {
        Self::Glob(s.into())
    }

    #[must_use]
    pub fn regex(s: impl Into<String>) -> Self {
        Self::Regex(s.into())
    }
}

/// A bare string is an exact pattern.
impl From<&str> for Pattern {
    fn from(s: &str) -> Self {
        Self::Exact(s.to_owned())
    }
}

impl From<String> for Pattern {
    fn from(s: String) -> Self {
        Self::Exact(s)
    }
}

#[derive(Debug)]
pub(crate) enum CompiledMatcher {
    AppId(CompiledPattern),
    Title(CompiledPattern),
    Role(WindowRole),
    All(Box<[CompiledMatcher]>),
    Any(Box<[CompiledMatcher]>),
    Not(Box<CompiledMatcher>),
}

#[derive(Debug)]
pub(crate) enum CompiledPattern {
    Exact(Box<str>),
    Glob(GlobMatcher),
    Regex(Regex),
}

impl CompiledMatcher {
    /// Compiles the whole tree, pushing every problem onto `errors`.
    pub(crate) fn compile(
        matcher: &Matcher,
        rule: &RuleName,
        errors: &mut Vec<RuleError>,
    ) -> Option<Self> {
        match matcher {
            Matcher::AppId(p) => CompiledPattern::compile(p, rule, errors).map(Self::AppId),
            Matcher::Title(p) => CompiledPattern::compile(p, rule, errors).map(Self::Title),
            Matcher::Role(r) => Some(Self::Role(*r)),
            Matcher::All(xs) => Self::compile_children(xs, rule, errors).map(Self::All),
            Matcher::Any(xs) => Self::compile_children(xs, rule, errors).map(Self::Any),
            Matcher::Not(x) => Self::compile(x, rule, errors).map(|m| Self::Not(Box::new(m))),
        }
    }

    fn compile_children(
        xs: &[Matcher],
        rule: &RuleName,
        errors: &mut Vec<RuleError>,
    ) -> Option<Box<[Self]>> {
        if xs.is_empty() {
            errors.push(RuleError::EmptyCombinator { rule: rule.clone() });
            return None;
        }
        let compiled: Vec<_> = xs.iter().map(|x| Self::compile(x, rule, errors)).collect();
        compiled.into_iter().collect()
    }

    pub(crate) fn matches(&self, props: &WindowProps) -> bool {
        match self {
            Self::AppId(p) => props.app_id.as_deref().is_some_and(|s| p.matches(s)),
            Self::Title(p) => props.title.as_deref().is_some_and(|s| p.matches(s)),
            Self::Role(r) => props.role == *r,
            Self::All(xs) => xs.iter().all(|x| x.matches(props)),
            Self::Any(xs) => xs.iter().any(|x| x.matches(props)),
            Self::Not(x) => !x.matches(props),
        }
    }
}

impl CompiledPattern {
    fn compile(pattern: &Pattern, rule: &RuleName, errors: &mut Vec<RuleError>) -> Option<Self> {
        match pattern {
            Pattern::Exact(s) => Some(Self::Exact(s.as_str().into())),
            Pattern::Glob(s) => match GlobBuilder::new(s)
                .literal_separator(false)
                .case_insensitive(false)
                .build()
            {
                Ok(glob) => Some(Self::Glob(glob.compile_matcher())),
                Err(source) => {
                    errors.push(RuleError::InvalidGlob {
                        rule: rule.clone(),
                        pattern: s.clone(),
                        source,
                    });
                    None
                }
            },
            Pattern::Regex(s) => match RegexBuilder::new(s).build() {
                Ok(re) => Some(Self::Regex(re)),
                Err(source) => {
                    errors.push(RuleError::InvalidRegex {
                        rule: rule.clone(),
                        pattern: s.clone(),
                        source,
                    });
                    None
                }
            },
        }
    }

    fn matches(&self, s: &str) -> bool {
        match self {
            Self::Exact(p) => **p == *s,
            Self::Glob(g) => g.is_match(s),
            Self::Regex(re) => re.is_match(s),
        }
    }
}

/// App ids a window must have for `matcher` to match it, or `None` if no
/// such finite set is known. Sound: a window whose app id is outside the
/// returned set never matches.
pub(crate) fn required_app_ids(matcher: &Matcher) -> Option<BTreeSet<&str>> {
    match matcher {
        Matcher::AppId(Pattern::Exact(s)) => Some(BTreeSet::from([s.as_str()])),
        Matcher::All(xs) => xs.iter().find_map(required_app_ids),
        Matcher::Any(xs) if !xs.is_empty() => xs.iter().try_fold(BTreeSet::new(), |mut acc, x| {
            acc.append(&mut required_app_ids(x)?);
            Some(acc)
        }),
        Matcher::AppId(_)
        | Matcher::Title(_)
        | Matcher::Role(_)
        | Matcher::Any(_)
        | Matcher::Not(_) => None,
    }
}

/// A regex a window's title must match for `matcher` to match it, or
/// `None` if none is known. Sound like [`required_app_ids`]: a window
/// without a title, or whose title the regex rejects, never matches.
pub(crate) fn required_title(matcher: &Matcher) -> Option<String> {
    match matcher {
        Matcher::Title(Pattern::Regex(s)) => Some(s.clone()),
        Matcher::Title(Pattern::Exact(s)) => Some(format!("^{}$", regex::escape(s))),
        Matcher::All(xs) => xs.iter().find_map(required_title),
        Matcher::Any(xs) if !xs.is_empty() => xs
            .iter()
            .map(|x| required_title(x).map(|re| format!("(?:{re})")))
            .collect::<Option<Vec<_>>>()
            .map(|alternatives| alternatives.join("|")),
        Matcher::Title(Pattern::Glob(_))
        | Matcher::AppId(_)
        | Matcher::Role(_)
        | Matcher::Any(_)
        | Matcher::Not(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(m: &Matcher) -> CompiledMatcher {
        let mut errors = Vec::new();
        let compiled = CompiledMatcher::compile(m, &RuleName::new("t").unwrap(), &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        compiled.unwrap()
    }

    fn app(app_id: Option<&str>) -> WindowProps {
        WindowProps {
            app_id: app_id.map(str::to_owned),
            ..WindowProps::toplevel("")
        }
    }

    fn title(t: &str) -> WindowProps {
        WindowProps::toplevel("x").with_title(t)
    }

    fn app_matches(pattern: Pattern, app_id: Option<&str>) -> bool {
        compile(&Matcher::app_id(pattern)).matches(&app(app_id))
    }

    #[test]
    fn exact_is_whole_string_and_case_sensitive() {
        assert!(app_matches(Pattern::exact("firefox"), Some("firefox")));
        assert!(!app_matches(Pattern::exact("firefox"), Some("Firefox")));
        assert!(!app_matches(Pattern::exact("fire"), Some("firefox")));
        assert!(!app_matches(Pattern::exact(""), None));
    }

    #[test]
    fn glob_is_whole_string_case_sensitive_and_crosses_slash() {
        assert!(app_matches(Pattern::glob("fire*"), Some("firefox")));
        assert!(!app_matches(Pattern::glob("fire*"), Some("Firefox")));
        assert!(!app_matches(Pattern::glob("fox"), Some("firefox")));
        assert!(!app_matches(Pattern::glob("*"), None));
        let m = compile(&Matcher::title(Pattern::glob("* - /home/*")));
        assert!(m.matches(&title("vim - /home/me/src/main.rs")));
    }

    #[test]
    fn regex_is_unanchored() {
        assert!(app_matches(Pattern::regex("fox"), Some("firefox")));
        assert!(!app_matches(Pattern::regex("^fox$"), Some("firefox")));
        assert!(!app_matches(Pattern::regex("Fox"), Some("firefox")));
        assert!(app_matches(Pattern::regex("(?i)FOX"), Some("firefox")));
        assert!(!app_matches(Pattern::regex(""), None));
    }

    #[test]
    fn not_matches_missing_app_id() {
        let m = compile(&Matcher::not(Matcher::app_id(Pattern::exact("a"))));
        assert!(m.matches(&app(None)));
        assert!(m.matches(&app(Some("b"))));
        assert!(!m.matches(&app(Some("a"))));
    }

    #[test]
    fn role_and_combinators() {
        let m = compile(&Matcher::all(vec![
            Matcher::role(WindowRole::Dialog),
            Matcher::any(vec![
                Matcher::app_id(Pattern::exact("a")),
                Matcher::title(Pattern::regex("save")),
            ]),
        ]));
        let dialog = |p: WindowProps| WindowProps {
            role: WindowRole::Dialog,
            ..p
        };
        assert!(m.matches(&dialog(app(Some("a")))));
        assert!(m.matches(&dialog(title("save as"))));
        assert!(!m.matches(&app(Some("a"))));
        assert!(!m.matches(&dialog(app(Some("b")))));
    }

    #[test]
    fn compile_reports_every_error_in_tree() {
        let mut errors = Vec::new();
        let m = Matcher::all(vec![
            Matcher::app_id(Pattern::regex("(")),
            Matcher::any(vec![]),
            Matcher::not(Matcher::title(Pattern::glob("[a"))),
        ]);
        let compiled = CompiledMatcher::compile(&m, &RuleName::new("t").unwrap(), &mut errors);
        assert!(compiled.is_none());
        let codes: Vec<_> = errors.iter().map(RuleError::code).collect();
        assert_eq!(codes, ["invalid_regex", "empty_combinator", "invalid_glob"]);
    }

    #[test]
    fn required_app_ids_table() {
        let exact = |s: &str| Matcher::app_id(Pattern::exact(s));
        let title = Matcher::title(Pattern::exact("t"));
        let cases: Vec<(Matcher, Option<Vec<&str>>)> = vec![
            (exact("a"), Some(vec!["a"])),
            (Matcher::app_id(Pattern::glob("a")), None),
            (Matcher::app_id(Pattern::regex("^a$")), None),
            (title.clone(), None),
            (Matcher::role(WindowRole::Dialog), None),
            (Matcher::not(exact("a")), None),
            (
                Matcher::any(vec![exact("a"), Matcher::app_id(Pattern::glob("b"))]),
                None,
            ),
            (
                Matcher::any(vec![exact("a"), exact("b"), exact("a")]),
                Some(vec!["a", "b"]),
            ),
            (
                Matcher::all(vec![title.clone(), exact("a")]),
                Some(vec!["a"]),
            ),
            (Matcher::all(vec![exact("a"), exact("b")]), Some(vec!["a"])),
            (Matcher::all(vec![title]), None),
            (Matcher::all(vec![]), None),
            (Matcher::any(vec![]), None),
            (
                Matcher::all(vec![Matcher::any(vec![exact("a"), exact("b")])]),
                Some(vec!["a", "b"]),
            ),
        ];
        for (m, want) in cases {
            let got = required_app_ids(&m).map(|s| s.into_iter().collect::<Vec<_>>());
            assert_eq!(got, want, "{m:?}");
        }
    }

    #[test]
    fn required_title_table() {
        let title = |p: Pattern| Matcher::title(p);
        let cases: Vec<(Matcher, Option<&str>)> = vec![
            (title(Pattern::regex("^vim")), Some("^vim")),
            (title(Pattern::exact("a.b")), Some(r"^a\.b$")),
            (title(Pattern::glob("a*")), None),
            (Matcher::app_id(Pattern::regex("a")), None),
            (Matcher::not(title(Pattern::regex("a"))), None),
            (
                Matcher::all(vec![
                    Matcher::role(WindowRole::Dialog),
                    title(Pattern::regex("a")),
                ]),
                Some("a"),
            ),
            (
                Matcher::any(vec![
                    title(Pattern::regex("(?i)a")),
                    title(Pattern::exact("b")),
                ]),
                Some("(?:(?i)a)|(?:^b$)"),
            ),
            (
                Matcher::any(vec![
                    title(Pattern::regex("a")),
                    Matcher::app_id(Pattern::exact("b")),
                ]),
                None,
            ),
            (Matcher::any(vec![]), None),
        ];
        for (m, want) in cases {
            assert_eq!(required_title(&m).as_deref(), want, "{m:?}");
        }
        let scoped = regex::Regex::new(&required_title(&cases_any_flags()).unwrap()).unwrap();
        assert!(scoped.is_match("A"));
        assert!(!scoped.is_match("B"), "(?i) stays inside its group");
    }

    fn cases_any_flags() -> Matcher {
        Matcher::any(vec![
            Matcher::title(Pattern::regex("(?i)a")),
            Matcher::title(Pattern::regex("^b")),
        ])
    }

    #[test]
    fn serde_shape() {
        let m = Matcher::all(vec![
            Matcher::app_id(Pattern::exact("a")),
            Matcher::not(Matcher::role(WindowRole::Dialog)),
        ]);
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(
            json,
            r#"{"all":[{"app_id":{"exact":"a"}},{"not":{"role":"dialog"}}]}"#
        );
        assert_eq!(serde_json::from_str::<Matcher>(&json).unwrap(), m);
    }
}
