//! The lock screen's state machine. Pure: the check's replies, keys and
//! the compositor's answer in, requests and effects out; the caller runs
//! the check process and draws.
//!
//! An attempt starts as soon as the check is ready, so PAM's question is
//! there before the password. A refused password shakes and clears the
//! field and starts the next attempt. An attempt that fails before
//! anything was answered waits for Enter, so broken rules do not loop.
//! Enter on an empty field does nothing: `pam_faillock` would count it.
//!
//! A check process that ends is started again a second later. Replies of
//! an older process are ignored.

use std::time::Duration;

use locus_prompt::Key;
use locus_prompt::secret::Secret;
use zeroize::Zeroizing;

use crate::check::{FromCheck, Reply, Request};

pub const FAILED: &str = "Authentication failed";
pub const STOPPED: &str = "The password check stopped; try again";
pub const SLOW: &str = "Still checking \u{b7} Esc: start over";

/// The wait before an ended check process is started again.
pub const RESPAWN: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum Event {
    /// From check process number [`Unlock::process`] of its start.
    Check(u64, FromCheck),
    Key(Key),
    /// The compositor shows only the lock screen now.
    Locked,
    /// Answer number [`Unlock::answers`] of its sending was sent long ago.
    Slow(u64),
}

#[derive(Debug)]
pub enum Effect {
    Send(Request),
    /// End the check process and start another after this long.
    Respawn(Duration),
    /// A key reached the field.
    Pulse,
    /// An attempt failed.
    Shake,
    /// Unlock the session.
    Unlock,
    /// The first check process ended before it was ready.
    NoCheck,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for the check process.
    Booting,
    /// Waiting for PAM's question.
    Starting,
    Prompt(String),
    /// The answer was sent.
    Checking,
    /// The attempt failed before an answer; Enter starts again.
    Stopped,
    /// PAM accepted the user without a question; Enter unlocks.
    Confirm,
    /// Accepted; waiting for the compositor to have locked the session.
    Accepted,
    Unlocked,
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts")]
pub struct Unlock {
    stage: Stage,
    secret: Secret,
    info: Option<String>,
    error: Option<String>,
    submit_on_prompt: bool,
    /// The user answered something in this attempt.
    answered: bool,
    /// PAM explained the failure of this attempt.
    explained: bool,
    ready: bool,
    locked: bool,
    slow: bool,
    process: u64,
    answers: u64,
}

impl Default for Unlock {
    fn default() -> Self {
        Self::new()
    }
}

impl Unlock {
    /// Waits for check process 0, which the caller starts.
    #[must_use]
    pub fn new() -> Self {
        Self {
            stage: Stage::Booting,
            secret: Secret::new(),
            info: None,
            error: None,
            submit_on_prompt: false,
            answered: false,
            explained: false,
            ready: false,
            locked: false,
            slow: false,
            process: 0,
            answers: 0,
        }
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

    /// A check was ready once: whoever locks the session now can unlock
    /// it.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// The number of the check process that is running or due.
    #[must_use]
    pub fn process(&self) -> u64 {
        self.process
    }

    /// Answers sent so far.
    #[must_use]
    pub fn answers(&self) -> u64 {
        self.answers
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::Check(process, event) => {
                let done = matches!(self.stage, Stage::Accepted | Stage::Unlocked);
                if process == self.process && !done {
                    match event {
                        FromCheck::Reply(reply) => self.reply(reply, &mut effects),
                        FromCheck::Closed => self.closed(&mut effects),
                    }
                }
            }
            Event::Key(key) => self.key(key, &mut effects),
            Event::Locked => {
                self.locked = true;
                if self.stage == Stage::Accepted {
                    self.accept(&mut effects);
                }
            }
            Event::Slow(answer) => {
                if self.stage == Stage::Checking && answer == self.answers {
                    self.slow = true;
                    self.info = Some(SLOW.to_owned());
                }
            }
        }
        effects
    }

