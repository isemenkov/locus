//! The agent's state machine: queued requests, the shown one, its helper
//! attempts and the typed secret. Pure: events in, effects out; the
//! caller runs the helper, answers D-Bus and draws.
//!
//! A shown request runs one helper attempt at a time. Enter answers the
//! helper's prompt; pressed before the prompt arrives, the answer goes as
//! soon as it does. A wrong password ends the attempt with `FAILURE`: the
//! field shakes and clears, "Authentication failed" shows and a new
//! attempt starts. A helper that ends before anything was submitted
//! leaves the error shown until Enter starts again. Retries go on until
//! the user presses Esc or polkit cancels.

use std::collections::{BTreeMap, VecDeque};

use crate::helper::HelperLine;
use crate::identity::User;
use crate::secret::Secret;

pub type RequestId = u64;

pub const FAILED: &str = "Authentication failed";

/// One `BeginAuthentication`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub action_id: String,
    /// Localized by polkit.
    pub message: String,
    pub icon_name: String,
    pub details: BTreeMap<String, String>,
    pub cookie: String,
    /// The users who may authenticate, the preselected one first.
    pub users: Vec<User>,
}

/// How a request ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Authorized,
    Cancelled,
    /// Nobody can authenticate.
    Failed,
}

/// A key press the prompt understands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Text(String),
    Backspace,
    ClearLine,
    Submit,
    Cancel,
    NextUser,
    PrevUser,
}

#[derive(Debug)]
pub enum Event {
    Begin(RequestId, Request),
    /// `CancelAuthentication` with this cookie.
    Cancel(String),
    Helper(u64, HelperLine),
    /// The attempt's helper ended its output.
    HelperClosed(u64),
    /// The attempt's helper could not be started.
    HelperFailed(u64),
    Key(Key),
}

#[derive(Debug)]
pub enum Effect {
    /// Ends the running helper, if any, and starts attempt `attempt`.
    StartHelper {
        attempt: u64,
        user: String,
        cookie: String,
    },
    StopHelper,
    /// Writes the answer to the running helper.
    Respond(Secret),
    Finish(RequestId, Outcome),
    /// A key reached the field.
    Pulse,
    /// An attempt failed.
    Shake,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for the helper's prompt.
    Starting,
    Prompt {
        text: String,
        echo: bool,
    },
    /// The answer was sent.
    Checking,
    /// The helper ended without a result; Enter starts again.
    Stopped,
}

#[derive(Debug)]
pub struct Shown {
    pub id: RequestId,
    pub request: Request,
    /// Index into `request.users`.
    pub user: usize,
    pub stage: Stage,
    pub secret: Secret,
    pub info: Option<String>,
    pub error: Option<String>,
    attempt: u64,
    submit_on_prompt: bool,
    /// A `PAM_ERROR_MSG` arrived during this attempt.
    pam_error: bool,
}

impl Shown {
    #[must_use]
    pub fn user(&self) -> &User {
        &self.request.users[self.user]
    }
}

#[derive(Debug, Default)]
pub struct Agent {
    queue: VecDeque<(RequestId, Request)>,
    shown: Option<Shown>,
    attempt: u64,
}

