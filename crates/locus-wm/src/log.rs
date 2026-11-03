//! Recorded event logs: every [`Event`] a session fed to [`State::handle`],
//! replayable against this crate alone.
//!
//! A log is newline-delimited JSON. The first line is a [`Header`] with
//! everything [`State::new`] took; then one [`LogLine::Event`] per event
//! with its time since recording started, and a [`LogLine::Checkpoint`]
//! holding the [`StateSnapshot`] after every [`CHECKPOINT_EVERY`]th event
//! and at a clean exit. [`replay`] rebuilds the state, applies every event
//! and fails on the first checkpoint that differs or invariant that
//! breaks. A last line without its newline is a write a crash cut short and
//! is ignored.

use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::io::{self, BufRead, Write};
use std::time::{Duration, Instant};

use locus_core::{ManualClock, StateSnapshot, WindowId};
use locus_rules::{Rule, RuleSet};
use serde::{Deserialize, Serialize};

use crate::{Event, State, WmConfig, invariants};

/// The format version a [`Header`] carries; [`replay`] reads only this one.
pub const VERSION: u32 = 1;

/// Events between two checkpoints.
pub const CHECKPOINT_EVERY: u64 = 100;

/// The first line of a log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub v: u32,
    /// The version of the Locus that wrote the log.
    pub locus: String,
    pub wm: WmConfig,
    /// [`WmConfig::border_width`], which `wm` does not serialize.
    pub border_width: f64,
    pub rules: Vec<Rule>,
}

/// One line of a log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogLine {
    Header(Header),
    /// `t_ns`: nanoseconds from the start of recording to the instant
    /// `handle` read, so a replay sees exactly the same durations.
    Event {
        t_ns: u64,
        event: Event,
    },
    /// The snapshot after `n` events.
    Checkpoint {
        n: u64,
        snapshot: StateSnapshot,
    },
}

/// Writes a log, one flushed line per call. Errors are the caller's to
/// handle; a recorder that failed once should be dropped.
#[derive(Debug)]
pub struct Recorder<W: Write> {
    out: W,
    start: Instant,
    events: u64,
    checkpointed: u64,
}

impl<W: Write> Recorder<W> {
    /// Writes the header for `state`, which no event may have reached yet.
    /// Event times count from `start`.
    ///
    /// # Errors
    ///
    /// When writing or flushing `out` fails.
    pub fn new(out: W, start: Instant, state: &State) -> io::Result<Self> {
        let mut recorder = Self {
            out,
            start,
            events: 0,
            checkpointed: 0,
        };
        recorder.write(&LogLine::Header(Header {
            v: VERSION,
            locus: env!("CARGO_PKG_VERSION").to_owned(),
            wm: state.config.clone(),
            border_width: state.config.border_width,
            rules: state.rules.rules().to_vec(),
        }))?;
        Ok(recorder)
    }

    /// Records `event`, about to be handled at `now`. Call before
    /// [`State::handle`], so the event is on disk if handling panics.
    ///
    /// # Errors
    ///
    /// When writing or flushing fails.
    pub fn event(&mut self, now: Instant, event: &Event) -> io::Result<()> {
        let t_ns =
            u64::try_from(now.saturating_duration_since(self.start).as_nanos()).unwrap_or(u64::MAX);
        self.write_event(t_ns, event)?;
        self.events += 1;
        Ok(())
    }

    /// After [`State::handle`]: writes a checkpoint of `state` when the
    /// last event was a [`CHECKPOINT_EVERY`]th one.
    ///
    /// # Errors
    ///
    /// When writing or flushing fails.
    pub fn handled(&mut self, state: &State) -> io::Result<()> {
        if self.events.is_multiple_of(CHECKPOINT_EVERY) && self.events != self.checkpointed {
            self.checkpoint(state)?;
        }
        Ok(())
    }

