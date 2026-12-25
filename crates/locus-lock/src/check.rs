//! The password check: `locus-lock --check`, a process of its own, since
//! PAM modules are foreign code that may block or crash, and the pipes to
//! it.
//!
//! The lock screen sends [`Request`]s, the check answers with [`Reply`]s:
//! `Ready` once, then for each `Start` any number of prompts and messages
//! and one of `Accepted`, `Denied` and `Failed`. A frame is a kind byte, the
//! payload's length (32 bits, little endian) and the payload.
//!
//! When the lock screen goes away in the middle of an attempt the check
//! exits at once: an answer PAM gets as "none" would count as a wrong
//! password in `pam_faillock`.

use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};

use locus_prompt::secret::{CAPACITY, Secret};
use rustix::process::Signal;
use tracing::{debug, warn};
use zeroize::Zeroizing;

use crate::LockError;
use crate::pam::{self, Converse, Outcome, Transaction};

/// Bytes of a payload at most.
pub const MAX_PAYLOAD: usize = 64 * 1024;
const HEADER: usize = 5;
const PAM_DIRECTORY: &str = "/etc/pam.d";

#[derive(Debug)]
pub enum Request {
    /// Begins an attempt.
    Start,
    /// Answers a [`Reply::Prompt`].
    Answer(Secret),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// PAM has rules for the user; attempts may start.
    Ready,
    Prompt(String),
    Info(String),
    Error(String),
    Accepted,
    Denied,
    /// The attempt ended without a verdict.
    Failed(String),
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, what.into())
}

/// `kind` and `payload` as one frame, in a buffer that never moves.
fn frame(kind: u8, payload: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    let length = u32::try_from(payload.len()).map_err(io::Error::other)?;
    let mut frame = Zeroizing::new(Vec::with_capacity(HEADER + payload.len()));
    frame.push(kind);
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(payload);
    Ok(frame)
}

