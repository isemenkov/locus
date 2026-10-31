//! `custom_script` widgets: child processes whose stdout lines become the
//! widget's text, read on the bar's loop.
//!
//! Without `interval_ms` a script runs continuously: every line is an
//! update, exit 0 keeps the last text, any other exit restarts it after a
//! [`Backoff`] delay. With `interval_ms` it is run on that period from the
//! bar's start; the last line it printed before exiting is the text, and
//! a run still going at the next tick skips that tick. Each run starts in
//! its own process group; the group is killed and the child reaped when
//! the [`Script`] guard is dropped, and when a child whose stdout closed
//! does not exit within [`REAP_LIMIT`].

use std::cell::RefCell;
use std::io::{self, ErrorKind, Read};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, ChildStdout, ExitStatus, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction};
use locus_core::Command;
use rustix::process::{Pid, Signal, kill_process_group};
use tracing::{debug, warn};

use super::backoff::Backoff;
use crate::model::SystemUpdate;
use crate::widgets::ScriptSpec;

/// Longest line kept, in bytes; the rest of a longer line is dropped.
pub const LINE_CAP: usize = 1024;

/// How long a child whose stdout closed may take to exit.
pub const REAP_LIMIT: Duration = Duration::from_secs(2);
const REAP_POLL: Duration = Duration::from_millis(20);

/// Splits a byte stream into lines: `\n` or `\r\n` ends one, a line over
/// [`LINE_CAP`] bytes is cut there, invalid UTF-8 is replaced.
#[derive(Clone, Debug, Default)]
pub struct LineSplitter {
    buffer: Vec<u8>,
    /// The current line was cut; skip to its end.
    skipping: bool,
}

impl LineSplitter {
    /// The lines `data` completes.
    pub fn push(&mut self, data: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        for &byte in data {
            if byte == b'\n' {
                if !std::mem::take(&mut self.skipping) {
                    lines.push(self.take());
                }
                continue;
            }
            if self.skipping {
                continue;
            }
            self.buffer.push(byte);
            if self.buffer.len() >= LINE_CAP {
                lines.push(self.take());
                self.skipping = true;
            }
        }
        lines
    }

    /// What is left after the last newline, at end of stream.
    pub fn finish(&mut self) -> Option<String> {
        let skipped = std::mem::take(&mut self.skipping);
        (!self.buffer.is_empty() && !skipped).then(|| self.take())
    }

    fn take(&mut self) -> String {
        let mut line = std::mem::take(&mut self.buffer);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        String::from_utf8_lossy(&line).into_owned()
    }
}

/// One run of a script.
#[derive(Debug)]
pub struct ScriptRun {
    child: Child,
    stdout: ChildStdout,
    lines: LineSplitter,
    last: Option<String>,
    started: Instant,
}

/// What one read brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Complete lines, maybe none.
    Lines(Vec<String>),
    /// Stdout closed; the lines before it.
    Eof(Vec<String>),
}

impl ScriptRun {
    /// Starts `command` in a new process group with stdin closed, stdout
    /// piped and stderr shared.
    ///
    /// # Errors
    ///
    /// When it cannot be started.
    pub fn spawn(command: &Command) -> io::Result<Self> {
        let mut child = std::process::Command::new(command.program())
            .args(command.args())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .process_group(0)
            .spawn()?;
        let Some(stdout) = child.stdout.take() else {
            kill(&mut child);
            return Err(io::Error::other("no stdout pipe"));
        };
        rustix::io::ioctl_fionbio(&stdout, true)?;
        Ok(Self {
            child,
            stdout,
            lines: LineSplitter::default(),
            last: None,
            started: Instant::now(),
        })
    }

    #[must_use]
    pub fn stdout(&self) -> &ChildStdout {
        &self.stdout
    }