    /// The final checkpoint, unless the last event already has one; returns
    /// the writer.
    ///
    /// # Errors
    ///
    /// When writing or flushing fails.
    pub fn finish(mut self, state: &State) -> io::Result<W> {
        if self.events != self.checkpointed {
            self.checkpoint(state)?;
        }
        Ok(self.out)
    }

    /// Events recorded so far.
    #[must_use]
    pub fn events(&self) -> u64 {
        self.events
    }

    fn checkpoint(&mut self, state: &State) -> io::Result<()> {
        self.checkpointed = self.events;
        self.write(&LogLine::Checkpoint {
            n: self.events,
            snapshot: state.snapshot(),
        })
    }

    fn write_event(&mut self, t_ns: u64, event: &Event) -> io::Result<()> {
        #[derive(Serialize)]
        #[serde(tag = "type", rename = "event")]
        struct Borrowed<'a> {
            t_ns: u64,
            event: &'a Event,
        }
        self.write(&Borrowed { t_ns, event })
    }

    fn write(&mut self, line: &impl Serialize) -> io::Result<()> {
        write_line(&mut self.out, line)?;
        self.out.flush()
    }
}

/// Why a log did not replay. [`ReplayError::code`] is stable.
#[derive(Debug)]
pub enum ReplayError {
    /// The header is missing or names a version this build cannot read.
    Version { found: Option<u64> },
    /// `line` (from 1) is not a log line, could not be read, or is a
    /// checkpoint in the wrong place.
    Parse { line: u64, message: String },
    /// The header's rules no longer compile.
    Rules(String),
    /// The replayed state differs from checkpoint `n`.
    Diverged {
        n: u64,
        expected: Box<StateSnapshot>,
        actual: Box<StateSnapshot>,
    },
    /// The state broke an invariant after event `n`.
    Invariant { n: u64, violation: String },
}

impl ReplayError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Version { .. } => "log_version",
            Self::Parse { .. } => "log_parse",
            Self::Rules(_) => "log_rules",
            Self::Diverged { .. } => "diverged",
            Self::Invariant { .. } => "invariant",
        }
    }
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version { found: Some(v) } => {
                write!(
                    f,
                    "log version {v} is not supported (this build reads {VERSION})"
                )
            }
            Self::Version { found: None } => write!(f, "the first line is not a log header"),
            Self::Parse { line, message } => write!(f, "line {line}: {message}"),
            Self::Rules(message) => write!(f, "the log's rules do not compile: {message}"),
            Self::Diverged {
                n,
                expected,
                actual,
            } => write!(
                f,
                "replay diverged at checkpoint {n} (- recorded, + replayed):\n{}",
                snapshot_diff(expected, actual)
            ),
            Self::Invariant { n, violation } => {
                write!(f, "invariant violated after event {n}: {violation}")
            }
        }
    }
}

impl std::error::Error for ReplayError {}

/// A parsed log.
#[derive(Clone, Debug)]
pub struct Log {
    pub header: Header,
    /// Events and checkpoints, in order.
    pub lines: Vec<LogLine>,
    /// The line number of each of `lines`.
    numbers: Vec<u64>,
    /// The last line was cut short and left out.
    pub truncated: bool,
}

impl Log {
    /// Reads every line of `reader`; blank lines are skipped.
    ///
    /// # Errors
    ///
    /// [`ReplayError::Version`] or [`ReplayError::Parse`].
    pub fn parse(mut reader: impl BufRead) -> Result<Self, ReplayError> {
        let mut header = None;
        let mut lines = Vec::new();
        let mut numbers = Vec::new();
        let mut truncated = false;
        let mut buf = Vec::new();
        let mut line = 0;
        loop {
            buf.clear();
            line += 1;
            let read = reader
                .read_until(b'\n', &mut buf)
                .map_err(|err| ReplayError::Parse {
                    line,
                    message: err.to_string(),
                })?;
            if read == 0 {
                break;
            }
            let complete = buf.pop_if(|b| *b == b'\n').is_some();
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            if header.is_none() {
                header = Some(parse_header(&buf)?);
                continue;
            }
            match serde_json::from_slice::<LogLine>(&buf) {
                Ok(LogLine::Header(_)) => {
                    return Err(ReplayError::Parse {
                        line,
                        message: "a second header".into(),
                    });
                }
                Ok(entry) => {
                    lines.push(entry);
                    numbers.push(line);
                }
                Err(_) if !complete => truncated = true,
                Err(err) => {
                    return Err(ReplayError::Parse {
                        line,
                        message: err.to_string(),
                    });
                }
            }
        }
        let header = header.ok_or(ReplayError::Version { found: None })?;
        Ok(Self {
            header,
            lines,
            numbers,
            truncated,
        })
    }

