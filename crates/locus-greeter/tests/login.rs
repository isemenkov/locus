#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_greeter::greetd::{ErrorKind, FromGreetd, Kind, MessageKind, Reply, Request};
use locus_greeter::login::{Effect, Event, FAILED, Login, Session, Stage};
use locus_greeter::ui::card;
use locus_greeter::users::User;
use locus_prompt::Key;

/// Effects as text, so a table reads like greetd's log.
fn show(effects: Vec<Effect>) -> Vec<String> {
    effects
        .into_iter()
        .map(|effect| match effect {
            Effect::Send(message) => {
                let request = match message.request {
                    Request::CreateSession { username } => format!("create {username}"),
                    Request::Respond(None) => "respond".to_owned(),
                    Request::Respond(Some(secret)) => format!(
                        "respond {:?}",
                        std::str::from_utf8(secret.expose()).unwrap()
                    ),
                    Request::StartSession { cmd, env } => {
                        format!("start {} {}", cmd.join(" "), env.join(" "))
                    }
                    Request::CancelSession => "cancel".to_owned(),
                };
                format!("{}: {request}", message.attempt)
            }
            Effect::Pulse => "pulse".to_owned(),
            Effect::Shake => "shake".to_owned(),
            Effect::Finished => "finished".to_owned(),
            Effect::Lost => "lost".to_owned(),
        })
        .collect()
}

struct Screen {
    login: Login,
}

impl Screen {
    fn new(names: &[&str]) -> Self {
        let users = (1000..)
            .zip(names)
            .map(|(uid, name)| User {
                uid,
                name: (*name).to_owned(),
            })
            .collect();
        let session = Session {
            cmd: vec!["locus-session".into()],
            env: vec!["A=b".into()],
        };
        let (login, effects) = Login::new(users, session);
        assert_eq!(
            show(effects),
            ["1: cancel".to_owned(), format!("1: create {}", names[0])]
        );
        Self { login }
    }

    fn reply(&mut self, attempt: u64, to: Kind, reply: Reply) -> Vec<String> {
        show(
            self.login
                .handle(Event::Greetd(FromGreetd::Reply { attempt, to, reply })),
        )
    }

    fn says(&mut self, attempt: u64, to: Kind, kind: MessageKind, text: &str) -> Vec<String> {
        self.reply(
            attempt,
            to,
            Reply::AuthMessage {
                auth_message_type: kind,
                auth_message: text.to_owned(),
            },
        )
    }

    fn asks(&mut self, attempt: u64) -> Vec<String> {
        self.says(attempt, Kind::Create, MessageKind::Secret, "Password: ")
    }

    fn refuses(&mut self, attempt: u64, to: Kind, error_type: ErrorKind) -> Vec<String> {
        self.reply(
            attempt,
            to,
            Reply::Error {
                error_type,
                description: "greetd says no".into(),
            },
        )
    }

    fn key(&mut self, key: Key) -> Vec<String> {
        show(self.login.handle(Event::Key(key)))
    }

    fn enter(&mut self, text: &str) -> Vec<String> {
        assert_eq!(self.key(Key::Text(text.into())), ["pulse"]);
        self.key(Key::Submit)
    }
}

const NOTHING: [&str; 0] = [];
const START: &str = "start locus-session A=b";

#[test]
fn the_right_password_starts_the_session() {
    let mut s = Screen::new(&["ann"]);
    assert_eq!(s.reply(1, Kind::Cancel, Reply::Success), NOTHING);
    assert_eq!(s.login.stage(), &Stage::Starting, "cancelling is no login");
    assert_eq!(s.asks(1), NOTHING);
    assert_eq!(s.login.stage(), &Stage::Prompt("Password: ".into()));
    assert_eq!(s.enter("ok"), ["1: respond \"ok\""]);
    assert_eq!(s.login.stage(), &Stage::Checking);
    assert_eq!(
        s.reply(1, Kind::Respond, Reply::Success),
        [format!("1: {START}")]
    );
    assert_eq!(s.key(Key::Submit), NOTHING);
    assert_eq!(s.key(Key::Text("x".into())), NOTHING);
    assert_eq!(s.reply(1, Kind::Start, Reply::Success), ["finished"]);
    assert_eq!(
        show(s.login.handle(Event::Greetd(FromGreetd::Closed))),
        NOTHING
    );
}

