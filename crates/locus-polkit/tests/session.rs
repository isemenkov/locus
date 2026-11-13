#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use locus_polkit::helper::HelperLine;
use locus_polkit::identity::User;
use locus_polkit::session::{Agent, Effect, Event, FAILED, Key, Outcome, Request, Stage};

fn request(cookie: &str, users: &[&str]) -> Request {
    Request {
        action_id: "org.example.do".into(),
        message: "Do it".into(),
        icon_name: String::new(),
        details: BTreeMap::new(),
        cookie: cookie.into(),
        users: users
            .iter()
            .zip(1000..)
            .map(|(name, uid)| User {
                uid,
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

/// Effects without their payloads, for comparing.
#[derive(Debug, PartialEq, Eq)]
enum E {
    Start(u64, String),
    Stop,
    Respond(Vec<u8>),
    Finish(u64, Outcome),
    Pulse,
    Shake,
}

fn plain(effects: Vec<Effect>) -> Vec<E> {
    effects
        .into_iter()
        .map(|e| match e {
            Effect::StartHelper { attempt, user, .. } => E::Start(attempt, user),
            Effect::StopHelper => E::Stop,
            Effect::Respond(secret) => E::Respond(secret.expose().to_vec()),
            Effect::Finish(id, outcome) => E::Finish(id, outcome),
            Effect::Pulse => E::Pulse,
            Effect::Shake => E::Shake,
        })
        .collect()
}

fn run(agent: &mut Agent, event: Event) -> Vec<E> {
    plain(agent.handle(event))
}

fn key(agent: &mut Agent, key: Key) -> Vec<E> {
    run(agent, Event::Key(key))
}

fn prompt(agent: &mut Agent, attempt: u64) -> Vec<E> {
    run(
        agent,
        Event::Helper(attempt, HelperLine::PromptEchoOff("Password: ".into())),
    )
}

fn typed(agent: &mut Agent, text: &str) {
    for c in text.chars() {
        assert_eq!(key(agent, Key::Text(c.to_string())), [E::Pulse]);
    }
}

#[test]
fn begin_prompt_success() {
    let mut a = Agent::new();
    assert_eq!(
        run(&mut a, Event::Begin(1, request("c1", &["ann"]))),
        [E::Start(1, "ann".into())]
    );
    assert_eq!(a.shown().unwrap().stage, Stage::Starting);
    assert_eq!(prompt(&mut a, 1), []);
    typed(&mut a, "pw");
    assert_eq!(key(&mut a, Key::Submit), [E::Respond(b"pw".to_vec())]);
    assert_eq!(a.shown().unwrap().stage, Stage::Checking);
    assert!(a.shown().unwrap().secret.is_empty());
    assert!(
        key(&mut a, Key::Text("x".into())).is_empty(),
        "ignored while checking"
    );
    assert_eq!(
        run(&mut a, Event::Helper(1, HelperLine::Success)),
        [E::Stop, E::Finish(1, Outcome::Authorized)]
    );
    assert!(a.shown().is_none());
}

#[test]
fn a_failure_shakes_clears_and_retries() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    prompt(&mut a, 1);
    typed(&mut a, "bad");
    key(&mut a, Key::Submit);
    assert_eq!(
        run(&mut a, Event::Helper(1, HelperLine::Failure)),
        [E::Stop, E::Shake, E::Start(2, "ann".into())]
    );
    let shown = a.shown().unwrap();
    assert_eq!(shown.error.as_deref(), Some(FAILED));
    assert_eq!(shown.stage, Stage::Starting);
    assert!(shown.secret.is_empty());
    assert!(
        run(&mut a, Event::Helper(1, HelperLine::Success)).is_empty(),
        "a stale attempt is ignored"
    );
    prompt(&mut a, 2);
    typed(&mut a, "good");
    key(&mut a, Key::Submit);
    assert!(a.shown().unwrap().error.is_none());
    assert_eq!(
        run(&mut a, Event::Helper(2, HelperLine::Success)),
        [E::Stop, E::Finish(1, Outcome::Authorized)]
    );
}

#[test]
fn a_pam_error_is_kept_over_the_generic_text() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    prompt(&mut a, 1);
    key(&mut a, Key::Submit);
    run(
        &mut a,
        Event::Helper(1, HelperLine::ErrorMsg("Account locked".into())),
    );
    run(&mut a, Event::HelperClosed(1));
    assert_eq!(a.shown().unwrap().error.as_deref(), Some("Account locked"));
}

#[test]
fn enter_before_the_prompt_answers_it_when_it_comes() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    typed(&mut a, "pw");
    assert_eq!(key(&mut a, Key::Submit), []);
    assert_eq!(prompt(&mut a, 1), [E::Respond(b"pw".to_vec())]);
}

#[test]
fn a_helper_ending_on_its_own_waits_for_enter() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    assert_eq!(run(&mut a, Event::HelperClosed(1)), [E::Stop]);
    assert_eq!(a.shown().unwrap().stage, Stage::Stopped);
    assert_eq!(
        key(&mut a, Key::Submit),
        [E::Stop, E::Start(2, "ann".into())]
    );
    assert_eq!(run(&mut a, Event::HelperFailed(2)), []);
    let shown = a.shown().unwrap();
    assert_eq!(shown.stage, Stage::Stopped);
    assert!(shown.error.is_some());
}