    /// The state the recorded session started from.
    ///
    /// # Errors
    ///
    /// [`ReplayError::Rules`].
    pub fn state(&self) -> Result<State, ReplayError> {
        let rules = RuleSet::compile(self.header.rules.clone())
            .map_err(|err| ReplayError::Rules(err.to_string()))?;
        let config = WmConfig {
            border_width: self.header.border_width,
            ..self.header.wm.clone()
        };
        Ok(State::new(&config, rules))
    }

    /// The events with their times since recording started, in order.
    pub fn events(&self) -> impl Iterator<Item = (Duration, &Event)> {
        self.lines.iter().filter_map(|line| match line {
            LogLine::Event { t_ns, event } => Some((Duration::from_nanos(*t_ns), event)),
            LogLine::Header(_) | LogLine::Checkpoint { .. } => None,
        })
    }

    /// Applies every event to a fresh state, checking invariants after each
    /// and the state at every checkpoint.
    ///
    /// # Errors
    ///
    /// The first [`ReplayError`].
    pub fn replay(&self) -> Result<Replay, ReplayError> {
        let mut state = self.state()?;
        let clock = ManualClock::new();
        let mut events = 0;
        let mut checkpoints = 0;
        let mut effects: BTreeMap<&'static str, u64> = BTreeMap::new();
        for (entry, &line) in self.lines.iter().zip(&self.numbers) {
            match entry {
                LogLine::Event { t_ns, event } => {
                    clock.set(Duration::from_nanos(*t_ns));
                    for effect in state.handle(event.clone(), &clock) {
                        *effects.entry(effect.kind()).or_default() += 1;
                    }
                    events += 1;
                    invariants::check(&state).map_err(|violation| ReplayError::Invariant {
                        n: events,
                        violation,
                    })?;
                }
                LogLine::Checkpoint { n, snapshot } => {
                    if *n != events {
                        return Err(ReplayError::Parse {
                            line,
                            message: format!("checkpoint {n} after {events} events"),
                        });
                    }
                    let actual = state.snapshot();
                    if actual != *snapshot {
                        return Err(ReplayError::Diverged {
                            n: *n,
                            expected: Box::new(snapshot.clone()),
                            actual: Box::new(actual),
                        });
                    }
                    checkpoints += 1;
                }
                LogLine::Header(_) => {}
            }
        }
        Ok(Replay {
            events,
            checkpoints,
            effects,
            truncated: self.truncated,
            state,
        })
    }

    /// Writes this log with every window title replaced by `title-N`, `N`
    /// numbering windows in the order they first appear; app ids stay. A
    /// truncated last line is left out. Rules matching on titles may then
    /// place windows differently, which a replay of the copy reports at its
    /// checkpoints.
    ///
    /// # Errors
    ///
    /// When writing `out` fails.
    pub fn redact(&self, mut out: impl Write) -> io::Result<()> {
        let mut names: HashMap<WindowId, String> = HashMap::new();
        let mut name = |id: WindowId| {
            let next = names.len() + 1;
            names
                .entry(id)
                .or_insert_with(|| format!("title-{next}"))
                .clone()
        };
        let mut rename = |title: &mut Option<String>, id: WindowId| {
            if title.is_some() {
                *title = Some(name(id));
            }
        };
        write_line(&mut out, &LogLine::Header(self.header.clone()))?;
        for line in &self.lines {
            let mut line = line.clone();
            match &mut line {
                LogLine::Event {
                    event:
                        Event::WindowPending { id, props }
                        | Event::WindowMapped { id, props }
                        | Event::WindowPropsChanged { id, props },
                    ..
                } => rename(&mut props.title, *id),
                LogLine::Checkpoint { snapshot, .. } => {
                    for column in snapshot.workspaces.iter_mut().flat_map(|w| &mut w.columns) {
                        rename(&mut column.title, column.window);
                    }
                    for overlay in &mut snapshot.overlays {
                        rename(&mut overlay.title, overlay.window);
                    }
                    for pad in &mut snapshot.scratchpads {
                        if let Some(window) = pad.window {
                            rename(&mut pad.title, window);
                        }
                    }
                }
                LogLine::Event { .. } | LogLine::Header(_) => {}
            }
            write_line(&mut out, &line)?;
        }
        out.flush()
    }
}

