use locus_core::{
    Command, Logical, OutputId, PresetName, Rect, ScaleChange, Size, StateChange, WindowId,
};

/// What the compositor must do after an event.
///
/// Within one [`State::handle`](crate::State::handle) call effects come in
/// this order: `RequestClose`, `Spawn`, `OutputPower`, `ScaleOutput`,
/// `SwitchKeyboardLayout`, `Lock` and `Exit` in the order the action asked
/// for them, then `PresetGaveUp` and the `Spawn` of the next preset app;
/// `Configure` (outputs in connection order, each by
/// workspace then track order; then dialogs in map order; then scratchpads
/// in configuration order); `SetKeyboardFocus`; `StartAnimation` in the
/// same order as `Configure`; `Broadcast`s (outputs, workspace, layout,
/// track, focus, title, scratchpad, urgent); `Redraw` in output order.
/// Nothing else about the order is guaranteed.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Size only; positions come from [`State::scene`](crate::State::scene).
    /// The size is the content inside the border: tiles and scratchpads get
    /// their rect less the border. Windows that are not drawn are configured
    /// with `visible: false`: tiles at the size their tile has on their
    /// workspace, scratchpads at the size of the output they were last
    /// shown on. Dialogs get `0×0` ("client chooses") until they report a
    /// size, then that size shrunk to the output area less the border.
    /// A fullscreen window gets the whole output and `fullscreen: true`.
    /// A pending window is always configured `visible: true`, at the size
    /// it will map with; one that maps where it is not drawn then gets a
    /// `visible: false` configure.
    Configure {
        id: WindowId,
        size: Size<Logical>,
        visible: bool,
        fullscreen: bool,
    },
    SetKeyboardFocus(Option<WindowId>),
    /// Feed to `AnimationSet::animate` with
    /// [`State::animation_config`](crate::State::animation_config). Emitted
    /// even when animations are disabled (duration zero). A window with a
    /// live animation is drawn at its animated rect even after the scene
    /// stops listing it, so a hidden scratchpad slides out.
    StartAnimation(AnimationRequest),
    /// Asks the client to close; the window leaves the model when it unmaps.
    RequestClose(WindowId),
    Spawn(Command),
    /// A preset app launched with `command` showed no matching window
    /// within the preset timeout (twice that while a window that has not
    /// drawn would be its own); the next queued app is launched. For a
    /// minute more the app still claims the next matching window no
    /// waiting app takes.
    PresetGaveUp {
        preset: PresetName,
        command: Command,
    },
    /// Every output's display off or on; the model is unchanged.
    OutputPower {
        on: bool,
    },
    /// Changes the scale of a display. The model is unchanged until the
    /// [`Event::OutputChanged`](crate::Event::OutputChanged) this leads to.
    ScaleOutput {
        id: OutputId,
        change: ScaleChange,
    },
    /// The keyboard's next (`forward`) or previous xkb layout.
    SwitchKeyboardLayout {
        forward: bool,
    },
    /// Starts the lock screen; the model is unchanged.
    Lock,
    Broadcast(StateChange),
    Redraw(OutputId),
    Exit,
}

impl Effect {
    /// The variant name in snake case, for logs and replay statistics.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Configure { .. } => "configure",
            Self::SetKeyboardFocus(_) => "set_keyboard_focus",
            Self::StartAnimation(_) => "start_animation",
            Self::RequestClose(_) => "request_close",
            Self::Spawn(_) => "spawn",
            Self::PresetGaveUp { .. } => "preset_gave_up",
            Self::OutputPower { .. } => "output_power",
            Self::ScaleOutput { .. } => "scale_output",
            Self::SwitchKeyboardLayout { .. } => "switch_keyboard_layout",
            Self::Lock => "lock",
            Self::Broadcast(_) => "broadcast",
            Self::Redraw(_) => "redraw",
            Self::Exit => "exit",
        }
    }
}

/// A window whose frame moved on the output it stays on: a track pan,
/// resize or reorder, a neighbour closing, or a scratchpad sliding in or
/// out. Workspace switches, output moves, new windows and dialogs do not
/// animate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationRequest {
    pub window: WindowId,
    pub from: Rect<Logical>,
    pub to: Rect<Logical>,
}
