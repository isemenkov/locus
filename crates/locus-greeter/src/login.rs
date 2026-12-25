//! The login screen's state machine. Pure: greetd's replies and keys in,
//! requests and effects out; the caller talks to greetd and draws.
//!
//! An attempt first cancels whatever session greetd still holds (it
//! refuses a second one, and a failed login or a greeter that died leaves
//! one), then creates a session for the shown user, so PAM's prompt is
//! there before the password. A refused password shakes and clears the
//! field and starts over. An attempt that fails before anything was
//! answered stays on screen until Enter, so a broken PAM setup does not
//! loop. Replies of an older attempt are ignored.

use locus_prompt::Key;
use locus_prompt::secret::Secret;
use zeroize::Zeroizing;

use crate::greetd::{ErrorKind, FromGreetd, Kind, Message, MessageKind, Reply, Request};
use crate::users::User;

pub const FAILED: &str = "Authentication failed";

#[derive(Debug)]
pub enum Event {
    Greetd(FromGreetd),
    Key(Key),
}

#[derive(Debug)]
pub enum Effect {
    Send(Message),
    /// A key reached the field.
    Pulse,
    /// An attempt failed.
    Shake,
    /// greetd starts the session once the greeter is gone.
    Finished,
    /// greetd closed the connection.
    Lost,
}

/// What greetd runs for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub cmd: Vec<String>,
    pub env: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for PAM's prompt.
    Starting,
    Prompt(String),
    /// The answer was sent.
    Checking,
    /// The attempt failed before an answer; Enter starts again.
    Stopped,
    /// PAM let the user in without a word; Enter logs in.
    Ready,
    /// Accepted: greetd was asked to start the session.
    Launching,
    Finished,
}

#[derive(Debug)]
pub struct Login {
    users: Vec<User>,
    user: usize,
    session: Session,
    stage: Stage,
    secret: Secret,
    info: Option<String>,
    error: Option<String>,
    submit_on_prompt: bool,
    attempt: Attempt,
}

#[derive(Debug, Default)]
struct Attempt {
    id: u64,
    /// The user answered something.
    answered: bool,
    /// PAM said something.
    conversed: bool,
    /// PAM explained the failure.
    pam_error: bool,
}

impl Login {
    /// The first of `users` is shown; the effects start their attempt.
    ///
    /// # Panics
    ///
    /// Without users.
    #[must_use]
    pub fn new(users: Vec<User>, session: Session) -> (Self, Vec<Effect>) {
        assert!(!users.is_empty(), "a login screen needs a user");
        let mut login = Self {
            users,
            user: 0,
            session,
            stage: Stage::Starting,
            secret: Secret::new(),
            info: None,
            error: None,
            submit_on_prompt: false,
            attempt: Attempt::default(),
        };
        let mut effects = Vec::new();
        login.start_attempt(&mut effects);
        (login, effects)
    }

    #[must_use]
    pub fn user(&self) -> &User {
        &self.users[self.user]
    }

    #[must_use]
    pub fn users(&self) -> usize {
        self.users.len()
    }