/// What a successful replay did.
#[derive(Debug)]
pub struct Replay {
    pub events: u64,
    /// Checkpoints that matched.
    pub checkpoints: u64,
    /// Effects returned, by [`Effect::kind`](crate::Effect::kind).
    pub effects: BTreeMap<&'static str, u64>,
    pub truncated: bool,
    pub state: State,
}

/// Parses and replays the log in `reader`.
///
/// # Errors
///
/// The first [`ReplayError`].
pub fn replay(reader: impl BufRead) -> Result<Replay, ReplayError> {
    Log::parse(reader)?.replay()
}

fn write_line(out: &mut impl Write, line: &impl Serialize) -> io::Result<()> {
    let mut json = serde_json::to_vec(line).map_err(io::Error::other)?;
    json.push(b'\n');
    out.write_all(&json)
}

fn parse_header(text: &[u8]) -> Result<Header, ReplayError> {
    let value: serde_json::Value =
        serde_json::from_slice(text).map_err(|_| ReplayError::Version { found: None })?;
    if value.get("type").and_then(serde_json::Value::as_str) != Some("header") {
        return Err(ReplayError::Version { found: None });
    }
    let v = value.get("v").and_then(serde_json::Value::as_u64);
    if v != Some(u64::from(VERSION)) {
        return Err(ReplayError::Version { found: v });
    }
    match serde_json::from_value::<LogLine>(value) {
        Ok(LogLine::Header(header)) => Ok(header),
        Ok(_) => Err(ReplayError::Version { found: None }),
        Err(err) => Err(ReplayError::Parse {
            line: 1,
            message: err.to_string(),
        }),
    }
}

/// The lines of two snapshots' pretty JSON that differ, with two lines
/// of context.
#[must_use]
pub fn snapshot_diff(expected: &StateSnapshot, actual: &StateSnapshot) -> String {
    let pretty = |s: &StateSnapshot| serde_json::to_string_pretty(s).unwrap_or_default();
    text_diff(&pretty(expected), &pretty(actual))
}

fn text_diff(old: &str, new: &str) -> String {
    let ops = diff_lines(
        &old.lines().collect::<Vec<_>>(),
        &new.lines().collect::<Vec<_>>(),
    );
    let keep: Vec<bool> = (0..ops.len())
        .map(|i| {
            let lo = i.saturating_sub(2);
            let hi = (i + 3).min(ops.len());
            ops[lo..hi].iter().any(|op| !matches!(op, Op::Same(_)))
        })
        .collect();
    let mut out = String::new();
    let mut skipped = false;
    for (op, keep) in ops.iter().zip(keep) {
        if !keep {
            skipped = true;
            continue;
        }
        if skipped {
            out.push_str("  ...\n");
            skipped = false;
        }
        let _ = match op {
            Op::Same(line) => writeln!(out, "  {line}"),
            Op::Removed(line) => writeln!(out, "- {line}"),
            Op::Added(line) => writeln!(out, "+ {line}"),
        };
    }
    out
}