/// The next frame's kind and payload; `None` at the end of the input.
fn read_frame(mut input: impl Read, limit: usize) -> io::Result<Option<(u8, Zeroizing<Vec<u8>>)>> {
    let mut kind = [0];
    loop {
        match input.read(&mut kind) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    let mut length = [0; HEADER - 1];
    input.read_exact(&mut length)?;
    let length = usize::try_from(u32::from_le_bytes(length)).unwrap_or(usize::MAX);
    if length > limit {
        return Err(invalid(format!(
            "a payload of {length} bytes; the limit is {limit}"
        )));
    }
    let mut payload = Zeroizing::new(vec![0; length]);
    input.read_exact(&mut payload)?;
    Ok(Some((kind[0], payload)))
}

/// # Errors
///
/// When `output` fails.
pub fn write_request(mut output: impl Write, request: &Request) -> io::Result<()> {
    let frame = match request {
        Request::Start => frame(b'S', &[]),
        Request::Answer(secret) => frame(b'A', secret.expose()),
    }?;
    output.write_all(&frame)?;
    output.flush()
}

/// `None` at the end of the input.
///
/// # Errors
///
/// When `input` fails or holds something else.
pub fn read_request(input: impl Read) -> io::Result<Option<Request>> {
    let Some((kind, payload)) = read_frame(input, CAPACITY)? else {
        return Ok(None);
    };
    match kind {
        b'S' => Ok(Some(Request::Start)),
        b'A' => {
            let text = std::str::from_utf8(&payload).map_err(|_| invalid("not UTF-8"))?;
            let mut secret = Secret::new();
            if !secret.push_str(text) {
                return Err(invalid("an answer that is too long"));
            }
            Ok(Some(Request::Answer(secret)))
        }
        other => Err(invalid(format!("unknown request {other}"))),
    }
}

/// # Errors
///
/// When `output` fails.
pub fn write_reply(mut output: impl Write, reply: &Reply) -> io::Result<()> {
    let (kind, text) = match reply {
        Reply::Ready => (b'r', ""),
        Reply::Prompt(text) => (b'p', text.as_str()),
        Reply::Info(text) => (b'i', text.as_str()),
        Reply::Error(text) => (b'e', text.as_str()),
        Reply::Accepted => (b'a', ""),
        Reply::Denied => (b'd', ""),
        Reply::Failed(text) => (b'f', text.as_str()),
    };
    let end = text.floor_char_boundary(MAX_PAYLOAD);
    output.write_all(&frame(kind, &text.as_bytes()[..end])?)?;
    output.flush()
}

/// `None` at the end of the input.
///
/// # Errors
///
/// When `input` fails or holds something else.
pub fn read_reply(input: impl Read) -> io::Result<Option<Reply>> {
    let Some((kind, payload)) = read_frame(input, MAX_PAYLOAD)? else {
        return Ok(None);
    };
    let text = || String::from_utf8_lossy(&payload).into_owned();
    Ok(Some(match kind {
        b'r' => Reply::Ready,
        b'p' => Reply::Prompt(text()),
        b'i' => Reply::Info(text()),
        b'e' => Reply::Error(text()),
        b'a' => Reply::Accepted,
        b'd' => Reply::Denied,
        b'f' => Reply::Failed(text()),
        other => return Err(invalid(format!("unknown reply {other}"))),
    }))
}

struct Link<R, W, G> {
    input: R,
    output: W,
    /// Called when the other side is gone during an attempt.
    gone: G,
}

impl<R: Read, W: Write, G: Fn()> Link<R, W, G> {
    fn tell(&mut self, reply: &Reply) {
        if write_reply(&mut self.output, reply).is_err() {
            (self.gone)();
        }
    }
}

impl<R: Read, W: Write, G: Fn()> Converse for Link<R, W, G> {
    fn ask(&mut self, prompt: &str) -> Option<Secret> {
        self.tell(&Reply::Prompt(prompt.to_owned()));
        loop {
            match read_request(&mut self.input) {
                Ok(Some(Request::Answer(secret))) => return Some(secret),
                Ok(Some(Request::Start)) => {}
                Ok(None) | Err(_) => {
                    (self.gone)();
                    return None;
                }
            }
        }
    }

    fn info(&mut self, text: &str) {
        self.tell(&Reply::Info(text.to_owned()));
    }

    fn error(&mut self, text: &str) {
        self.tell(&Reply::Error(text.to_owned()));
    }
}

/// The check's side: runs `attempt` for each `Start` until the input ends.
/// `gone` is called when that happens in the middle of an attempt.
///
/// # Errors
///
/// When a pipe fails or the input is no request.
pub fn serve(
    input: impl Read,
    output: impl Write,
    gone: impl Fn(),
    mut attempt: impl FnMut(&mut dyn Converse) -> Outcome,
) -> io::Result<()> {
    let mut link = Link {
        input,
        output,
        gone,
    };
    write_reply(&mut link.output, &Reply::Ready)?;
    while let Some(request) = read_request(&mut link.input)? {
        if matches!(request, Request::Start) {
            let reply = match attempt(&mut link) {
                Outcome::Accepted => Reply::Accepted,
                Outcome::Denied => Reply::Denied,
                Outcome::Failed(reason) => Reply::Failed(reason),
            };
            write_reply(&mut link.output, &reply)?;
        }
    }
    Ok(())
}

/// Answers nothing; for loading the rules only.
struct Silent;

impl Converse for Silent {
    fn ask(&mut self, _: &str) -> Option<Secret> {
        None
    }

    fn info(&mut self, _: &str) {}

    fn error(&mut self, _: &str) {}
}

/// `locus-lock --check`: serves the lock screen on stdin and stdout.
///
/// # Errors
///
/// Without a user name or usable PAM rules, or when a pipe fails.
pub fn run() -> Result<(), LockError> {
    let user = current_user()?;
    let service = pam::service(Path::new(PAM_DIRECTORY));
    let refused = |reason| LockError::Pam {
        service: service.to_owned(),
        reason,
    };
    drop(Transaction::start(service, &user, None, &mut Silent).map_err(refused)?);
    if let Err(err) = rustix::process::set_parent_process_death_signal(Some(Signal::KILL)) {
        warn!(%err, "the check may outlive the lock screen");
    }
    let (input, output) =
        take_stdio().map_err(|err| LockError::io("taking stdin and stdout", err))?;
    debug!(user, service, "ready to check");
    serve(
        input,
        output,
        || std::process::exit(0),
        |converse| match Transaction::start(service, &user, None, converse) {
            Ok(mut transaction) => transaction.authenticate(),
            Err(reason) => Outcome::Failed(reason),
        },
    )
    .map_err(|err| LockError::io("talking to the lock screen", err))
}

/// The pipes, taken off stdin and stdout, where a PAM module or a program
/// it runs could read an answer or write into the replies.
fn take_stdio() -> io::Result<(std::fs::File, std::fs::File)> {
    let input = rustix::io::fcntl_dupfd_cloexec(rustix::stdio::stdin(), 3)?;
    let output = rustix::io::fcntl_dupfd_cloexec(rustix::stdio::stdout(), 3)?;
    let null = std::fs::File::open("/dev/null")?;
    rustix::stdio::dup2_stdin(&null)?;
    rustix::stdio::dup2_stdout(rustix::stdio::stderr())?;
    Ok((input.into(), output.into()))
}

/// The name of the user this process runs as, through `getent` and so
/// through NSS.
///
/// # Errors
///
/// [`LockError::NoUser`] when the user has none.
pub fn current_user() -> Result<String, LockError> {
    let uid = rustix::process::getuid().as_raw();
    let output = Command::new("getent")
        .args(["passwd", &uid.to_string()])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| LockError::io("looking the user up with getent", err))?;
    user_name(&String::from_utf8_lossy(&output.stdout), uid).ok_or(LockError::NoUser(uid))
}

