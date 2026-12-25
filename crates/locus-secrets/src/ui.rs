//! The service's side of the shared prompt overlay: cards from the D-Bus
//! thread go through the [`Prompts`] state machine, whose shown card is
//! drawn; passwords and dismissals go back as [`Answer`]s.

use calloop::LoopHandle;
use calloop::channel::{Channel, Event as ChannelEvent};
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Controller, Field, Key, Overlay, Role, Settings, Theme};
use tracing::debug;

use crate::prompts::{Effect, Event, Kind, Prompts, Verdict};
use crate::service::{Answer, UiEvent};
use crate::{SecretsError, SecretsHandoff};

/// The layer namespace the compositor recognises the prompt by.
pub const NAMESPACE: &str = "locus-secrets";

pub const UNLOCK_HINTS: &str = "Enter: unlock \u{b7} Esc: cancel";
pub const CREATE_HINTS: &str = "Tab: next field \u{b7} Enter: create \u{b7} Esc: cancel";

#[derive(Debug)]
pub struct App {
    pub prompts: Prompts,
    answers: async_channel::Sender<Answer>,
    lock_on_session_lock: bool,
}

impl App {
    #[must_use]
    pub fn new(answers: async_channel::Sender<Answer>, lock_on_session_lock: bool) -> Self {
        Self {
            prompts: Prompts::new(),
            answers,
            lock_on_session_lock,
        }
    }

    fn answer(&self, answer: Answer) {
        if self.answers.try_send(answer).is_err() {
            debug!("the D-Bus thread is gone; answer dropped");
        }
    }

    /// Runs `event` and its effects; `true` asks for a pulse, `false`
    /// for a shake.
    pub fn handle(&mut self, event: Event) -> Vec<bool> {
        if matches!(event, Event::Verdict(_, Verdict::Wrong)) {
            debug!("wrong password; asking again");
        }
        let mut feedback = Vec::new();
        for effect in self.prompts.handle(event) {
            match effect {
                Effect::Check(id, password) => self.answer(Answer::Password { id, password }),
                Effect::Finish(id, dismissed) => {
                    if dismissed {
                        self.answer(Answer::Dismissed { id });
                    }
                }
                Effect::Pulse => feedback.push(true),
                Effect::Shake => feedback.push(false),
            }
        }
        feedback
    }

    /// A session lock: cards end, and with `lock_on_session_lock` every
    /// keyring locks.
    pub fn session_locked(&mut self) -> Vec<bool> {
        if !self.lock_on_session_lock {
            return Vec::new();
        }
        let feedback = self.handle(Event::SessionLocked);
        self.answer(Answer::SessionLocked);
        feedback
    }
}

impl From<UiEvent> for Event {
    fn from(event: UiEvent) -> Self {
        match event {
            UiEvent::Begin { id, kind, caller } => Self::Begin(id, kind, caller),
            UiEvent::Verdict { id, verdict } => Self::Verdict(id, verdict),
            UiEvent::End { id } => Self::End(id),
        }
    }
}

/// The card for the shown prompt.
#[must_use]
pub fn card(prompts: &Prompts) -> Option<Card> {
    let shown = prompts.shown()?;
    let mut details: Vec<String> = Vec::new();
    match (&shown.caller.program, &shown.caller.command) {
        (Some(program), Some(command)) => {
            details.push(format!("Asked by {program}"));
            details.push(command.clone());
        }
        (Some(program), None) => details.push(format!("Asked by {program}")),
        (None, Some(command)) => details.push(command.clone()),
        (None, None) => {}
    }
    let (title, message, fields, hints) = match &shown.kind {
        Kind::Unlock { label } => (
            format!("Unlock the keyring \u{201c}{label}\u{201d}"),
            "An application wants a password stored in it.",
            vec![Field::new("Password:")],
            UNLOCK_HINTS,
        ),
        Kind::Create { label } => (
            format!("Create the keyring \u{201c}{label}\u{201d}"),
            "An application wants to store a password. Choose one for the new keyring; \
             it unlocks the keyring from now on.",
            vec![Field::new("New password:"), Field::new("Repeat it:")],
            CREATE_HINTS,
        ),
    };
    Some(Card {
        title,
        message: Some(message.to_owned()),
        details,
        fields,
        focus: shown.focus,
        busy: shown.checking,
        hints: hints.to_owned(),
        error: shown.error.clone(),
        ..Card::default()
    })
}

impl Controller for App {
    type Error = SecretsError;

    fn shown(&self) -> Option<u64> {
        self.prompts.shown().map(|s| s.id)
    }

    fn card(&self) -> Option<Card> {
        card(&self.prompts)
    }

    fn key(ui: &mut Overlay<Self>, key: Key) {
        let feedback = ui.controller.handle(Event::Key(key));
        apply(ui, &feedback);
    }

    fn locked(ui: &mut Overlay<Self>, locked: bool) {
        if locked {
            let feedback = ui.controller.session_locked();
            apply(ui, &feedback);
        }
    }
}

fn apply(ui: &mut Overlay<App>, feedback: &[bool]) {
    for &pulse in feedback {
        if pulse {
            ui.pulse();
        } else {
            ui.shake();
        }
    }
    ui.changed();
}

/// Runs the prompt until the compositor goes away.
///
/// # Errors
///
/// [`SecretsError::Wayland`] without a compositor, layer shell or shm.
pub fn run(
    handoff: &SecretsHandoff,
    events: Channel<UiEvent>,
    answers: async_channel::Sender<Answer>,
    text: Text,
) -> Result<(), SecretsError> {
    let settings = Settings {
        namespace: NAMESPACE,
        role: Role::Overlay,
        theme: Theme::new(&handoff.style),
        text,
        lock: handoff.lock_on_session_lock,
        backdrop: None,
    };
    let app = App::new(answers, handoff.lock_on_session_lock);
    locus_prompt::run(
        settings,
        app,
        |handle: &LoopHandle<'static, Overlay<App>>| {
            handle
                .insert_source(events, |event, (), ui: &mut Overlay<App>| {
                    if let ChannelEvent::Msg(event) = event {
                        let feedback = ui.controller.handle(event.into());
                        apply(ui, &feedback);
                    }
                })
                .map(drop)
                .map_err(|err| SecretsError::Wayland(err.error.to_string()))
        },
    )
}