enum Op<'a> {
    Same(&'a str),
    Removed(&'a str),
    Added(&'a str),
}

fn diff_lines<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Op<'a>> {
    let mut lcs = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            lcs[i][j] = if old[i] == new[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut ops = Vec::new();
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            ops.push(Op::Same(old[i]));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] == lcs[i][j] {
            ops.push(Op::Removed(old[i]));
            i += 1;
        } else {
            ops.push(Op::Added(new[j]));
            j += 1;
        }
    }
    ops.extend(old[i..].iter().map(|line| Op::Removed(line)));
    ops.extend(new[j..].iter().map(|line| Op::Added(line)));
    ops
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use std::num::{NonZeroU32, NonZeroU64};

    use locus_core::{Action, Clock, OutputId, OutputName, Point, Rect, Scale, Size, WindowProps};

    use super::*;

    fn window(n: u64) -> WindowId {
        WindowId::from_raw(NonZeroU64::new(n).unwrap())
    }

    fn session() -> Vec<Event> {
        let output = OutputId::from_raw(NonZeroU32::MIN);
        let mut events = vec![Event::OutputAdded {
            id: output,
            name: OutputName::new("DP-1").unwrap(),
            area: Rect::new(Point::origin(), Size::new(1920.0, 1080.0)),
            bounds: None,
            scale: Scale::new(1.0),
        }];
        for n in 1..=3 {
            events.push(Event::WindowMapped {
                id: window(n),
                props: WindowProps::toplevel("foot").with_title(format!("shell {n}")),
            });
        }
        events.push(Event::WindowPropsChanged {
            id: window(2),
            props: WindowProps::toplevel("foot").with_title("vim"),
        });
        events.push(Event::Action(Action::FocusPrev));
        events.push(Event::WindowUnmapped(window(1)));
        events.push(Event::Tick);
        events
    }

    /// Records `events` 7 ms apart.
    fn record(events: &[Event]) -> Vec<u8> {
        let config = WmConfig {
            border_width: 2.0,
            ..WmConfig::default()
        };
        let mut state = State::new(&config, RuleSet::default());
        let clock = ManualClock::new();
        let mut recorder = Recorder::new(Vec::new(), clock.now(), &state).unwrap();
        for event in events {
            clock.advance(Duration::from_millis(7));
            recorder.event(clock.now(), event).unwrap();
            state.handle(event.clone(), &clock);
            recorder.handled(&state).unwrap();
        }
        recorder.finish(&state).unwrap()
    }

    fn lines(log: &[u8]) -> Vec<String> {
        String::from_utf8(log.to_vec())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn join(lines: &[String]) -> Vec<u8> {
        let mut out = lines.join("\n").into_bytes();
        out.push(b'\n');
        out
    }

    #[test]
    fn a_recorded_session_replays_with_its_checkpoints() {
        let log = record(&session());
        let parsed = Log::parse(log.as_slice()).unwrap();
        assert_eq!(parsed.header.v, VERSION);
        assert!((parsed.header.border_width - 2.0).abs() < f64::EPSILON);
        let times: Vec<Duration> = parsed.events().map(|(t, _)| t).collect();
        assert_eq!(times[0], Duration::from_millis(7));
        assert_eq!(times[7], Duration::from_millis(56));
        let replay = parsed.replay().unwrap();
        assert_eq!(replay.events, 8);
        assert_eq!(replay.checkpoints, 1);
        assert!(!replay.truncated);
        assert!(replay.effects["configure"] > 0);
    }

    #[test]
    fn a_checkpoint_follows_every_hundredth_event() {
        let events: Vec<Event> = std::iter::repeat_n(Event::Tick, 250).collect();
        let log = record(&events);
        let checkpoints: Vec<u64> = Log::parse(log.as_slice())
            .unwrap()
            .lines
            .iter()
            .filter_map(|line| match line {
                LogLine::Checkpoint { n, .. } => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(checkpoints, [100, 200, 250]);
        assert_eq!(replay(log.as_slice()).unwrap().checkpoints, 3);
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let mut log = lines(&record(&session()));
        log[0] = log[0].replace("\"v\":1", "\"v\":7");
        let err = replay(join(&log).as_slice()).unwrap_err();
        assert_eq!(err.code(), "log_version");
        assert!(err.to_string().contains("version 7"), "{err}");
        let err = replay(&b"{\"type\":\"event\"}\n"[..]).unwrap_err();
        assert_eq!(err.code(), "log_version");
    }

    #[test]
    fn a_cut_last_line_is_ignored_and_a_bad_middle_line_is_not() {
        let log = record(&session());
        let cut = &log[..log.len() - 10];
        let replay_cut = replay(cut).unwrap();
        assert!(replay_cut.truncated);
        assert_eq!(replay_cut.events, 8);
        assert_eq!(replay_cut.checkpoints, 0);

        let mut bad = lines(&log);
        bad[3] = "{\"type\":\"event\",\"t_ns\":".into();
        let err = replay(join(&bad).as_slice()).unwrap_err();
        assert_eq!(err.code(), "log_parse");
        assert!(err.to_string().starts_with("line 4:"), "{err}");
    }

    #[test]
    fn a_tampered_checkpoint_diverges() {
        let mut log = lines(&record(&session()));
        let last = log.len() - 1;
        log[last] = log[last].replace("\"vim\"", "\"emacs\"");
        let err = replay(join(&log).as_slice()).unwrap_err();
        assert_eq!(err.code(), "diverged");
        let message = err.to_string();
        assert!(message.contains("checkpoint 8"), "{message}");
        let changed: Vec<&str> = message
            .lines()
            .filter(|l| l.starts_with(['-', '+']))
            .map(str::trim)
            .collect();
        assert_eq!(
            changed,
            [
                "-           \"title\": \"emacs\"",
                "+           \"title\": \"vim\""
            ],
            "{message}"
        );
    }

    #[test]
    fn rules_that_no_longer_compile_are_reported() {
        let broken = Rule::new(
            locus_rules::RuleName::new("broken").unwrap(),
            locus_rules::Matcher::app_id(locus_rules::Pattern::regex("(")),
            locus_rules::RuleEffects {
                focus: Some(true),
                ..locus_rules::RuleEffects::default()
            },
        );
        let mut log = lines(&record(&session()));
        let mut header: serde_json::Value = serde_json::from_str(&log[0]).unwrap();
        header["rules"] = serde_json::json!([broken]);
        log[0] = header.to_string();
        let err = replay(join(&log).as_slice()).unwrap_err();
        assert_eq!(err.code(), "log_rules", "{err}");
    }

    #[test]
    fn redaction_is_stable_per_window_and_keeps_app_ids() {
        let log = Log::parse(record(&session()).as_slice()).unwrap();
        let mut out = Vec::new();
        log.redact(&mut out).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(!text.contains("shell"), "{text}");
        assert!(!text.contains("vim"), "{text}");
        assert!(text.contains("\"foot\""));
        let redacted = Log::parse(out.as_slice()).unwrap();
        let titles: Vec<(WindowId, Option<String>)> = redacted
            .events()
            .filter_map(|(_, event)| match event {
                Event::WindowMapped { id, props } | Event::WindowPropsChanged { id, props } => {
                    Some((*id, props.title.clone()))
                }
                _ => None,
            })
            .collect();
        let title = |s: &str| Some(s.to_owned());
        assert_eq!(
            titles,
            [
                (window(1), title("title-1")),
                (window(2), title("title-2")),
                (window(3), title("title-3")),
                (window(2), title("title-2")),
            ]
        );
        let replayed = redacted.replay().unwrap();
        assert_eq!(replayed.checkpoints, 1);
    }

    #[test]
    fn recorder_counts_events() {
        let state = State::new(&WmConfig::default(), RuleSet::default());
        let clock = ManualClock::new();
        let mut recorder = Recorder::new(Vec::new(), clock.now(), &state).unwrap();
        for expected in 1..=3 {
            recorder.event(clock.now(), &Event::Tick).unwrap();
            assert_eq!(recorder.events(), expected);
        }
    }

    #[test]
    fn replay_starts_with_the_recorded_border_width() {
        let log = Log::parse(record(&[]).as_slice()).unwrap();
        let state = log.state().unwrap();
        assert!((state.config.border_width - 2.0).abs() < f64::EPSILON);
    }

    fn ops(old: &[&str], new: &[&str]) -> Vec<String> {
        diff_lines(old, new)
            .iter()
            .map(|op| match op {
                Op::Same(l) => format!("  {l}"),
                Op::Removed(l) => format!("- {l}"),
                Op::Added(l) => format!("+ {l}"),
            })
            .collect()
    }

    #[test]
    fn diff_lines_is_minimal() {
        assert_eq!(
            ops(&["a", "b", "c"], &["a", "x", "c"]),
            ["  a", "- b", "+ x", "  c"]
        );
        assert_eq!(
            ops(&["a", "b", "c", "d"], &["z", "b", "c", "d"]),
            ["- a", "+ z", "  b", "  c", "  d"]
        );
        assert_eq!(
            ops(&["a", "b", "c"], &["a", "b", "q"]),
            ["  a", "  b", "- c", "+ q"]
        );
        assert_eq!(
            ops(&["a", "b", "c", "d", "e"], &["b", "c", "x", "d", "e", "f"]),
            ["- a", "  b", "  c", "+ x", "  d", "  e", "+ f"]
        );
        assert_eq!(
            ops(&["x", "a", "b", "c"], &["a", "b", "c", "x"]),
            ["- x", "  a", "  b", "  c", "+ x"]
        );
        assert_eq!(
            ops(&["a", "b", "c", "x"], &["x", "a", "b", "c"]),
            ["+ x", "  a", "  b", "  c", "- x"]
        );
        assert_eq!(ops(&["a", "b"], &[]), ["- a", "- b"]);
        assert_eq!(ops(&[], &["a"]), ["+ a"]);
        assert_eq!(ops(&["a"], &["a", "b", "c"]), ["  a", "+ b", "+ c"]);
        assert_eq!(ops(&["a", "b", "c"], &["c"]), ["- a", "- b", "  c"]);
        assert_eq!(ops(&["a", "a"], &["b", "a", "a"]), ["+ b", "  a", "  a"]);
        assert_eq!(ops(&["a", "a"], &["b", "a"]), ["- a", "+ b", "  a"]);
        assert_eq!(
            ops(&["a", "b", "a"], &["c", "a"]),
            ["- a", "- b", "+ c", "  a"]
        );
    }

    #[test]
    fn text_diff_keeps_two_lines_of_context_and_marks_cuts() {
        let old: Vec<String> = (1..=10).map(|n| format!("l{n}")).collect();
        let mut new = old.clone();
        new[0] = "x1".into();
        new[9] = "x10".into();
        let diff = text_diff(&old.join("\n"), &new.join("\n"));
        assert_eq!(
            diff,
            "- l1\n+ x1\n  l2\n  l3\n  ...\n  l8\n  l9\n- l10\n+ x10\n"
        );
        let mut middle = old.clone();
        middle[4] = "x5".into();
        let diff = text_diff(&old.join("\n"), &middle.join("\n"));
        assert_eq!(diff, "  ...\n  l3\n  l4\n- l5\n+ x5\n  l6\n  l7\n");
    }

    #[test]
    fn snapshot_diff_shows_only_changed_lines_with_context() {
        let a = record(&session());
        let log = Log::parse(a.as_slice()).unwrap();
        let snapshot = log.replay().unwrap().state.snapshot();
        let mut other = snapshot.clone();
        other.focused_window = None;
        let diff = snapshot_diff(&snapshot, &other);
        assert_eq!(
            diff.lines().filter(|l| l.starts_with(['-', '+'])).count(),
            2,
            "{diff}"
        );
        assert!(diff.contains("  ..."), "{diff}");
    }
}