impl Agent {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    #[must_use]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::Begin(id, request) => {
                if request.users.is_empty() {
                    effects.push(Effect::Finish(id, Outcome::Failed));
                } else {
                    self.queue.push_back((id, request));
                    if self.shown.is_none() {
                        self.show_next(&mut effects);
                    }
                }
            }
            Event::Cancel(cookie) => self.cancel(&cookie, &mut effects),
            Event::Helper(attempt, line) => {
                if self.current(attempt) {
                    self.helper_line(line, &mut effects);
                }
            }
            Event::HelperClosed(attempt) => {
                if self.current(attempt) {
                    self.attempt_failed(&mut effects);
                }
            }
            Event::HelperFailed(attempt) => {
                if self.current(attempt)
                    && let Some(shown) = &mut self.shown
                {
                    shown.stage = Stage::Stopped;
                    shown.submit_on_prompt = false;
                    shown.error = Some("The password check could not be started".to_owned());
                }
            }
            Event::Key(key) => self.key(key, &mut effects),
        }
        effects
    }

    fn current(&self, attempt: u64) -> bool {
        self.shown.as_ref().is_some_and(|s| s.attempt == attempt)
    }

    fn show_next(&mut self, effects: &mut Vec<Effect>) {
        let Some((id, request)) = self.queue.pop_front() else {
            return;
        };
        self.shown = Some(Shown {
            id,
            request,
            user: 0,
            stage: Stage::Starting,
            secret: Secret::new(),
            info: None,
            error: None,
            attempt: 0,
            submit_on_prompt: false,
            pam_error: false,
        });
        self.start_attempt(effects);
    }

    fn start_attempt(&mut self, effects: &mut Vec<Effect>) {
        self.attempt += 1;
        let Some(shown) = &mut self.shown else {
            return;
        };
        shown.attempt = self.attempt;
        shown.stage = Stage::Starting;
        shown.pam_error = false;
        effects.push(Effect::StartHelper {
            attempt: self.attempt,
            user: shown.user().name.clone(),
            cookie: shown.request.cookie.clone(),
        });
    }

    fn finish(&mut self, outcome: Outcome, effects: &mut Vec<Effect>) {
        if let Some(shown) = self.shown.take() {
            effects.push(Effect::StopHelper);
            effects.push(Effect::Finish(shown.id, outcome));
        }
        self.show_next(effects);
    }

    fn cancel(&mut self, cookie: &str, effects: &mut Vec<Effect>) {
        if self
            .shown
            .as_ref()
            .is_some_and(|s| s.request.cookie == cookie)
        {
            self.finish(Outcome::Cancelled, effects);
            return;
        }
        let (gone, kept): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(|(_, request)| request.cookie == cookie);
        self.queue = kept;

        for (id, _) in gone {
            effects.push(Effect::Finish(id, Outcome::Cancelled));
        }
    }

    fn helper_line(&mut self, line: HelperLine, effects: &mut Vec<Effect>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        match line {
            HelperLine::PromptEchoOff(text) => {
                shown.stage = Stage::Prompt { text, echo: false };
                if std::mem::take(&mut shown.submit_on_prompt) {
                    self.submit(effects);
                }
            }
            HelperLine::PromptEchoOn(text) => {
                shown.stage = Stage::Prompt { text, echo: true };
                if std::mem::take(&mut shown.submit_on_prompt) {
                    self.submit(effects);
                }
            }
            HelperLine::ErrorMsg(text) => {
                shown.error = Some(text);
                shown.pam_error = true;
            }
            HelperLine::TextInfo(text) => shown.info = Some(text),
            HelperLine::Success => self.finish(Outcome::Authorized, effects),
            HelperLine::Failure | HelperLine::Unknown(_) => self.attempt_failed(effects),
        }
    }

    /// The attempt ended without success.
    fn attempt_failed(&mut self, effects: &mut Vec<Effect>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        effects.push(Effect::StopHelper);
        if shown.stage == Stage::Checking {
            if !shown.pam_error {
                shown.error = Some(FAILED.to_owned());
            }
            shown.secret.clear();
            effects.push(Effect::Shake);
            self.start_attempt(effects);
        } else {
            if !shown.pam_error {
                shown.error = Some(FAILED.to_owned());
            }
            shown.stage = Stage::Stopped;
            shown.submit_on_prompt = false;
        }
    }

    fn submit(&mut self, effects: &mut Vec<Effect>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        match shown.stage {
            Stage::Prompt { .. } => {
                let secret = std::mem::take(&mut shown.secret);
                shown.stage = Stage::Checking;
                shown.error = None;
                shown.info = None;
                effects.push(Effect::Respond(secret));
            }
            Stage::Starting => shown.submit_on_prompt = true,
            Stage::Checking => {}
            Stage::Stopped => {
                shown.error = None;
                shown.submit_on_prompt = true;
                effects.push(Effect::StopHelper);
                self.start_attempt(effects);
            }
        }
    }

    fn key(&mut self, key: Key, effects: &mut Vec<Effect>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if key == Key::Cancel {
            self.finish(Outcome::Cancelled, effects);
            return;
        }
        if shown.stage == Stage::Checking {
            return;
        }
        match key {
            Key::Text(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                if !text.is_empty() && shown.secret.push_str(&text) {
                    effects.push(Effect::Pulse);
                }
            }
            Key::Backspace => {
                shown.secret.pop();
                effects.push(Effect::Pulse);
            }
            Key::ClearLine => {
                shown.secret.clear();
                effects.push(Effect::Pulse);
            }
            Key::Submit => self.submit(effects),
            Key::NextUser | Key::PrevUser => {
                let n = shown.request.users.len();
                if n < 2 {
                    return;
                }
                shown.user = if key == Key::NextUser {
                    (shown.user + 1) % n
                } else {
                    (shown.user + n - 1) % n
                };
                shown.secret.clear();
                shown.error = None;
                shown.info = None;
                shown.submit_on_prompt = false;
                effects.push(Effect::StopHelper);
                self.start_attempt(effects);
            }
            Key::Cancel => {}
        }
    }
}