    fn start_attempt(&mut self, effects: &mut Vec<Effect>) {
        self.stage = Stage::Starting;
        self.answered = false;
        self.explained = false;
        effects.push(Effect::Send(Request::Start));
    }

    fn reply(&mut self, reply: Reply, effects: &mut Vec<Effect>) {
        match reply {
            Reply::Ready => {
                self.ready = true;
                if self.stage == Stage::Booting {
                    self.start_attempt(effects);
                }
            }
            Reply::Prompt(prompt) => {
                self.not_slow();
                self.stage = Stage::Prompt(prompt);
                if std::mem::take(&mut self.submit_on_prompt) {
                    self.submit(effects);
                }
            }
            Reply::Info(text) => self.info = Some(text),
            Reply::Error(text) => {
                self.error = Some(text);
                self.explained = true;
            }
            Reply::Accepted => {
                if self.answered || std::mem::take(&mut self.submit_on_prompt) {
                    self.accept(effects);
                } else {
                    self.stage = Stage::Confirm;
                }
            }
            Reply::Denied => self.failed(FAILED.to_owned(), effects),
            Reply::Failed(reason) => self.failed(reason, effects),
        }
    }

    fn not_slow(&mut self) {
        self.slow = false;
        if self.info.as_deref() == Some(SLOW) {
            self.info = None;
        }
    }

    fn accept(&mut self, effects: &mut Vec<Effect>) {
        self.secret.clear();
        self.error = None;
        self.info = None;
        self.stage = if self.locked {
            effects.push(Effect::Unlock);
            Stage::Unlocked
        } else {
            Stage::Accepted
        };
    }

    fn failed(&mut self, why: String, effects: &mut Vec<Effect>) {
        if !self.explained {
            self.error = Some(why);
        }
        self.not_slow();
        self.secret.clear();
        self.submit_on_prompt = false;
        effects.push(Effect::Shake);
        if self.answered {
            self.start_attempt(effects);
        } else {
            self.stage = Stage::Stopped;
        }
    }

    fn closed(&mut self, effects: &mut Vec<Effect>) {
        if !self.ready {
            effects.push(Effect::NoCheck);
            return;
        }
        if self.stage == Stage::Checking {
            self.error = Some(STOPPED.to_owned());
            self.info = None;
            effects.push(Effect::Shake);
        }
        self.respawn(RESPAWN, effects);
    }

    fn respawn(&mut self, after: Duration, effects: &mut Vec<Effect>) {
        self.stage = Stage::Booting;
        self.slow = false;
        self.process += 1;
        effects.push(Effect::Respawn(after));
    }

    fn submit(&mut self, effects: &mut Vec<Effect>) {
        match self.stage {
            Stage::Prompt(_) => {
                if self.secret.is_empty() {
                    return;
                }
                let secret = std::mem::take(&mut self.secret);
                self.stage = Stage::Checking;
                self.answered = true;
                self.slow = false;
                self.error = None;
                self.info = None;
                self.answers += 1;
                effects.push(Effect::Send(Request::Answer(secret)));
            }
            Stage::Booting | Stage::Starting => {
                self.submit_on_prompt = !self.secret.is_empty();
            }
            Stage::Stopped => {
                self.error = None;
                self.info = None;
                self.submit_on_prompt = !self.secret.is_empty();
                self.start_attempt(effects);
            }
            Stage::Confirm => self.accept(effects),
            Stage::Checking | Stage::Accepted | Stage::Unlocked => {}
        }
    }

    fn key(&mut self, key: Key, effects: &mut Vec<Effect>) {
        match self.stage {
            Stage::Accepted | Stage::Unlocked => return,
            Stage::Checking => {
                if self.slow && key == Key::Cancel {
                    self.info = None;
                    self.respawn(Duration::ZERO, effects);
                }
                return;
            }
            _ => {}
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
}
