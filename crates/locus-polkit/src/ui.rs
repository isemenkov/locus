//! The agent's side of the shared prompt overlay: polkit requests and
//! helper lines go through the [`Agent`] state machine, whose shown
//! request becomes the card.
//!
//! One calloop loop runs Wayland, the agent's events from the D-Bus
//! thread, helper lines from each helper's reader thread and the IPC
//! connection.

use std::collections::{BTreeMap, HashMap};

use calloop::LoopHandle;
use calloop::channel::{Channel, Event as ChannelEvent, Sender};
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Controller, Field, Key, Overlay, Role, Settings, Theme};
use tracing::{debug, warn};

use crate::agent::{AgentEvent, Reply};
use crate::helper::{self, Helper, HelperLine, HelperPaths};
use crate::session::{Agent, Effect, Event, RequestId, Stage};
use crate::{PolkitError, PolkitHandoff};

/// The layer namespace the compositor recognises the prompt by.
pub const NAMESPACE: &str = "locus-polkit";

pub const HINTS: &str = "Enter: authenticate \u{b7} Esc: cancel";

/// What a helper's reader thread reports.
#[derive(Debug)]
enum HelperEvent {
    Line(u64, HelperLine),
    Closed(u64),
}

struct App {
    agent: Agent,
    replies: HashMap<RequestId, Reply>,
    next_id: RequestId,
    /// The request `command` was read for.
    command_of: Option<RequestId>,
    command: Option<String>,
    helper: Option<Helper>,
    helper_paths: HelperPaths,
    helper_events: Sender<HelperEvent>,
}

/// Runs until the compositor goes away or polkit restarts.
///
/// # Errors
///
/// [`PolkitError::Wayland`] without a compositor, layer shell or shm;
/// [`PolkitError::AuthorityGone`] when polkit restarted.
pub fn run(
    handoff: &PolkitHandoff,
    agent_events: Channel<AgentEvent>,
    helper_paths: HelperPaths,
    text: Text,
) -> Result<(), PolkitError> {
    let settings = Settings {
        namespace: NAMESPACE,
        role: Role::Overlay,
        theme: Theme::new(&handoff.style()),
        text,
        lock: false,
        backdrop: None,
    };
    let (helper_events, helper_channel) = calloop::channel::channel();
    let app = App {
        agent: Agent::new(),
        replies: HashMap::new(),
        next_id: 1,
        command_of: None,
        command: None,
        helper: None,
        helper_paths,
        helper_events,
    };
    locus_prompt::run(
        settings,
        app,
        |handle: &LoopHandle<'static, Overlay<App>>| {
            handle
                .insert_source(agent_events, |event, (), ui: &mut Overlay<App>| {
                    if let ChannelEvent::Msg(event) = event {
                        agent_event(ui, event);
                    }
                })
                .map_err(|err| PolkitError::Wayland(err.error.to_string()))?;
            handle
                .insert_source(helper_channel, |event, (), ui: &mut Overlay<App>| {
                    if let ChannelEvent::Msg(event) = event {
                        let event = match event {
                            HelperEvent::Line(attempt, line) => Event::Helper(attempt, line),
                            HelperEvent::Closed(attempt) => Event::HelperClosed(attempt),
                        };
                        session(ui, event);
                    }
                })
                .map_err(|err| PolkitError::Wayland(err.error.to_string()))?;
            Ok(())
        },
    )
}

impl Controller for App {
    type Error = PolkitError;

    fn shown(&self) -> Option<u64> {
        self.agent.shown().map(|s| s.id)
    }

    fn card(&self) -> Option<Card> {
        let shown = self.agent.shown()?;
        let prompt = match &shown.stage {
            Stage::Prompt { text, .. } => text.trim_end().to_owned(),
            Stage::Starting | Stage::Checking | Stage::Stopped => "Password:".to_owned(),
        };
        let users = shown.request.users.len();
        let user = &shown.user().name;
        let identity = if users > 1 {
            format!("Authenticate as {user}  (Tab: {users} users)")
        } else {
            format!("Authenticate as {user}")
        };
        let mut details = vec![shown.request.action_id.clone()];
        details.extend(self.command.clone());
        Some(Card {
            title: shown.request.message.clone(),
            details,
            identity: Some(identity),
            fields: vec![Field::new(prompt)],
            busy: !matches!(shown.stage, Stage::Prompt { .. }),
            hints: HINTS.to_owned(),
            info: shown.info.clone(),
            error: shown.error.clone(),
            ..Card::default()
        })
    }

