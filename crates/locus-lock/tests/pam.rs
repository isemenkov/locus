//! The real libpam, with service files of the test's own.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::path::Path;

use locus_lock::pam::{Converse, Outcome, Transaction, service};
use locus_prompt::secret::Secret;

#[derive(Default)]
struct Answers {
    answer: Option<&'static str>,
    seen: Vec<String>,
}

impl Converse for Answers {
    fn ask(&mut self, prompt: &str) -> Option<Secret> {
        self.seen.push(format!("ask {prompt}"));
        let mut secret = Secret::new();
        assert!(secret.push_str(self.answer?));
        Some(secret)
    }

    fn info(&mut self, text: &str) {
        self.seen.push(format!("info {}", text.trim_end()));
    }

    fn error(&mut self, text: &str) {
        self.seen.push(format!("error {text}"));
    }
}

fn write(dir: &Path, service: &str, rules: &str) {
    std::fs::write(dir.join(service), rules).unwrap();
}

fn check(dir: &Path, service: &str, answers: &mut Answers) -> Result<Outcome, String> {
    let mut transaction = Transaction::start(service, "nobody-here", Some(dir), answers)?;
    Ok(transaction.authenticate())
}

#[test]
fn permit_accepts_and_deny_refuses() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "yes", "auth required pam_permit.so\n");
    write(dir.path(), "no", "auth required pam_deny.so\n");
    let mut answers = Answers::default();
    let accepted = check(dir.path(), "yes", &mut answers);
    assert_eq!(accepted, Ok(Outcome::Accepted));
    let denied = check(dir.path(), "no", &mut answers);
    assert_eq!(denied, Ok(Outcome::Denied));
    assert_eq!(answers.seen, [""; 0]);
}

#[test]
fn a_password_module_asks_and_messages_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let greeting = dir.path().join("greeting");
    std::fs::write(&greeting, "hello\n").unwrap();
    let rules = format!(
        "auth optional pam_echo.so file={}\nauth required pam_unix.so nodelay\n",
        greeting.display()
    );
    write(dir.path(), "ask", &rules);
    let mut answers = Answers {
        answer: Some("wrong"),
        ..Answers::default()
    };
    for _ in 0..2 {
        answers.seen.clear();
        let outcome = check(dir.path(), "ask", &mut answers).unwrap();
        assert_eq!(outcome, Outcome::Denied);
        assert_eq!(answers.seen, ["info hello", "ask Password: "]);
    }
}

#[test]
fn giving_up_on_a_question_is_no_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "ask", "auth required pam_unix.so nodelay\n");
    let outcome = check(dir.path(), "ask", &mut Answers::default()).unwrap();
    assert_ne!(outcome, Outcome::Accepted);
}

#[test]
fn a_missing_service_or_module_is_no_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "broken",
        "auth required pam_no_such_module.so\n",
    );
    for service in ["missing", "broken"] {
        match check(dir.path(), service, &mut Answers::default()) {
            Ok(Outcome::Accepted) => panic!("{service} accepted"),
            Ok(Outcome::Denied) => {}
            Ok(Outcome::Failed(reason)) | Err(reason) => assert_ne!(reason, ""),
        }
    }
}

#[test]
fn a_name_with_a_nul_is_refused() {
    assert!(Transaction::start("a\0b", "ann", None, &mut Answers::default()).is_err());
}

#[test]
fn the_service_of_its_own_wins_over_login() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(service(dir.path()), "login");
    write(dir.path(), "locus-lock", "");
    assert_eq!(service(dir.path()), "locus-lock");
}