#[test]
fn escape_cancels() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    prompt(&mut a, 1);
    typed(&mut a, "pw");
    assert_eq!(
        key(&mut a, Key::Cancel),
        [E::Stop, E::Finish(1, Outcome::Cancelled)]
    );
    assert!(a.shown().is_none());
}

#[test]
fn polkit_cancels_the_shown_or_a_queued_request() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    assert_eq!(run(&mut a, Event::Begin(2, request("c2", &["ann"]))), []);
    run(&mut a, Event::Begin(3, request("c3", &["ann"])));
    assert_eq!(a.queued(), 2);
    assert_eq!(
        run(&mut a, Event::Cancel("c2".into())),
        [E::Finish(2, Outcome::Cancelled)]
    );
    assert_eq!(a.queued(), 1);
    assert_eq!(
        run(&mut a, Event::Cancel("c1".into())),
        [
            E::Stop,
            E::Finish(1, Outcome::Cancelled),
            E::Start(2, "ann".into())
        ]
    );
    assert_eq!(a.shown().unwrap().id, 3);
    assert_eq!(run(&mut a, Event::Cancel("nope".into())), []);
}

#[test]
fn queued_requests_show_in_order() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    run(&mut a, Event::Begin(2, request("c2", &["bob"])));
    prompt(&mut a, 1);
    key(&mut a, Key::Submit);
    assert_eq!(
        run(&mut a, Event::Helper(1, HelperLine::Success)),
        [
            E::Stop,
            E::Finish(1, Outcome::Authorized),
            E::Start(2, "bob".into())
        ]
    );
    assert_eq!(a.shown().unwrap().id, 2);
    assert_eq!(a.queued(), 0);
}

#[test]
fn tab_cycles_users_and_restarts_the_helper() {
    let mut a = Agent::new();
    run(
        &mut a,
        Event::Begin(1, request("c1", &["ann", "root", "bob"])),
    );
    typed(&mut a, "x");
    assert_eq!(
        key(&mut a, Key::NextUser),
        [E::Stop, E::Start(2, "root".into())]
    );
    assert!(a.shown().unwrap().secret.is_empty());
    key(&mut a, Key::NextUser);
    assert_eq!(a.shown().unwrap().user().name, "bob");
    assert_eq!(
        key(&mut a, Key::NextUser),
        [E::Stop, E::Start(4, "ann".into())]
    );
    assert_eq!(
        key(&mut a, Key::PrevUser),
        [E::Stop, E::Start(5, "bob".into())]
    );
    let mut single = Agent::new();
    run(&mut single, Event::Begin(1, request("c1", &["ann"])));
    assert_eq!(key(&mut single, Key::NextUser), []);
}

#[test]
fn editing_keys_pulse() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    typed(&mut a, "abc");
    assert_eq!(key(&mut a, Key::Backspace), [E::Pulse]);
    assert_eq!(a.shown().unwrap().secret.expose(), b"ab");
    assert_eq!(key(&mut a, Key::ClearLine), [E::Pulse]);
    assert!(a.shown().unwrap().secret.is_empty());
    assert_eq!(key(&mut a, Key::Backspace), [E::Pulse], "even when empty");
    assert_eq!(key(&mut a, Key::Text("\u{7}".into())), []);
}

#[test]
fn a_request_nobody_can_answer_fails_at_once() {
    let mut a = Agent::new();
    assert_eq!(
        run(&mut a, Event::Begin(1, request("c1", &[]))),
        [E::Finish(1, Outcome::Failed)]
    );
    assert!(a.shown().is_none());
}

#[test]
fn info_lines_show_and_clear_on_submit() {
    let mut a = Agent::new();
    run(&mut a, Event::Begin(1, request("c1", &["ann"])));
    run(
        &mut a,
        Event::Helper(1, HelperLine::TextInfo("Touch the key".into())),
    );
    assert_eq!(a.shown().unwrap().info.as_deref(), Some("Touch the key"));
    run(
        &mut a,
        Event::Helper(1, HelperLine::PromptEchoOn("Login: ".into())),
    );
    assert_eq!(
        a.shown().unwrap().stage,
        Stage::Prompt {
            text: "Login: ".into(),
            echo: true
        }
    );
    key(&mut a, Key::Submit);
    assert!(a.shown().unwrap().info.is_none());
}
