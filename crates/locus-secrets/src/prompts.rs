//! The prompt cards as a state machine. Pure: events in, effects out; the
//! caller checks passwords with the store, answers D-Bus and draws.
//!
//! One card shows at a time; others wait in order. An unlock card has one
//! field: Enter sends the password to be checked, a wrong one shakes and
//! clears the field. A create card has two: Enter or Tab on the first
//! moves on, Enter on the second compares them, refusing an empty
//! password and shaking on a mismatch. While a check runs keys do
//! nothing. Esc dismisses the card. A caller that leaves, `Dismiss`, or a
//! session lock ends cards without asking.

use std::collections::VecDeque;

use locus_prompt::Key;
use locus_prompt::secret::Secret;

pub type CardId = u64;

pub const WRONG: &str = "Wrong password";
pub const EMPTY: &str = "A keyring needs a password";
pub const MISMATCH: &str = "The passwords do not match";

/// What a card asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The password of an existing keyring.
    Unlock { label: String },
    /// A password for a new keyring.
    Create { label: String },
}

/// The program that asked, from its bus connection's process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caller {
    /// The executable's file name.
    pub program: Option<String>,
    pub command: Option<String>,
}

/// The store's answer to a [`Effect::Check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Unlocked, or created.
    Done,
    Wrong,
    /// Something else went wrong; the card shows it and stays.
    Failed(String),
}

#[derive(Debug)]
pub enum Event {
    Begin(CardId, Kind, Caller),
    Key(Key),
    Verdict(CardId, Verdict),
    /// `Dismiss`, or the caller left the bus.
    End(CardId),
    SessionLocked,
}

#[derive(Debug)]
pub enum Effect {
    /// Check, or create with, this password.
    Check(CardId, Secret),
    /// The card is gone: `true` when it was dismissed.
    Finish(CardId, bool),
    Pulse,
    Shake,
}

#[derive(Debug)]
pub struct Shown {
    pub id: CardId,
    pub kind: Kind,
    pub caller: Caller,
    /// One field to unlock, two to create.
    pub fields: Vec<Secret>,
    pub focus: usize,
    pub checking: bool,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Prompts {
    queue: VecDeque<(CardId, Kind, Caller)>,
    shown: Option<Shown>,
}

impl Prompts {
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
            Event::Begin(id, kind, caller) => {
                self.queue.push_back((id, kind, caller));
                if self.shown.is_none() {
                    self.show_next();
                }
            }
            Event::Key(key) => self.key(key, &mut effects),
            Event::Verdict(id, verdict) => self.verdict(id, verdict, &mut effects),
            Event::End(id) => self.end(id, &mut effects),
            Event::SessionLocked => {
                if let Some(shown) = self.shown.take() {
                    effects.push(Effect::Finish(shown.id, true));
                }
                for (id, _, _) in self.queue.drain(..) {
                    effects.push(Effect::Finish(id, true));
                }
            }
        }
        effects
    }

    fn show_next(&mut self) {
        self.shown = self.queue.pop_front().map(|(id, kind, caller)| {
            let fields = match kind {
                Kind::Unlock { .. } => 1,
                Kind::Create { .. } => 2,
            };
            Shown {
                id,
                kind,
                caller,
                fields: (0..fields).map(|_| Secret::new()).collect(),
                focus: 0,
                checking: false,
                error: None,
            }
        });
    }

    fn finish(&mut self, dismissed: bool, effects: &mut Vec<Effect>) {
        if let Some(shown) = self.shown.take() {
            effects.push(Effect::Finish(shown.id, dismissed));
        }
        self.show_next();
    }

    fn end(&mut self, id: CardId, effects: &mut Vec<Effect>) {
        if self.shown.as_ref().is_some_and(|s| s.id == id) {
            self.finish(true, effects);
            return;
        }
        let before = self.queue.len();
        self.queue.retain(|(queued, _, _)| *queued != id);
        if self.queue.len() != before {
            effects.push(Effect::Finish(id, true));
        }
    }

    fn verdict(&mut self, id: CardId, verdict: Verdict, effects: &mut Vec<Effect>) {
        let Some(shown) = self.shown.as_mut().filter(|s| s.id == id && s.checking) else {
            return;
        };
        shown.checking = false;
        match verdict {
            Verdict::Done => self.finish(false, effects),
            Verdict::Wrong => {
                for field in &mut shown.fields {
                    field.clear();
                }
                shown.focus = 0;
                shown.error = Some(WRONG.to_owned());
                effects.push(Effect::Shake);
            }
            Verdict::Failed(message) => {
                shown.error = Some(message);
                effects.push(Effect::Shake);
            }
        }
    }

    fn key(&mut self, key: Key, effects: &mut Vec<Effect>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if shown.checking {
            return;
        }
        let count = shown.fields.len();
        match key {
            Key::Cancel => self.finish(true, effects),
            Key::Text(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                if !text.is_empty() && shown.fields[shown.focus].push_str(&text) {
                    effects.push(Effect::Pulse);
                }
            }
            Key::Backspace => {
                shown.fields[shown.focus].pop();
                effects.push(Effect::Pulse);
            }
            Key::ClearLine => {
                shown.fields[shown.focus].clear();
                effects.push(Effect::Pulse);
            }
            Key::Next => shown.focus = (shown.focus + 1) % count,
            Key::Prev => shown.focus = (shown.focus + count - 1) % count,
            Key::Submit => Self::submit(shown, effects),
        }
    }

    fn submit(shown: &mut Shown, effects: &mut Vec<Effect>) {
        match shown.kind {
            Kind::Unlock { .. } => {
                if shown.fields[0].is_empty() {
                    return;
                }
                shown.checking = true;
                shown.error = None;
                effects.push(Effect::Check(
                    shown.id,
                    std::mem::take(&mut shown.fields[0]),
                ));
            }
            Kind::Create { .. } => {
                if shown.fields[0].is_empty() {
                    shown.focus = 0;
                    shown.error = Some(EMPTY.to_owned());
                    effects.push(Effect::Shake);
                    return;
                }
                if shown.focus == 0 {
                    shown.focus = 1;
                    return;
                }
                if shown.fields[0].expose() != shown.fields[1].expose() {
                    for field in &mut shown.fields {
                        field.clear();
                    }
                    shown.focus = 0;
                    shown.error = Some(MISMATCH.to_owned());
                    effects.push(Effect::Shake);
                    return;
                }
                shown.fields[1].clear();
                shown.checking = true;
                shown.error = None;
                effects.push(Effect::Check(
                    shown.id,
                    std::mem::take(&mut shown.fields[0]),
                ));
            }
        }
    }
}