#[test]
fn a_wrong_password_asks_again() {
    let mut s = Screen::new(&["ann"]);
    s.asks(1);
    s.enter("no");
    assert_eq!(
        s.refuses(1, Kind::Respond, ErrorKind::AuthError),
        ["shake", "2: cancel", "2: create ann"]
    );
    assert_eq!(s.login.error(), Some(FAILED));
    s.asks(2);
    assert_eq!(s.login.error(), Some(FAILED), "it stays until the next try");
    assert_eq!(s.enter("ok"), ["2: respond \"ok\""]);
    assert_eq!(s.login.error(), None);
    assert_eq!(
        s.reply(2, Kind::Respond, Reply::Success),
        [format!("2: {START}")]
    );
}

#[test]
fn notes_are_shown_and_answered_empty() {
    let mut s = Screen::new(&["ann"]);
    assert_eq!(
        s.says(1, Kind::Create, MessageKind::Info, "Welcome"),
        ["1: respond"]
    );
    assert_eq!(s.login.info(), Some("Welcome"));
    s.says(1, Kind::Respond, MessageKind::Secret, "Password: ");
    s.enter("no");
    assert_eq!(s.login.info(), None);
    assert_eq!(
        s.says(1, Kind::Respond, MessageKind::Error, "Account locked"),
        ["1: respond"]
    );
    s.refuses(1, Kind::Respond, ErrorKind::AuthError);
    assert_eq!(s.login.error(), Some("Account locked"), "PAM knows better");
}

#[test]
fn a_second_question_is_asked_on_the_same_field() {
    let mut s = Screen::new(&["ann"]);
    s.asks(1);
    s.enter("ok");
    assert_eq!(
        s.says(1, Kind::Respond, MessageKind::Visible, "Code: "),
        NOTHING
    );
    assert_eq!(s.login.stage(), &Stage::Prompt("Code: ".into()));
    assert_eq!(s.enter("123"), ["1: respond \"123\""]);
    assert_eq!(
        s.reply(1, Kind::Respond, Reply::Success),
        [format!("1: {START}")]
    );
}

#[test]
fn enter_before_the_prompt_answers_it_when_it_comes() {
    let mut s = Screen::new(&["ann"]);
    assert_eq!(s.enter("ok"), NOTHING);
    assert_eq!(s.asks(1), ["1: respond \"ok\""]);
}

#[test]
fn tab_picks_another_user_even_during_a_check() {
    let mut s = Screen::new(&["ann", "bob"]);
    s.asks(1);
    s.enter("ok");
    assert_eq!(s.key(Key::Text("x".into())), NOTHING, "keys wait");
    assert_eq!(s.key(Key::Next), ["2: cancel", "2: create bob"]);
    assert_eq!(s.login.user().name, "bob");
    assert_eq!(
        s.reply(1, Kind::Respond, Reply::Success),
        NOTHING,
        "ann's late success starts nothing"
    );
    assert_eq!(s.login.stage(), &Stage::Starting);
    s.asks(2);
    assert_eq!(s.enter("b"), ["2: respond \"b\""]);
    assert_eq!(s.key(Key::Prev), ["3: cancel", "3: create ann"]);
    assert_eq!(s.key(Key::Prev), ["4: cancel", "4: create bob"]);
    let mut alone = Screen::new(&["ann"]);
    assert_eq!(alone.key(Key::Next), NOTHING);
}

