use crate::prelude::*;

const TERMINAL: &str = "ghostty";

/// Otherwise a Ghostty already running on the host may open the window
/// there instead of in this session.
const NO_SINGLE_INSTANCE: &str = "--gtk-single-instance=false";

/// The configuration the `locus` binary runs with: nine scrolling
/// workspaces with 8 px gaps, a `ghostty` terminal, a `term` scratchpad, a
/// key for every action and `SUPER+wheel` to move the focus.
#[must_use]
pub fn default_config() -> Config {
    let terminal = || cmd([TERMINAL, NO_SINGLE_INSTANCE]);
    let b = Config::builder()
        .workspaces(9)
        .layout(LayoutKind::Scroll)
        .gaps(8.0, 8.0)
        .bind(SUPER, Key::Return, Action::Spawn(terminal()))
        .bind(SUPER, Key::q, Action::Close)
        .bind(SUPER | SHIFT, Key::e, Action::Quit)
        .bind(SUPER, Key::h, Action::FocusPrev)
        .bind(SUPER, Key::l, Action::FocusNext)
        .bind_wheel(SUPER, Wheel::Up, Action::FocusPrev)
        .bind_wheel(SUPER, Wheel::Down, Action::FocusNext)
        .bind(
            SUPER | SHIFT,
            Key::h,
            Action::MoveColumn(TrackDirection::Left),
        )
        .bind(
            SUPER | SHIFT,
            Key::l,
            Action::MoveColumn(TrackDirection::Right),
        )
        .bind(
            SUPER,
            Key::minus,
            Action::ResizeColumn(WidthDelta::Proportion(-0.1)),
        )
        .bind(
            SUPER,
            Key::equal,
            Action::ResizeColumn(WidthDelta::Proportion(0.1)),
        )
        .bind(SUPER, Key::f, Action::SetColumnWidth(ColumnWidth::FULL))
        .bind(SUPER, Key::space, Action::CycleLayout)
        .bind(SUPER, Key::w, Action::SetLayout(LayoutKind::Scroll))
        .bind(SUPER, Key::s, Action::SetLayout(LayoutKind::Stack))
        .bind(SUPER, Key::g, Action::SetLayout(LayoutKind::Grid))
        .bind(SUPER, Key::j, Action::FocusWorkspace(WorkspaceRef::Next))
        .bind(SUPER, Key::k, Action::FocusWorkspace(WorkspaceRef::Prev))
        .bind(SUPER, Key::Tab, Action::FocusWorkspace(WorkspaceRef::Last))
        .bind(
            SUPER | SHIFT,
            Key::j,
            Action::SendToWorkspace {
                target: WorkspaceRef::Next,
                follow: true,
            },
        )
        .bind(
            SUPER | SHIFT,
            Key::k,
            Action::SendToWorkspace {
                target: WorkspaceRef::Prev,
                follow: true,
            },
        )
        .bind(SUPER, Key::period, Action::FocusOutput(OutputRef::Next))
        .bind(SUPER, Key::comma, Action::FocusOutput(OutputRef::Prev))
        .bind(
            SUPER | SHIFT,
            Key::period,
            Action::SendToOutput {
                target: OutputRef::Next,
                follow: true,
            },
        )
        .bind(
            SUPER | SHIFT,
            Key::comma,
            Action::SendToOutput {
                target: OutputRef::Prev,
                follow: true,
            },
        );
    number_keys(b)
        .scratchpad(
            Scratchpad::new(
                "term",
                cmd([TERMINAL, NO_SINGLE_INSTANCE, "--class=locus.scratch-term"]),
            )
            .app_id("locus.scratch-term")
            .key(SUPER, Key::grave),
        )
        .build()
}

fn number_keys(mut b: ConfigBuilder) -> ConfigBuilder {
    for n in 1..=9 {
        let Some(number) = WorkspaceNumber::new(n) else {
            continue;
        };
        let key = Key::from_char(char::from(b'0' + n));
        b = b
            .bind(
                SUPER,
                key,
                Action::FocusWorkspace(WorkspaceRef::Number(number)),
            )
            .bind(
                SUPER | SHIFT,
                key,
                Action::SendToWorkspace {
                    target: WorkspaceRef::Number(number),
                    follow: false,
                },
            );
    }
    b
}