    /// One non-blocking read.
    pub fn read(&mut self) -> Output {
        let mut chunk = [0u8; 4096];
        match self.stdout.read(&mut chunk) {
            Ok(0) => {
                let rest: Vec<String> = self.lines.finish().into_iter().collect();
                self.remember(&rest);
                Output::Eof(rest)
            }
            Ok(n) => {
                let lines = self.lines.push(&chunk[..n]);
                self.remember(&lines);
                Output::Lines(lines)
            }
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                Output::Lines(Vec::new())
            }
            Err(err) => {
                debug!(%err, "script stdout");
                let rest: Vec<String> = self.lines.finish().into_iter().collect();
                self.remember(&rest);
                Output::Eof(rest)
            }
        }
    }

    fn remember(&mut self, lines: &[String]) {
        if let Some(line) = lines.last() {
            self.last = Some(line.clone());
        }
    }

    /// The last complete line so far.
    #[must_use]
    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }

    #[must_use]
    pub fn alive_for(&self) -> Duration {
        self.started.elapsed()
    }

    /// Its exit status if it has exited; never blocks.
    ///
    /// # Errors
    ///
    /// When the child cannot be waited for.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

impl Drop for ScriptRun {
    fn drop(&mut self) {
        kill(&mut self.child);
    }
}

/// Kills `child`'s process group and reaps it, if it has not exited.
///
/// The group is signalled only while `child` is unreaped: it pins the
/// group id, which could name another group once it is reaped.
fn kill(child: &mut Child) {
    if let Ok(None) = child.try_wait() {
        if kill_process_group(Pid::from_child(child), Signal::KILL).is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

struct Runner<D: 'static> {
    spec: ScriptSpec,
    handle: LoopHandle<'static, D>,
    apply: fn(&mut D, SystemUpdate),
    run: Option<ScriptRun>,
    /// Counts runs, so callbacks of an older one do nothing.
    serial: u64,
    backoff: Backoff,
    warned_overlap: bool,
}

type Shared<D> = Rc<RefCell<Runner<D>>>;

/// Keeps a started script running; dropping it kills the current run and
/// makes the script's loop sources remove themselves.
#[must_use = "the script stops when its guard is dropped"]
pub struct Script<D: 'static> {
    runner: Shared<D>,
}

impl<D: 'static> std::fmt::Debug for Script<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let runner = self.runner.borrow();
        f.debug_struct("Script")
            .field("program", &runner.spec.command.program())
            .field("running", &runner.run.is_some())
            .finish()
    }
}

/// Runs `spec` on `handle`'s loop, applying its text with `apply`, until
/// the returned guard is dropped.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    spec: ScriptSpec,
    apply: fn(&mut D, SystemUpdate),
) -> Script<D> {
    let interval = spec
        .interval_ms
        .map(|ms| Duration::from_millis(u64::from(ms)));
    let runner = Rc::new(RefCell::new(Runner {
        spec,
        handle: handle.clone(),
        apply,
        run: None,
        serial: 0,
        backoff: Backoff::default(),
        warned_overlap: false,
    }));
    match interval {
        None => launch(&runner),
        Some(period) => {
            launch(&runner);
            let ticker = Rc::downgrade(&runner);
            let inserted = handle.insert_source(Timer::from_duration(period), move |_, (), _| {
                let Some(ticker) = ticker.upgrade() else {
                    return TimeoutAction::Drop;
                };
                let busy = ticker.borrow().run.is_some();
                if busy {
                    let mut r = ticker.borrow_mut();
                    if !std::mem::replace(&mut r.warned_overlap, true) {
                        warn!(
                            program = r.spec.command.program(),
                            "script still running at its next interval; skipping runs until it exits"
                        );
                    }
                } else {
                    launch(&ticker);
                }
                TimeoutAction::ToDuration(period)
            });
            if let Err(err) = inserted {
                warn!(%err, "script interval timer");
            }
        }
    }
    Script { runner }
}

