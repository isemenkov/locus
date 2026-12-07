#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use locus_prompt::Key;
use locus_prompt::secret::Secret;
use locus_secrets::prompts::{
    Caller, EMPTY, Effect, Event, Kind, MISMATCH, Prompts, Verdict, WRONG,
};

fn unlock(id: u64) -> Event {
    Event::Begin(
        id,
        Kind::Unlock {
            label: "Login".into(),
        },
        Caller::default(),
    )
}

fn create(id: u64) -> Event {
    Event::Begin(
        id,
        Kind::Create {
            label: "Login".into(),
        },
        Caller::default(),
    )
}

fn typed(prompts: &mut Prompts, text: &str) {
    prompts.handle(Event::Key(Key::Text(text.into())));
}

fn submit(prompts: &mut Prompts) -> Vec<Effect> {
    prompts.handle(Event::Key(Key::Submit))
}

fn checked(effects: &[Effect]) -> Option<(u64, Vec<u8>)> {
    effects.iter().find_map(|e| match e {
        Effect::Check(id, secret) => Some((*id, secret.expose().to_vec())),
        _ => None,
    })
}

fn finished(effects: &[Effect]) -> Vec<(u64, bool)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Finish(id, dismissed) => Some((*id, *dismissed)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_unlock_checks_the_password_and_finishes() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    assert!(submit(&mut prompts).is_empty());
    typed(&mut prompts, "pw");
    let effects = submit(&mut prompts);
    assert_eq!(checked(&effects), Some((1, b"pw".to_vec())));
    assert!(prompts.shown().unwrap().checking);
    typed(&mut prompts, "ignored");
    assert!(prompts.shown().unwrap().fields[0].is_empty());
    let effects = prompts.handle(Event::Verdict(1, Verdict::Done));
    assert_eq!(finished(&effects), [(1, false)]);
    assert!(prompts.shown().is_none());
}

#[test]
fn a_wrong_password_shakes_and_the_right_one_then_unlocks() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    typed(&mut prompts, "nope");
    submit(&mut prompts);
    let effects = prompts.handle(Event::Verdict(1, Verdict::Wrong));
    assert!(matches!(effects[..], [Effect::Shake]));
    let shown = prompts.shown().unwrap();
    assert_eq!(shown.error.as_deref(), Some(WRONG));
    assert!(!shown.checking);
    assert!(shown.fields[0].is_empty());
    typed(&mut prompts, "pw");
    assert_eq!(checked(&submit(&mut prompts)), Some((1, b"pw".to_vec())));
    assert_eq!(prompts.shown().unwrap().error, None);
    let effects = prompts.handle(Event::Verdict(1, Verdict::Done));
    assert_eq!(finished(&effects), [(1, false)]);
}

#[test]
fn escape_dismisses() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    let effects = prompts.handle(Event::Key(Key::Cancel));
    assert_eq!(finished(&effects), [(1, true)]);
}

#[test]
fn a_create_refuses_empty_and_mismatched_passwords() {
    let mut prompts = Prompts::new();
    prompts.handle(create(4));
    let effects = submit(&mut prompts);
    assert!(matches!(effects[..], [Effect::Shake]));
    assert_eq!(prompts.shown().unwrap().error.as_deref(), Some(EMPTY));
    typed(&mut prompts, "one");
    assert!(submit(&mut prompts).is_empty());
    assert_eq!(prompts.shown().unwrap().focus, 1);
    typed(&mut prompts, "two");
    let effects = submit(&mut prompts);
    assert!(matches!(effects[..], [Effect::Shake]));
    let shown = prompts.shown().unwrap();
    assert_eq!(shown.error.as_deref(), Some(MISMATCH));
    assert_eq!(shown.focus, 0);
    assert!(shown.fields.iter().all(Secret::is_empty));
    typed(&mut prompts, "same");
    prompts.handle(Event::Key(Key::Next));
    typed(&mut prompts, "same");
    let effects = submit(&mut prompts);
    assert_eq!(checked(&effects), Some((4, b"same".to_vec())));
    assert!(prompts.shown().unwrap().fields.iter().all(Secret::is_empty));
    let effects = prompts.handle(Event::Verdict(4, Verdict::Done));
    assert_eq!(finished(&effects), [(4, false)]);
}

#[test]
fn a_failure_keeps_the_card_and_shows_why() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    typed(&mut prompts, "pw");
    submit(&mut prompts);
    prompts.handle(Event::Verdict(1, Verdict::Failed("disk full".into())));
    assert_eq!(prompts.shown().unwrap().error.as_deref(), Some("disk full"));
    assert!(!prompts.shown().unwrap().checking);
}

#[test]
fn prompts_wait_their_turn() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    prompts.handle(create(2));
    prompts.handle(unlock(3));
    assert_eq!(prompts.shown().unwrap().id, 1);
    assert_eq!(prompts.queued(), 2);
    assert_eq!(finished(&prompts.handle(Event::End(3))), [(3, true)]);
    assert!(prompts.handle(Event::Verdict(2, Verdict::Done)).is_empty());
    prompts.handle(Event::Key(Key::Cancel));
    assert_eq!(prompts.shown().unwrap().id, 2);
    assert_eq!(prompts.shown().unwrap().fields.len(), 2);
    assert_eq!(finished(&prompts.handle(Event::End(2))), [(2, true)]);
    assert!(prompts.shown().is_none());
}

#[test]
fn a_session_lock_dismisses_every_card() {
    let mut prompts = Prompts::new();
    prompts.handle(unlock(1));
    prompts.handle(unlock(2));
    let effects = prompts.handle(Event::SessionLocked);
    assert_eq!(finished(&effects), [(1, true), (2, true)]);
    assert!(prompts.shown().is_none());
    assert_eq!(prompts.queued(), 0);
}