#[test]
fn a_switch_forgets_the_typed_password() {
    let mut s = Screen::new(&["ann", "bob"]);
    assert_eq!(s.enter("ok"), NOTHING);
    s.key(Key::Next);
    assert_eq!(s.asks(2), NOTHING, "nothing is submitted for bob");
    assert_eq!(s.key(Key::Submit), ["2: respond \"\""]);
}

#[test]
fn escape_and_ctrl_u_clear_the_field() {
    for key in [Key::Cancel, Key::ClearLine] {
        let mut s = Screen::new(&["ann"]);
        s.asks(1);
        s.key(Key::Text("secret".into()));
        assert_eq!(s.key(key), ["pulse"]);
        assert_eq!(s.enter("ok"), ["1: respond \"ok\""]);
    }
}

#[test]
fn a_session_that_does_not_start_is_reported() {
    let mut s = Screen::new(&["ann"]);
    s.asks(1);
    s.enter("ok");
    s.reply(1, Kind::Respond, Reply::Success);
    assert_eq!(
        s.refuses(1, Kind::Start, ErrorKind::Error),
        ["shake", "2: cancel", "2: create ann"]
    );
    assert_eq!(s.login.error(), Some("greetd says no"));
}

#[test]
fn a_failure_before_any_answer_waits_for_enter() {
    let mut s = Screen::new(&["ann"]);
    assert_eq!(s.refuses(1, Kind::Create, ErrorKind::Error), ["shake"]);
    assert_eq!(s.login.stage(), &Stage::Stopped);
    assert_eq!(s.key(Key::Submit), ["2: cancel", "2: create ann"]);
    assert_eq!(s.asks(2), NOTHING, "nothing was typed");
    let mut s = Screen::new(&["ann"]);
    s.refuses(1, Kind::Create, ErrorKind::Error);
    assert_eq!(s.enter("ok"), ["2: cancel", "2: create ann"]);
    assert_eq!(s.asks(2), ["2: respond \"ok\""]);
}

#[test]
fn an_account_without_a_password_logs_in_on_enter_only() {
    let mut s = Screen::new(&["ann", "bob"]);
    assert_eq!(s.reply(1, Kind::Create, Reply::Success), NOTHING);
    assert_eq!(s.login.stage(), &Stage::Ready);
    assert_eq!(s.key(Key::Submit), [format!("1: {START}")]);

    let mut s = Screen::new(&["ann"]);
    s.key(Key::Submit);
    assert_eq!(
        s.reply(1, Kind::Create, Reply::Success),
        [format!("1: {START}")]
    );

    let mut s = Screen::new(&["ann"]);
    s.says(1, Kind::Create, MessageKind::Info, "Swipe your finger");
    assert_eq!(
        s.reply(1, Kind::Respond, Reply::Success),
        [format!("1: {START}")],
        "a fingerprint is an answer"
    );
}

#[test]
fn a_closed_socket_ends_the_greeter() {
    let mut s = Screen::new(&["ann"]);
    s.asks(1);
    assert_eq!(
        show(s.login.handle(Event::Greetd(FromGreetd::Closed))),
        ["lost"]
    );
}

#[test]
fn the_card_names_the_host_the_user_and_the_question() {
    let mut s = Screen::new(&["ann", "bob"]);
    let starting = card(&s.login, "box");
    assert_eq!(starting.title, "box");
    assert_eq!(
        starting.identity.as_deref(),
        Some("Log in as ann  (Tab: 2 users)")
    );
    assert!(starting.busy);
    s.says(1, Kind::Create, MessageKind::Visible, "Code: ");
    let asking = card(&s.login, "box");
    assert_eq!(asking.fields[0].prompt, "Code:");
    assert!(!asking.busy);
    let alone = card(&Screen::new(&["ann"]).login, "box");
    assert_eq!(alone.identity.as_deref(), Some("Log in as ann"));
    assert!(!alone.hints.contains("Tab"));
}
