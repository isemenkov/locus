use locus_core::Action;
use serde::{Deserialize, Serialize};

/// Client → server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Request {
    Version,
    State,
    Workspaces,
    Windows,
    /// Runs like a key binding; the reply comes after its effects.
    Action {
        action: Action,
    },
    /// Adds topics; already subscribed ones are kept.
    Subscribe {
        topics: Vec<Topic>,
    },
    /// Removes topics; `all` removes every topic.
    Unsubscribe {
        topics: Vec<Topic>,
    },
    /// Sets the text the bar's `ipc_text` widgets named `name` show;
    /// `None` clears it. Within [`check_bar_text`]'s limits.
    SetBarText {
        name: String,
        text: Option<String>,
    },
    /// Every bar text that is set.
    BarTexts,
    /// Frame timing and damage per output over the last frames; `reset`
    /// empties the record after answering.
    FrameStats {
        #[serde(default)]
        reset: bool,
    },
    /// Replaces the log filter (`RUST_LOG` syntax) until the compositor
    /// exits; `None` only reads it. Answered with the filter in effect.
    LogFilter {
        #[serde(default)]
        filter: Option<String>,
    },
}

/// Longest bar text name, in bytes.
pub const BAR_TEXT_NAME_MAX: usize = 64;
/// Longest bar text, in bytes.
pub const BAR_TEXT_MAX: usize = 1024;
/// Most bar texts set at once.
pub const BAR_TEXTS_MAX: usize = 64;

/// The rule `name` or `text` breaks, for an `invalid_request` reply.
///
/// # Errors
///
/// A name that is not `[a-z0-9_-]{1,64}` or a text over
/// [`BAR_TEXT_MAX`] bytes.
pub fn check_bar_text(name: &str, text: Option<&str>) -> Result<(), String> {
    let valid = (1..=BAR_TEXT_NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !valid {
        return Err(format!(
            "bar text name {name:?} must be 1 to {BAR_TEXT_NAME_MAX} of a-z, 0-9, `_` and `-`"
        ));
    }
    if let Some(text) = text
        && text.len() > BAR_TEXT_MAX
    {
        return Err(format!(
            "bar text for {name:?} is {} bytes; the limit is {BAR_TEXT_MAX}",
            text.len()
        ));
    }
    Ok(())
}

impl Request {
    /// Every request's `type`, in declaration order.
    pub const TYPES: [&'static str; 11] = [
        "version",
        "state",
        "workspaces",
        "windows",
        "action",
        "subscribe",
        "unsubscribe",
        "set_bar_text",
        "bar_texts",
        "frame_stats",
        "log_filter",
    ];

    /// Its `type` on the wire.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::State => "state",
            Self::Workspaces => "workspaces",
            Self::Windows => "windows",
            Self::Action { .. } => "action",
            Self::Subscribe { .. } => "subscribe",
            Self::Unsubscribe { .. } => "unsubscribe",
            Self::SetBarText { .. } => "set_bar_text",
            Self::BarTexts => "bar_texts",
            Self::FrameStats { .. } => "frame_stats",
            Self::LogFilter { .. } => "log_filter",
        }
    }
}

/// Event streams a connection can subscribe to: one per [`Event`] variant,
/// plus `all`.
///
/// [`Event`]: crate::Event
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Topic {
    Workspace,
    Layout,
    Focus,
    Title,
    Track,
    Scratchpad,
    Urgent,
    Outputs,
    BarText,
    Keyboard,
    Lock,
    All,
}

impl Topic {
    pub const ALL: [Self; 12] = [
        Self::Workspace,
        Self::Layout,
        Self::Focus,
        Self::Title,
        Self::Track,
        Self::Scratchpad,
        Self::Urgent,
        Self::Outputs,
        Self::BarText,
        Self::Keyboard,
        Self::Lock,
        Self::All,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Layout => "layout",
            Self::Focus => "focus",
            Self::Title => "title",
            Self::Track => "track",
            Self::Scratchpad => "scratchpad",
            Self::Urgent => "urgent",
            Self::Outputs => "outputs",
            Self::BarText => "bar_text",
            Self::Keyboard => "keyboard",
            Self::Lock => "lock",
            Self::All => "all",
        }
    }
}

impl std::fmt::Display for Topic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Topic {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|topic| topic.as_str() == s)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|t| t.as_str()).collect();
                format!("unknown topic {s:?}; expected one of {}", names.join(", "))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_types_follow_declaration() {
        let all = [
            Request::Version,
            Request::State,
            Request::Workspaces,
            Request::Windows,
            Request::Action {
                action: Action::Quit,
            },
            Request::Subscribe { topics: Vec::new() },
            Request::Unsubscribe { topics: Vec::new() },
            Request::SetBarText {
                name: String::new(),
                text: None,
            },
            Request::BarTexts,
            Request::FrameStats { reset: false },
            Request::LogFilter { filter: None },
        ];
        for request in &all {
            match request {
                Request::Version
                | Request::State
                | Request::Workspaces
                | Request::Windows
                | Request::Action { .. }
                | Request::Subscribe { .. }
                | Request::Unsubscribe { .. }
                | Request::SetBarText { .. }
                | Request::BarTexts
                | Request::FrameStats { .. }
                | Request::LogFilter { .. } => {}
            }
            let json = serde_json::to_value(request).unwrap();
            assert_eq!(json["type"], request.type_name());
        }
        let names: Vec<&str> = all.iter().map(Request::type_name).collect();
        assert_eq!(names, Request::TYPES);
    }

    #[test]
    fn topics_round_trip_through_names() {
        for topic in Topic::ALL {
            match topic {
                Topic::Workspace
                | Topic::Layout
                | Topic::Focus
                | Topic::Title
                | Topic::Track
                | Topic::Scratchpad
                | Topic::Urgent
                | Topic::Outputs
                | Topic::BarText
                | Topic::Keyboard
                | Topic::Lock
                | Topic::All => {}
            }
            assert_eq!(topic.as_str().parse::<Topic>(), Ok(topic));
            assert_eq!(
                serde_json::to_string(&topic).unwrap(),
                format!("\"{topic}\"")
            );
        }
        assert!("workspaces".parse::<Topic>().is_err());
    }

    #[test]
    fn bar_text_limits() {
        assert!(check_bar_text("mode", Some("resize")).is_ok());
        assert!(check_bar_text(&"a".repeat(64), None).is_ok());
        assert!(check_bar_text("a-b_9", Some(&"x".repeat(BAR_TEXT_MAX))).is_ok());
        for bad in ["", "Mode", "a b", "é", &"a".repeat(65)] {
            let err = check_bar_text(bad, None).unwrap_err();
            assert!(err.contains("a-z, 0-9"), "{err}");
        }
        let err = check_bar_text("mode", Some(&"x".repeat(BAR_TEXT_MAX + 1))).unwrap_err();
        assert!(err.contains("limit is 1024"), "{err}");
    }
}
