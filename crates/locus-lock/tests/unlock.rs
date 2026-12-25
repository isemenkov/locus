#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::time::Duration;

use locus_lock::check::{FromCheck, Reply, Request};
use locus_lock::ui::card;
use locus_lock::unlock::{Effect, Event, FAILED, RESPAWN, SLOW, STOPPED, Stage, Unlock};
use locus_prompt::Key;

struct Screen(Unlock);

/// An effect as the tests name it; answers in clear text.
fn name(effect: &Effect) -> String {
    match effect {
        Effect::Send(Request::Start) => "start".into(),
        Effect::Send(Request::Answer(secret)) => {
            format!("answer {}", std::str::from_utf8(secret.expose()).unwrap())
        }
        Effect::Respawn(delay) => format!("respawn {}", delay.as_secs()),
        Effect::Pulse => "pulse".into(),
        Effect::Shake => "shake".into(),
        Effect::Unlock => "unlock".into(),
        Effect::NoCheck => "no check".into(),
    }
}

impl Screen {
    fn new() -> Self {
        Self(Unlock::new())
    }

    /// Ready, locked and asked for the password.
    fn asking() -> Self {
        let mut s = Self::new();
        assert_eq!(s.says(Reply::Ready), ["start"]);
        assert_eq!(s.says(prompt()), [""; 0]);
        assert_eq!(s.event(Event::Locked), [""; 0]);
        s
    }

    fn event(&mut self, event: Event) -> Vec<String> {
        self.0.handle(event).iter().map(name).collect()
    }

    fn says(&mut self, reply: Reply) -> Vec<String> {
        let process = self.0.process();
        self.event(Event::Check(process, FromCheck::Reply(reply)))
    }

    fn dies(&mut self) -> Vec<String> {
        let process = self.0.process();
        self.event(Event::Check(process, FromCheck::Closed))
    }

    fn types(&mut self, text: &str) {
        assert_eq!(self.event(Event::Key(Key::Text(text.into()))), ["pulse"]);
    }

    fn enter(&mut self) -> Vec<String> {
        self.event(Event::Key(Key::Submit))
    }

    fn answers(&mut self, text: &str) {
        self.types(text);
        assert_eq!(self.enter(), [format!("answer {text}")]);
        assert_eq!(self.0.stage(), &Stage::Checking);
    }
}

fn prompt() -> Reply {
    Reply::Prompt("Password: ".into())
}

#[test]
fn a_right_password_unlocks() {
    let mut s = Screen::asking();
    assert_eq!(card(&s.0).fields[0].prompt, "Password:");
    assert!(!card(&s.0).busy);
    s.answers("ok");
    assert!(card(&s.0).busy);
    assert_eq!(s.says(Reply::Accepted), ["unlock"]);
    assert_eq!(s.0.stage(), &Stage::Unlocked);
    assert_eq!(s.enter(), [""; 0]);
    assert_eq!(s.dies(), [""; 0], "the check has done its part");
}

#[test]
fn a_wrong_password_shakes_and_asks_again() {
    let mut s = Screen::asking();
    s.answers("no");
    assert_eq!(s.says(Reply::Denied), ["shake", "start"]);
    assert_eq!(s.0.error(), Some(FAILED));
    assert_eq!(s.says(prompt()), [""; 0]);
    assert_eq!(s.0.error(), Some(FAILED), "stays until the next answer");
    s.answers("ok");
    assert_eq!(s.0.error(), None);
    assert_eq!(s.says(Reply::Accepted), ["unlock"]);
}

#[test]
fn enter_on_an_empty_field_is_ignored() {
    let mut s = Screen::asking();
    assert_eq!(s.enter(), [""; 0]);
    s.types("x");
    s.event(Event::Key(Key::Backspace));
    assert_eq!(s.enter(), [""; 0]);
    s.types("xyz");
    s.event(Event::Key(Key::Cancel));
    assert_eq!(s.enter(), [""; 0]);
    assert_eq!(s.0.stage(), &Stage::Prompt("Password: ".into()));

    let mut early = Screen::new();
    assert_eq!(early.enter(), [""; 0]);
    early.says(Reply::Ready);
    assert_eq!(early.says(prompt()), [""; 0]);
}

#[test]
fn a_password_typed_before_the_prompt_is_sent_with_it() {
    let mut s = Screen::new();
    s.types("ok");
    assert_eq!(s.enter(), [""; 0]);
    assert_eq!(s.says(Reply::Ready), ["start"]);
    assert_eq!(s.says(prompt()), ["answer ok"]);
}

#[test]
fn an_acceptance_before_the_lock_waits_for_it() {
    let mut s = Screen::new();
    s.says(Reply::Ready);
    s.says(prompt());
    s.answers("ok");
    assert_eq!(s.says(Reply::Accepted), [""; 0]);
    assert_eq!(s.0.stage(), &Stage::Accepted);
    assert_eq!(s.dies(), [""; 0]);
    assert_eq!(s.event(Event::Locked), ["unlock"]);
}