    fn key(ui: &mut Overlay<Self>, key: Key) {
        session(ui, Event::Key(key));
    }
}

fn agent_event(ui: &mut Overlay<App>, event: AgentEvent) {
    match event {
        AgentEvent::Begin { request, reply } => {
            let app = &mut ui.controller;
            let id = app.next_id;
            app.next_id += 1;
            debug!(id, action = request.action_id, "authentication requested");
            app.replies.insert(id, reply);
            session(ui, Event::Begin(id, request));
        }
        AgentEvent::Cancel { cookie } => session(ui, Event::Cancel(cookie)),
        AgentEvent::Gone => ui.exit(PolkitError::AuthorityGone),
    }
}

fn session(ui: &mut Overlay<App>, event: Event) {
    let effects = ui.controller.agent.handle(event);
    for effect in effects {
        apply(ui, effect);
    }
    let app = &mut ui.controller;
    let shown = app.agent.shown().map(|s| s.id);
    if shown != app.command_of {
        app.command_of = shown;
        app.command = app.agent.shown().and_then(|s| {
            command_line(&s.request.details, |pid| {
                std::fs::read(format!("/proc/{pid}/cmdline")).ok()
            })
        });
    }
    ui.changed();
}

fn apply(ui: &mut Overlay<App>, effect: Effect) {
    match effect {
        Effect::StartHelper {
            attempt,
            user,
            cookie,
        } => {
            let app = &mut ui.controller;
            app.helper = None;
            let events = app.helper_events.clone();
            match Helper::open(&app.helper_paths, &user, &cookie) {
                Ok((helper, reader)) => {
                    app.helper = Some(helper);
                    let spawned = std::thread::Builder::new()
                        .name("locus-polkit-helper".into())
                        .spawn(move || {
                            helper::read_lines(reader, |line| {
                                events.send(HelperEvent::Line(attempt, line)).is_ok()
                            });
                            let _ = events.send(HelperEvent::Closed(attempt));
                        });
                    if let Err(err) = spawned {
                        warn!(%err, "reading the polkit helper");
                        ui.controller.helper = None;
                        session(ui, Event::HelperFailed(attempt));
                    }
                }
                Err(err) => {
                    warn!(%err, "the polkit helper could not be started");
                    session(ui, Event::HelperFailed(attempt));
                }
            }
        }
        Effect::StopHelper => ui.controller.helper = None,
        Effect::Respond(secret) => match &mut ui.controller.helper {
            Some(helper) => {
                if let Err(err) = helper.respond(secret) {
                    debug!(%err, "answering the polkit helper");
                }
            }
            None => drop(secret),
        },
        Effect::Finish(id, outcome) => {
            debug!(id, ?outcome, "authentication finished");
            if let Some(reply) = ui.controller.replies.remove(&id) {
                reply.send(outcome);
            }
        }
        Effect::Pulse => ui.pulse(),
        Effect::Shake => ui.shake(),
    }
}

/// The command a request is for: polkit's `command_line` detail (set by
/// `pkexec`), else the command line of `polkit.subject-pid`.
#[must_use]
pub fn command_line(
    details: &BTreeMap<String, String>,
    read_cmdline: impl Fn(u32) -> Option<Vec<u8>>,
) -> Option<String> {
    if let Some(command) = details.get("command_line").filter(|c| !c.is_empty()) {
        return Some(command.clone());
    }
    let pid = details.get("polkit.subject-pid")?.parse().ok()?;
    let raw = read_cmdline(pid)?;
    let words: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|w| !w.is_empty())
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::command_line;

    #[test]
    fn command_line_prefers_pkexec_then_the_subject() {
        let mut details = BTreeMap::new();
        details.insert("polkit.subject-pid".to_owned(), "42".to_owned());
        let read = |pid| (pid == 42).then(|| b"systemctl\0restart\0sshd\0".to_vec());
        assert_eq!(
            command_line(&details, read).as_deref(),
            Some("systemctl restart sshd")
        );
        details.insert("command_line".to_owned(), "/usr/bin/true".to_owned());
        assert_eq!(
            command_line(&details, read).as_deref(),
            Some("/usr/bin/true")
        );
        assert_eq!(command_line(&BTreeMap::new(), read), None);
    }
}
