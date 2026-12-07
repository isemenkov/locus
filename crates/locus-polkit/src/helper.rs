//! polkit's PAM helper: one helper session per authentication attempt.
//!
//! With polkit 126 or later the helper is socket-activated at
//! [`SOCKET`]: the agent writes the user name and the cookie, a line
//! each, and polkit learns the caller from the socket. Without the socket
//! the setuid [`HELPER`] binary is spawned with the user name as its
//! argument and the cookie on stdin. Either way the helper then writes
//! lines (`PAM_PROMPT_ECHO_OFF <prompt>`, `PAM_ERROR_MSG <text>`, …,
//! `SUCCESS` or `FAILURE`), escaped like `g_strescape`, and reads one
//! answer line per prompt.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use tracing::{debug, warn};

use locus_prompt::secret::Secret;

pub const SOCKET: &str = "/run/polkit/agent-helper.socket";
pub const HELPER: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";

/// Longest helper line kept; the rest of a longer one is dropped.
const MAX_LINE: usize = 64 * 1024;

/// One line from the helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperLine {
    /// PAM asks for a secret, not shown while typed.
    PromptEchoOff(String),
    /// PAM asks for a visible answer; still read from the no-echo field.
    PromptEchoOn(String),
    ErrorMsg(String),
    TextInfo(String),
    Success,
    Failure,
    /// Anything else ends the helper session as a failure.
    Unknown(String),
}

/// Parses one line, with or without its newline.
#[must_use]
pub fn parse(line: &[u8]) -> HelperLine {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let text = String::from_utf8_lossy(&compress(line)).into_owned();
    let rest = |prefix: &str| text.strip_prefix(prefix).map(str::to_owned);
    if let Some(s) = rest("PAM_PROMPT_ECHO_OFF ") {
        HelperLine::PromptEchoOff(s)
    } else if let Some(s) = rest("PAM_PROMPT_ECHO_ON ") {
        HelperLine::PromptEchoOn(s)
    } else if let Some(s) = rest("PAM_ERROR_MSG ") {
        HelperLine::ErrorMsg(s)
    } else if let Some(s) = rest("PAM_TEXT_INFO ") {
        HelperLine::TextInfo(s)
    } else if text.starts_with("SUCCESS") {
        HelperLine::Success
    } else if text.starts_with("FAILURE") {
        HelperLine::Failure
    } else {
        HelperLine::Unknown(text)
    }
}

/// Undoes `g_strescape`, as `g_strcompress` does: `\b \f \n \r \t \v`,
/// one to three octal digits, and a backslash before anything else
/// stands for that character.
#[must_use]
pub fn compress(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let b = input[i];
        i += 1;
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let Some(&next) = input.get(i) else {
            break;
        };
        i += 1;
        match next {
            b'0'..=b'7' => {
                let mut value = u32::from(next - b'0');
                for _ in 0..2 {
                    match input.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(u8::try_from(value & 0xff).unwrap_or(0));
            }
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            other => out.push(other),
        }
    }
    out
}

/// Reads helper lines until end of input, a read error, or `on_line`
/// returning `false`.
pub fn read_lines(reader: impl Read, mut on_line: impl FnMut(HelperLine) -> bool) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut reader)
            .take(u64::try_from(MAX_LINE).unwrap_or(u64::MAX))
            .read_until(b'\n', &mut line)
        {
            Ok(0) => return,
            Ok(_) => {
                if !line.ends_with(b"\n") && line.len() >= MAX_LINE {
                    let mut rest = Vec::new();
                    if reader.read_until(b'\n', &mut rest).is_err() {
                        return;
                    }
                }
                if !on_line(parse(&line)) {
                    return;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => {
                debug!(%err, "reading the polkit helper");
                return;
            }
        }
    }
}

/// Where the helper is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperPaths {
    pub socket: PathBuf,
    pub helper: PathBuf,
}

impl Default for HelperPaths {
    fn default() -> Self {
        Self {
            socket: SOCKET.into(),
            helper: HELPER.into(),
        }
    }
}

impl HelperPaths {
    /// `LOCUS_POLKIT_HELPER_SOCKET` and `LOCUS_POLKIT_HELPER` instead of
    /// the standard paths when set.
    #[must_use]
    pub fn from_env(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Self {
        let get = |name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let standard = Self::default();
        Self {
            socket: get("LOCUS_POLKIT_HELPER_SOCKET").unwrap_or(standard.socket),
            helper: get("LOCUS_POLKIT_HELPER").unwrap_or(standard.helper),
        }
    }
}

/// A running helper session. Dropping it ends the session: the socket is
/// shut down or the helper killed, so its reader sees end of input.
#[derive(Debug)]
pub struct Helper {
    writer: Box<dyn WriteDebug>,
    stream: Option<UnixStream>,
    child: Option<Child>,
}

trait WriteDebug: Write + Send + std::fmt::Debug {}
impl<T: Write + Send + std::fmt::Debug> WriteDebug for T {}

/// What the helper writes; read on a thread of its own.
pub type HelperReader = Box<dyn Read + Send>;

impl Helper {
    /// Starts a session for `user` with `cookie`: the socket when it
    /// exists and accepts, else the spawned helper.
    ///
    /// # Errors
    ///
    /// When neither can be reached.
    pub fn open(paths: &HelperPaths, user: &str, cookie: &str) -> io::Result<(Self, HelperReader)> {
        if paths.socket.exists() {
            match UnixStream::connect(&paths.socket) {
                Ok(stream) => return Self::over_stream(stream, Some(user), cookie),
                Err(err) => warn!(
                    %err,
                    socket = %paths.socket.display(),
                    "polkit helper socket refused; spawning the helper"
                ),
            }
        }
        Self::spawn(&paths.helper, user, cookie)
    }

    /// A session over a connected stream: the socket-activated helper,
    /// which reads `user` first, or a fake one in tests.
    ///
    /// # Errors
    ///
    /// When the stream cannot be cloned or written.
    pub fn over_stream(
        stream: UnixStream,
        user: Option<&str>,
        cookie: &str,
    ) -> io::Result<(Self, HelperReader)> {
        let reader = stream.try_clone()?;
        let mut writer = stream.try_clone()?;
        if let Some(user) = user {
            writer.write_all(user.as_bytes())?;
            writer.write_all(b"\n")?;
        }
        writer.write_all(cookie.as_bytes())?;
        writer.write_all(b"\n")?;
        Ok((
            Self {
                writer: Box::new(writer),
                stream: Some(stream),
                child: None,
            },
            Box::new(reader),
        ))
    }

    fn spawn(helper: &Path, user: &str, cookie: &str) -> io::Result<(Self, HelperReader)> {
        let mut child = Command::new(helper)
            .arg(user)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("the helper's pipes were not opened"));
        };
        let written = stdin
            .write_all(cookie.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"));
        if let Err(err) = written {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        Ok((
            Self {
                writer: Box::new(stdin),
                stream: None,
                child: Some(child),
            },
            Box::new(stdout),
        ))
    }

    /// Answers a prompt with `secret` and a newline; `secret` is wiped as
    /// it is dropped.
    ///
    /// # Errors
    ///
    /// When the helper is gone.
    pub fn respond(&mut self, secret: Secret) -> io::Result<()> {
        self.writer.write_all(secret.expose())?;
        drop(secret);
        self.writer.write_all(b"\n")?;
        self.writer.flush()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(stream) = &self.stream {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