#[test]
fn messages_show_and_explain_a_failure() {
    let mut s = Screen::asking();
    assert_eq!(s.says(Reply::Info("2 tries left".into())), [""; 0]);
    assert_eq!(card(&s.0).info.as_deref(), Some("2 tries left"));
    s.answers("no");
    assert_eq!(s.0.info(), None);
    s.says(Reply::Error("Account locked".into()));
    s.says(Reply::Denied);
    assert_eq!(s.0.error(), Some("Account locked"), "PAM knows better");
    s.says(prompt());
    s.answers("no");
    s.says(Reply::Denied);
    assert_eq!(s.0.error(), Some(FAILED), "only for that attempt");
}

#[test]
fn two_questions_are_answered_in_turn() {
    let mut s = Screen::asking();
    s.answers("ok");
    assert_eq!(s.says(Reply::Prompt("Code: ".into())), [""; 0]);
    assert_eq!(card(&s.0).fields[0].prompt, "Code:");
    assert_eq!(s.enter(), [""; 0]);
    s.answers("123");
    assert_eq!(s.says(Reply::Accepted), ["unlock"]);
}

#[test]
fn a_user_accepted_without_a_question_unlocks_on_enter() {
    let mut s = Screen::new();
    s.says(Reply::Ready);
    s.event(Event::Locked);
    s.says(Reply::Info("Welcome".into()));
    assert_eq!(s.says(Reply::Accepted), [""; 0], "nobody asked to unlock");
    assert_eq!(s.0.stage(), &Stage::Confirm);
    assert_eq!(s.enter(), ["unlock"]);
}

#[test]
fn an_attempt_that_fails_unanswered_waits_for_enter() {
    let mut s = Screen::new();
    s.says(Reply::Ready);
    s.event(Event::Locked);
    assert_eq!(s.says(Reply::Failed("Module is unknown".into())), ["shake"]);
    assert_eq!(s.0.stage(), &Stage::Stopped);
    assert_eq!(s.0.error(), Some("Module is unknown"));
    assert_eq!(s.enter(), ["start"]);
    assert_eq!(s.0.error(), None);
}

#[test]
fn a_check_that_dies_idle_is_replaced_and_the_typing_kept() {
    let mut s = Screen::asking();
    s.types("o");
    assert_eq!(RESPAWN, Duration::from_secs(1));
    assert_eq!(s.dies(), ["respawn 1"]);
    assert_eq!(s.0.error(), None);
    s.types("k");
    let old = s.0.process() - 1;
    assert_eq!(
        s.event(Event::Check(old, FromCheck::Reply(Reply::Accepted))),
        [""; 0],
        "an older process has no say"
    );
    assert_eq!(s.event(Event::Check(old, FromCheck::Closed)), [""; 0]);
    assert_eq!(s.says(Reply::Ready), ["start"]);
    s.says(prompt());
    assert_eq!(s.enter(), ["answer ok"]);
}

#[test]
fn a_check_that_dies_checking_says_so_and_is_replaced() {
    let mut s = Screen::asking();
    s.answers("ok");
    assert_eq!(s.dies(), ["shake", "respawn 1"]);
    assert_eq!(s.0.error(), Some(STOPPED));
    assert_eq!(s.dies(), ["respawn 1"], "until one starts");
    assert_eq!(s.says(Reply::Ready), ["start"]);
}

#[test]
fn a_check_that_never_was_ready_ends_the_screen() {
    let mut s = Screen::new();
    assert!(!s.0.ready());
    assert_eq!(s.dies(), ["no check"]);
    let s = Screen::asking();
    assert!(s.0.ready());
}

#[test]
fn only_a_slow_check_can_be_cancelled() {
    let mut s = Screen::asking();
    s.answers("no");
    let first = s.0.answers();
    let escape = |s: &mut Screen| s.event(Event::Key(Key::Cancel));
    assert_eq!(escape(&mut s), [""; 0]);
    s.says(Reply::Denied);
    s.says(prompt());
    s.answers("ok");
    s.event(Event::Slow(first));
    assert_eq!(s.0.info(), None, "the timer of an older answer");
    let answer = s.0.answers();
    s.event(Event::Slow(answer));
    assert_eq!(s.0.info(), Some(SLOW));
    assert_eq!(escape(&mut s), ["respawn 0"]);
    assert_eq!(s.0.info(), None);
    assert_eq!(s.0.stage(), &Stage::Booting);
    s.says(Reply::Ready);
    s.says(prompt());
    s.answers("ok");
    assert_eq!(escape(&mut s), [""; 0], "slow counts per answer");

    let answer = s.0.answers();
    s.event(Event::Slow(answer));
    s.says(Reply::Prompt("Code: ".into()));
    assert_eq!(s.0.info(), None, "it asks, so it is not checking");
    s.answers("1");
    let answer = s.0.answers();
    s.event(Event::Slow(answer));
    s.says(Reply::Info("2 tries left".into()));
    s.says(Reply::Denied);
    assert_eq!(s.0.info(), Some("2 tries left"), "PAM's note stays");
}
