use std::num::{NonZeroU32, NonZeroU64};

use clap::{Subcommand, ValueEnum};
use locus_core::{
    Action, ColumnWidth, Command, Direction, LayoutKind, OutputName, OutputRef, PresetName,
    Proportion, SCALE_RANGE, ScaleChange, ScratchpadName, TrackDirection, WidthDelta, WindowId,
    WorkspaceNumber, WorkspaceRef,
};

/// One subcommand per [`Action`], plus `json` for any action as JSON.
#[derive(Clone, Debug, PartialEq, Subcommand)]
pub(crate) enum ActionCmd {
    /// Focus the next column (or dialog)
    FocusNext,
    /// Focus the previous column
    FocusPrev,
    /// Focus a window by id (from `locusctl windows`), showing its workspace
    FocusWindow {
        #[arg(value_parser = parse_window)]
        id: WindowId,
    },
    /// Move the focused column along the track
    MoveColumn { direction: Side },
    /// Grow or shrink the focused column: `+10%`, `-5%`, `+50px`, `-50px`
    ResizeColumn {
        #[arg(value_parser = parse_delta, allow_hyphen_values = true)]
        delta: WidthDelta,
    },
    /// Set the focused column's width: `50%` of the output or `800px`
    SetColumnWidth {
        #[arg(value_parser = parse_width)]
        width: ColumnWidth,
    },
    /// Set the focused workspace's layout
    SetLayout { layout: Layout },
    /// Switch the focused workspace to the next layout
    CycleLayout,
    /// Show a workspace: its number, `next`, `prev` or `last`
    FocusWorkspace {
        #[arg(value_parser = parse_workspace)]
        target: WorkspaceRef,
    },
    /// Move the focused window to a workspace: its number, `next`, `prev` or `last`
    SendToWorkspace {
        #[arg(value_parser = parse_workspace)]
        target: WorkspaceRef,
        /// Show the workspace too
        #[arg(long)]
        follow: bool,
    },
    /// Focus an output: `next`, `prev`, `left`, `right`, `up`, `down` or its name
    FocusOutput {
        #[arg(value_parser = parse_output)]
        target: OutputRef,
    },
    /// Move the focused window to an output: `next`, `prev`, a direction or its name
    SendToOutput {
        #[arg(value_parser = parse_output)]
        target: OutputRef,
        /// Focus the output too
        #[arg(long)]
        follow: bool,
    },
    /// Show or hide a scratchpad, spawning it if needed
    ToggleScratchpad {
        #[arg(value_parser = parse_scratchpad)]
        name: ScratchpadName,
    },
    /// Open the apps of a preset that are not open yet, one at a time
    RunPreset {
        #[arg(value_parser = parse_preset)]
        name: PresetName,
    },
    /// Ask the focused window to close
    Close,
    /// Run a program without a shell: `spawn -- foot -e htop`
    Spawn {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        argv: Vec<String>,
    },
    /// Turn every output's display off or on (any input turns them on)
    PowerOutputs { state: Power },
    /// Scale a display until the session ends: `1.5`, `+0.25`, `-0.25` or `reset`
    ScaleOutput {
        #[arg(value_parser = parse_scale, allow_negative_numbers = true)]
        change: ScaleChange,
        /// The display's name; the focused one if left out
        #[arg(long, value_parser = parse_output_name)]
        output: Option<OutputName>,
    },
    /// Switch the keyboard to its next layout
    NextKeyboardLayout,
    /// Switch the keyboard to its previous layout
    PrevKeyboardLayout,
    /// Start the lock screen (`locusctl lock` also waits for it)
    Lock,
    /// End the session
    Quit,
    #[command(about = r#"Any action as JSON, e.g. '{"type":"focus_next"}'"#)]
    Json {
        #[arg(value_parser = parse_json)]
        action: Action,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Power {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Layout {
    Scroll,
    Stack,
    Grid,
}

impl From<ActionCmd> for Action {
    fn from(cmd: ActionCmd) -> Self {
        match cmd {
            ActionCmd::FocusNext => Self::FocusNext,
            ActionCmd::FocusPrev => Self::FocusPrev,
            ActionCmd::FocusWindow { id } => Self::FocusWindow(id),
            ActionCmd::MoveColumn { direction } => Self::MoveColumn(match direction {
                Side::Left => TrackDirection::Left,
                Side::Right => TrackDirection::Right,
            }),
            ActionCmd::ResizeColumn { delta } => Self::ResizeColumn(delta),
            ActionCmd::SetColumnWidth { width } => Self::SetColumnWidth(width),
            ActionCmd::SetLayout { layout } => Self::SetLayout(match layout {
                Layout::Scroll => LayoutKind::Scroll,
                Layout::Stack => LayoutKind::Stack,
                Layout::Grid => LayoutKind::Grid,
            }),
            ActionCmd::CycleLayout => Self::CycleLayout,
            ActionCmd::FocusWorkspace { target } => Self::FocusWorkspace(target),
            ActionCmd::SendToWorkspace { target, follow } => {
                Self::SendToWorkspace { target, follow }
            }
            ActionCmd::FocusOutput { target } => Self::FocusOutput(target),
            ActionCmd::SendToOutput { target, follow } => Self::SendToOutput { target, follow },
            ActionCmd::ToggleScratchpad { name } => Self::ToggleScratchpad(name),
            ActionCmd::RunPreset { name } => Self::RunPreset(name),
            ActionCmd::Close => Self::Close,
            ActionCmd::Spawn { argv } => match Command::new(argv) {
                Ok(command) => Self::Spawn(command),
                Err(_) => unreachable!("clap requires at least one argument"),
            },
            ActionCmd::PowerOutputs { state } => Self::PowerOutputs(state == Power::On),
            ActionCmd::ScaleOutput { change, output } => Self::ScaleOutput { output, change },
            ActionCmd::NextKeyboardLayout => Self::NextKeyboardLayout,
            ActionCmd::PrevKeyboardLayout => Self::PrevKeyboardLayout,
            ActionCmd::Lock => Self::Lock,
            ActionCmd::Quit => Self::Quit,
            ActionCmd::Json { action } => action,
        }
    }
}

/// `+10%` / `-10%` (fraction of the output) or `+50px` / `-50px`.
fn parse_delta(s: &str) -> Result<WidthDelta, String> {
    if let Some(percent) = s.strip_suffix('%') {
        let value: f32 = percent
            .parse()
            .map_err(|_| format!("{s:?} is not a percentage like +10% or -5%"))?;
        if !value.is_finite() {
            return Err(format!("{s:?} is not a finite percentage"));
        }
        return Ok(WidthDelta::Proportion(value / 100.0));
    }
    if let Some(px) = s.strip_suffix("px") {
        let value: i32 = px
            .parse()
            .map_err(|_| format!("{s:?} is not a pixel delta like +50px or -50px"))?;
        return Ok(WidthDelta::Pixels(value));
    }
    Err(format!("{s:?} needs a unit: +10% or +50px"))
}

/// `50%` of the output or `800px`.
fn parse_width(s: &str) -> Result<ColumnWidth, String> {
    if let Some(percent) = s.strip_suffix('%') {
        let value: f32 = percent
            .parse()
            .map_err(|_| format!("{s:?} is not a percentage like 50%"))?;
        return Proportion::new(value / 100.0)
            .map(ColumnWidth::Proportion)
            .map_err(|_| format!("{s:?} must be above 0% and at most 100%"));
    }
    if let Some(px) = s.strip_suffix("px") {
        return px
            .parse::<NonZeroU32>()
            .map(ColumnWidth::Fixed)
            .map_err(|_| format!("{s:?} is not a positive width like 800px"));
    }
    Err(format!("{s:?} needs a unit: 50% or 800px"))
}

fn parse_workspace(s: &str) -> Result<WorkspaceRef, String> {
    match s {
        "next" => Ok(WorkspaceRef::Next),
        "prev" => Ok(WorkspaceRef::Prev),
        "last" => Ok(WorkspaceRef::Last),
        _ => s
            .parse::<u8>()
            .ok()
            .and_then(WorkspaceNumber::new)
            .map(WorkspaceRef::Number)
            .ok_or_else(|| {
                format!("{s:?} is not next, prev, last or a workspace number from 1 to 255")
            }),
    }
}

/// Keywords first; an output literally named like one is reachable with
/// `action json`.
fn parse_output(s: &str) -> Result<OutputRef, String> {
    Ok(match s {
        "next" => OutputRef::Next,
        "prev" => OutputRef::Prev,
        "left" => OutputRef::Dir(Direction::Left),
        "right" => OutputRef::Dir(Direction::Right),
        "up" => OutputRef::Dir(Direction::Up),
        "down" => OutputRef::Dir(Direction::Down),
        _ => OutputRef::Name(OutputName::new(s).map_err(|err| err.to_string())?),
    })
}

fn parse_output_name(s: &str) -> Result<OutputName, String> {
    OutputName::new(s).map_err(|err| err.to_string())
}

/// `1.5` sets, `+0.25` and `-0.25` step.
fn parse_scale(s: &str) -> Result<ScaleChange, String> {
    if s == "reset" {
        return Ok(ScaleChange::Reset);
    }
    let value = s
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("{s:?} is not a scale like 1.5, a step like +0.25, or reset"))?;
    if s.starts_with(['+', '-']) {
        Ok(ScaleChange::By(value))
    } else if SCALE_RANGE.contains(&value) {
        Ok(ScaleChange::Set(value))
    } else {
        Err(format!(
            "{s:?} must be a number in {}..={}",
            SCALE_RANGE.start(),
            SCALE_RANGE.end()
        ))
    }
}

fn parse_window(s: &str) -> Result<WindowId, String> {
    s.parse::<NonZeroU64>()
        .map(WindowId::from_raw)
        .map_err(|_| format!("{s:?} is not a window id like 3"))
}

fn parse_scratchpad(s: &str) -> Result<ScratchpadName, String> {
    ScratchpadName::new(s).map_err(|err| err.to_string())
}

fn parse_preset(s: &str) -> Result<PresetName, String> {
    PresetName::new(s).map_err(|err| err.to_string())
}

fn parse_json(s: &str) -> Result<Action, String> {
    serde_json::from_str(s).map_err(|err| format!("not an action: {err}"))
}
