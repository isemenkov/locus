use serde::{Deserialize, Serialize};

use crate::{
    ColumnWidth, CoreError, LayoutKind, OutputName, PresetName, ScratchpadName, WidthDelta,
    WindowId, WorkspaceNumber,
};

/// The command vocabulary. Keybindings, IPC, bar clicks and gestures all
/// resolve to an `Action`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "args", rename_all = "snake_case")]
pub enum Action {
    FocusNext,
    FocusPrev,
    FocusWindow(WindowId),
    MoveColumn(TrackDirection),
    ResizeColumn(WidthDelta),
    SetColumnWidth(ColumnWidth),
    SetLayout(LayoutKind),
    CycleLayout,
    FocusWorkspace(WorkspaceRef),
    SendToWorkspace {
        target: WorkspaceRef,
        follow: bool,
    },
    FocusOutput(OutputRef),
    SendToOutput {
        target: OutputRef,
        follow: bool,
    },
    ToggleScratchpad(ScratchpadName),
    /// Opens every app of the preset that has no window of its own yet,
    /// one at a time.
    RunPreset(PresetName),
    Close,
    Spawn(Command),
    /// Turns every output's display off (`false`) or back on; any input
    /// turns them on again.
    PowerOutputs(bool),
    /// The keyboard's next xkb layout, wrapping around.
    NextKeyboardLayout,
    PrevKeyboardLayout,
    /// Starts the lock screen; nothing while the session is locked.
    Lock,
    Quit,
}

/// Direction along the horizontal track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackDirection {
    Left,
    Right,
}

/// Spatial direction between outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Workspace target relative to the focused one, or absolute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceRef {
    Number(WorkspaceNumber),
    Next,
    Prev,
    /// The workspace active on the focused output before the current one.
    Last,
}

/// Output target relative to the focused one, or absolute.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputRef {
    Name(OutputName),
    Next,
    Prev,
    Dir(Direction),
}

/// Program plus arguments, executed directly without a shell.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct Command {
    argv: Vec<String>,
}

impl Command {
    /// # Errors
    ///
    /// [`CoreError::EmptyCommand`] if `argv` has no program.
    pub fn new<I, S>(argv: I) -> Result<Self, CoreError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let argv: Vec<String> = argv.into_iter().map(Into::into).collect();
        if argv.is_empty() {
            return Err(CoreError::EmptyCommand);
        }
        Ok(Self { argv })
    }

    #[must_use]
    pub fn program(&self) -> &str {
        &self.argv[0]
    }

    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.argv[1..]
    }
}

impl TryFrom<Vec<String>> for Command {
    type Error = CoreError;

    fn try_from(argv: Vec<String>) -> Result<Self, CoreError> {
        Self::new(argv)
    }
}

impl From<Command> for Vec<String> {
    fn from(command: Command) -> Self {
        command.argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_splits_program_and_args() {
        let cmd = Command::new(["foot", "-e", "htop"]).unwrap();
        assert_eq!(cmd.program(), "foot");
        assert_eq!(cmd.args(), ["-e", "htop"]);
        assert_eq!(Command::new(["foot"]).unwrap().args(), [] as [String; 0]);
    }

    #[test]
    fn empty_command_rejected() {
        assert_eq!(
            Command::new(Vec::<String>::new()),
            Err(CoreError::EmptyCommand)
        );
        assert!(serde_json::from_str::<Command>("[]").is_err());
        assert!(serde_json::from_str::<Action>(r#"{"type":"spawn","args":[]}"#).is_err());
    }
}