fn launch<D: 'static>(runner: &Shared<D>) {
    let mut r = runner.borrow_mut();
    let run = match ScriptRun::spawn(&r.spec.command) {
        Ok(run) => run,
        Err(err) => {
            warn!(program = r.spec.command.program(), %err, "script did not start");
            if r.spec.interval_ms.is_none() {
                drop(r);
                restart_later(runner, Duration::ZERO);
            }
            return;
        }
    };
    let fd = match run.stdout().as_fd().try_clone_to_owned() {
        Ok(fd) => fd,
        Err(err) => {
            warn!(%err, "script stdout");
            return;
        }
    };
    r.serial += 1;
    let serial = r.serial;
    r.run = Some(run);
    let reader = Rc::downgrade(runner);
    let inserted = r.handle.insert_source(
        Generic::new(fd, Interest::READ, Mode::Level),
        move |_, _, data| {
            let Some(reader) = reader.upgrade() else {
                return Ok(PostAction::Remove);
            };
            let mut r = reader.borrow_mut();
            if r.serial != serial {
                return Ok(PostAction::Remove);
            }
            let Some(run) = &mut r.run else {
                return Ok(PostAction::Remove);
            };
            let (lines, eof) = match run.read() {
                Output::Lines(lines) => (lines, false),
                Output::Eof(lines) => (lines, true),
            };
            let continuous = r.spec.interval_ms.is_none();
            if continuous && let Some(line) = lines.last() {
                let update = SystemUpdate::Script {
                    index: r.spec.index,
                    text: Some(line.clone()),
                };
                (r.apply)(data, update);
            }
            if !eof {
                return Ok(PostAction::Continue);
            }
            drop(r);
            reap(&reader, serial, data);
            Ok(PostAction::Remove)
        },
    );
    if let Err(err) = inserted {
        warn!(%err, "script stdout not watched");
        r.run = None;
    }
}

/// Stdout closed: waits for the exit without blocking, killing the child
/// after [`REAP_LIMIT`].
fn reap<D: 'static>(runner: &Shared<D>, serial: u64, data: &mut D) {
    if try_finish(runner, serial, data, false) {
        return;
    }
    let poller = Rc::downgrade(runner);
    let deadline = Instant::now() + REAP_LIMIT;
    let handle = runner.borrow().handle.clone();
    let inserted = handle.insert_source(Timer::from_duration(REAP_POLL), move |_, (), data| {
        let Some(poller) = poller.upgrade() else {
            return TimeoutAction::Drop;
        };
        let kill = Instant::now() >= deadline;
        if try_finish(&poller, serial, data, kill) {
            TimeoutAction::Drop
        } else {
            TimeoutAction::ToDuration(REAP_POLL)
        }
    });
    if let Err(err) = inserted {
        warn!(%err, "script reap timer");
        try_finish(runner, serial, data, true);
    }
}

/// `true` once the run is over (or no longer current).
fn try_finish<D: 'static>(runner: &Shared<D>, serial: u64, data: &mut D, kill: bool) -> bool {
    let mut r = runner.borrow_mut();
    if r.serial != serial {
        return true;
    }
    let Some(run) = &mut r.run else {
        return true;
    };
    let status = match run.try_wait() {
        Ok(Some(status)) => Some(status),
        Ok(None) if !kill => return false,
        Ok(None) => {
            debug!(
                program = r.spec.command.program(),
                "script closed stdout but kept running; killed"
            );
            None
        }
        Err(err) => {
            debug!(%err, "script wait");
            None
        }
    };
    let Some(run) = r.run.take() else {
        return true;
    };
    let alive = run.alive_for();
    let last = run.last().map(str::to_owned);
    drop(run);
    let index = r.spec.index;
    let apply = r.apply;
    let success = status.is_some_and(|s| s.success());
    if r.spec.interval_ms.is_some() {
        if !success {
            debug!(
                program = r.spec.command.program(),
                ?status,
                "script run failed"
            );
        }
        drop(r);
        apply(data, SystemUpdate::Script { index, text: last });
        return true;
    }
    if success {
        debug!(program = r.spec.command.program(), "script finished");
        return true;
    }
    let delay = r.backoff.delay(alive);
    warn!(
        program = r.spec.command.program(),
        ?status,
        ?delay,
        "script exited; restarting"
    );
    drop(r);
    restart_later(runner, delay);
    true
}

fn restart_later<D: 'static>(runner: &Shared<D>, delay: Duration) {
    let delay = if delay.is_zero() {
        runner.borrow_mut().backoff.delay(Duration::ZERO)
    } else {
        delay
    };
    let restarter = Rc::downgrade(runner);
    let handle = runner.borrow().handle.clone();
    let inserted = handle.insert_source(Timer::from_duration(delay), move |_, (), _| {
        if let Some(restarter) = restarter.upgrade() {
            launch(&restarter);
        }
        TimeoutAction::Drop
    });
    if let Err(err) = inserted {
        warn!(%err, "script restart timer");
    }
}