/// The name in a `passwd` line of `uid`.
fn user_name(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next().filter(|name| !name.is_empty())?;
        (fields.nth(1)?.parse() == Ok(uid)).then(|| name.to_owned())
    })
}

/// What a check process reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromCheck {
    Reply(Reply),
    /// The process is gone or talks nonsense.
    Closed,
}

/// A running check process; dropping it kills the process.
#[derive(Debug)]
pub struct Check {
    child: Option<Child>,
    stdin: ChildStdin,
}

impl Check {
    /// Starts `command`. `on_event` runs on a thread of its own, last with
    /// [`FromCheck::Closed`], and returns whether to go on.
    ///
    /// # Errors
    ///
    /// When the process or the thread cannot be started.
    pub fn spawn(
        command: &mut Command,
        on_event: impl Fn(FromCheck) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            end(child);
            return Err(io::Error::other("the pipes of the check were not opened"));
        };
        let check = Self {
            child: Some(child),
            stdin,
        };
        std::thread::Builder::new()
            .name("locus-lock-check".into())
            .spawn(move || {
                loop {
                    match read_reply(&mut stdout) {
                        Ok(Some(reply)) => {
                            if !on_event(FromCheck::Reply(reply)) {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(err) => {
                            warn!(%err, "the password check");
                            break;
                        }
                    }
                }
                on_event(FromCheck::Closed);
            })?;
        Ok(check)
    }

    /// Sends `request`. A process that is gone is reported by its closed
    /// output, not here.
    pub fn send(&mut self, request: &Request) {
        if let Err(err) = write_request(&mut self.stdin, request) {
            debug!(%err, "writing to the password check");
        }
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            end(child);
        }
    }
}

/// Kills `child` and waits for it on another thread: a process stuck in
/// the kernel must not freeze the screen.
fn end(mut child: Child) {
    let _ = child.kill();
    let waiter = std::thread::Builder::new().name("locus-lock-reap".into());
    if let Err(err) = waiter.spawn(move || child.wait()) {
        debug!(%err, "the ended check is not waited for");
    }
}

#[cfg(test)]
mod tests {
    use super::user_name;

    #[test]
    fn the_user_name_comes_from_the_line_of_the_uid() {
        let ann = "ann:x:1000:100::/home/ann:/bin/sh\n";
        assert_eq!(user_name(ann, 1000).as_deref(), Some("ann"));
        for (passwd, uid) in [
            (ann, 100),
            ("", 1000),
            (":x:1000:100::/:/bin/sh", 1000),
            ("ann", 0),
        ] {
            assert_eq!(user_name(passwd, uid), None, "{passwd:?}");
        }
    }
}