    #[must_use]
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    #[must_use]
    pub fn info(&self) -> Option<&str> {
        self.info.as_deref()
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::Greetd(FromGreetd::Closed) => {
                if self.stage != Stage::Finished {
                    effects.push(Effect::Lost);
                }
            }
            Event::Greetd(FromGreetd::Reply { attempt, to, reply }) => {
                if attempt == self.attempt.id && to != Kind::Cancel {
                    self.reply(to, reply, &mut effects);
                }
            }
            Event::Key(key) => self.key(key, &mut effects),
        }
        effects
    }

    fn send(&self, request: Request, effects: &mut Vec<Effect>) {
        effects.push(Effect::Send(Message {
            attempt: self.attempt.id,
            request,
        }));
    }

    fn start_attempt(&mut self, effects: &mut Vec<Effect>) {
        self.attempt = Attempt {
            id: self.attempt.id + 1,
            ..Attempt::default()
        };
        self.stage = Stage::Starting;
        self.send(Request::CancelSession, effects);
        let username = self.user().name.clone();
        self.send(Request::CreateSession { username }, effects);
    }

    fn reply(&mut self, to: Kind, reply: Reply, effects: &mut Vec<Effect>) {
        match reply {
            Reply::Success if to == Kind::Start => {
                self.stage = Stage::Finished;
                effects.push(Effect::Finished);
            }
            Reply::Success => {
                if self.attempt.conversed || std::mem::take(&mut self.submit_on_prompt) {
                    self.launch(effects);
                } else {
                    self.stage = Stage::Ready;
                }
            }
            Reply::Error {
                error_type,
                description,
            } => {
                if !self.attempt.pam_error {
                    self.error = Some(match error_type {
                        ErrorKind::AuthError => FAILED.to_owned(),
                        ErrorKind::Error => description,
                    });
                }
                self.attempt_failed(effects);
            }
            Reply::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                self.attempt.conversed = true;
                match auth_message_type {
                    MessageKind::Secret | MessageKind::Visible => {
                        self.stage = Stage::Prompt(auth_message);
                        if std::mem::take(&mut self.submit_on_prompt) {
                            self.submit(effects);
                        }
                    }
                    MessageKind::Info => {
                        self.info = Some(auth_message);
                        self.send(Request::Respond(None), effects);
                    }
                    MessageKind::Error => {
                        self.error = Some(auth_message);
                        self.attempt.pam_error = true;
                        self.send(Request::Respond(None), effects);
                    }
                }
            }
        }
    }

    fn launch(&mut self, effects: &mut Vec<Effect>) {
        self.stage = Stage::Launching;
        self.secret.clear();
        let Session { cmd, env } = self.session.clone();
        self.send(Request::StartSession { cmd, env }, effects);
    }

    fn attempt_failed(&mut self, effects: &mut Vec<Effect>) {
        self.secret.clear();
        self.submit_on_prompt = false;
        effects.push(Effect::Shake);
        if self.attempt.answered {
            self.start_attempt(effects);
        } else {
            self.stage = Stage::Stopped;
        }
    }

    fn submit(&mut self, effects: &mut Vec<Effect>) {
        match self.stage {
            Stage::Prompt(_) => {
                let secret = std::mem::take(&mut self.secret);
                self.stage = Stage::Checking;
                self.attempt.answered = true;
                self.error = None;
                self.info = None;
                self.send(Request::Respond(Some(secret)), effects);
            }
            Stage::Starting => self.submit_on_prompt = true,
            Stage::Stopped => {
                self.error = None;
                self.info = None;
                self.submit_on_prompt = !self.secret.is_empty();
                self.start_attempt(effects);
            }
            Stage::Ready => {
                self.attempt.answered = true;
                self.launch(effects);
            }
            Stage::Checking | Stage::Launching | Stage::Finished => {}
        }
    }

    fn key(&mut self, key: Key, effects: &mut Vec<Effect>) {
        if matches!(self.stage, Stage::Launching | Stage::Finished) {
            return;
        }
        if let Key::Next | Key::Prev = key {
            self.switch_user(key == Key::Next, effects);
            return;
        }
        if self.stage == Stage::Checking {
            return;
        }
        match key {
            Key::Text(text) => {
                let text =
                    Zeroizing::new(text.chars().filter(|c| !c.is_control()).collect::<String>());
                if !text.is_empty() && self.secret.push_str(&text) {
                    effects.push(Effect::Pulse);
                }
            }
            Key::Backspace => {
                self.secret.pop();
                effects.push(Effect::Pulse);
            }
            Key::ClearLine | Key::Cancel => {
                self.secret.clear();
                self.submit_on_prompt = false;
                effects.push(Effect::Pulse);
            }
            Key::Submit => self.submit(effects),
            Key::Next | Key::Prev => {}
        }
    }

    fn switch_user(&mut self, forward: bool, effects: &mut Vec<Effect>) {
        let n = self.users.len();
        if n < 2 {
            return;
        }
        self.user = if forward {
            (self.user + 1) % n
        } else {
            (self.user + n - 1) % n
        };
        self.secret.clear();
        self.error = None;
        self.info = None;
        self.submit_on_prompt = false;
        self.start_attempt(effects);
    }
}
