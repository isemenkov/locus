//! The lock screen's side of the shared prompt: the check's replies, keys
//! and the compositor's answer go through the [`Unlock`] state machine,
//! which becomes the field; the clock ticks beside it.

use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use calloop::channel::{Event as ChannelEvent, Sender};
use calloop::timer::{TimeoutAction, Timer};
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Controller, Field, Key, LockView, Logo, Overlay, Role, Settings, Theme};
use tracing::{info, warn};

use crate::check::{Check, FromCheck};
use crate::clock::Face;
use crate::unlock::{Effect, Event, Stage, Unlock};
use crate::{LockError, LockHandoff};

pub const NAMESPACE: &str = "locus-lock";

const LOGO: &[u8] = include_bytes!("../../../assets/locus_logo.png");
const TICK: Duration = Duration::from_secs(1);
/// How long an answer may take before the user can end the check.
const SLOW: Duration = Duration::from_secs(10);

struct App {
    unlock: Unlock,
    command: Command,
    check: Option<Check>,
    events: Sender<(u64, FromCheck)>,
    logo: Option<Rc<Logo>>,
    face: Face,
}

/// Locks the session once `check`, the password check to run, is ready,
/// and runs until the user unlocked it or the compositor goes away.
///
/// # Errors
///
/// [`LockError::NoCheck`] when the check does not start and
/// [`LockError::Refused`] when another locker holds the lock, both without
/// locking; [`LockError::Wayland`] without a compositor, session lock or
/// shm.
pub fn run(handoff: &LockHandoff, check: Command, text: Text) -> Result<(), LockError> {
    let settings = Settings {
        namespace: NAMESPACE,
        role: Role::SessionLock,
        theme: Theme::new(&handoff.style),
        text,
        lock: false,
        backdrop: Some(handoff.backdrop),
    };
    let logo = Logo::from_png(LOGO).map(Rc::new);
    if logo.is_none() {
        warn!("the logo could not be decoded");
    }
    let (events, channel) = calloop::channel::channel();
    let mut app = App {
        unlock: Unlock::new(),
        command: check,
        check: None,
        events,
        logo,
        face: Face::now(),
    };
    app.spawn();
    locus_prompt::run(settings, app, |handle| {
        let failed = |err: calloop::Error| LockError::Wayland(err.to_string());
        handle
            .insert_source(channel, |event, (), ui: &mut Overlay<App>| {
                if let ChannelEvent::Msg((process, event)) = event {
                    advance(ui, Event::Check(process, event));
                }
            })
            .map_err(|err| failed(err.error))?;
        handle
            .insert_source(
                Timer::from_duration(TICK),
                |_, (), ui: &mut Overlay<App>| {
                    let face = Face::now();
                    if face != ui.controller.face {
                        ui.controller.face = face;
                        ui.changed_everywhere();
                    }
                    TimeoutAction::ToDuration(TICK)
                },
            )
            .map_err(|err| failed(err.error))?;
        Ok(())
    })
}

impl App {
    /// Starts the check process the state machine waits for.
    fn spawn(&mut self) {
        let process = self.unlock.process();
        let events = self.events.clone();
        let report = move |event| events.send((process, event)).is_ok();
        match Check::spawn(&mut self.command, report) {
            Ok(check) => self.check = Some(check),
            Err(err) => {
                warn!(%err, "the password check could not be started");
                let _ = self.events.send((process, FromCheck::Closed));
            }
        }
    }
}

impl Controller for App {
    type Error = LockError;

    fn shown(&self) -> Option<u64> {
        self.unlock.ready().then_some(0)
    }

    fn card(&self) -> Option<Card> {
        Some(card(&self.unlock))
    }

    fn lock_view(&self) -> Option<LockView> {
        Some(LockView {
            logo: self.logo.clone(),
            clock: self.face.time.clone(),
            date: self.face.date.clone(),
        })
    }

    fn key(ui: &mut Overlay<Self>, key: Key) {
        advance(ui, Event::Key(key));
    }

    fn lock_answered(ui: &mut Overlay<Self>, granted: bool) {
        if granted {
            info!("locked");
            advance(ui, Event::Locked);
        } else {
            ui.exit(LockError::Refused);
        }
    }
}

/// The field and the lines under it.
#[must_use]
pub fn card(unlock: &Unlock) -> Card {
    let prompt = match unlock.stage() {
        Stage::Prompt(text) => text.trim_end(),
        Stage::Booting | Stage::Starting | Stage::Checking => "Password:",
        Stage::Stopped => "Press Enter to try again",
        Stage::Confirm => "Press Enter to unlock",
        Stage::Accepted | Stage::Unlocked => "Unlocking",
    };
    Card {
        fields: vec![Field::new(prompt)],
        busy: !matches!(
            unlock.stage(),
            Stage::Prompt(_) | Stage::Stopped | Stage::Confirm
        ),
        info: unlock.info().map(str::to_owned),
        error: unlock.error().map(str::to_owned),
        ..Card::default()
    }
}

fn advance(ui: &mut Overlay<App>, event: Event) {
    for effect in ui.controller.unlock.handle(event) {
        match effect {
            Effect::Send(request) => {
                if let Some(check) = &mut ui.controller.check {
                    check.send(&request);
                }
                if ui.controller.unlock.stage() == &Stage::Checking {
                    let answer = ui.controller.unlock.answers();
                    after(ui, SLOW, move |ui| advance(ui, Event::Slow(answer)));
                }
            }
            Effect::Respawn(delay) => {
                ui.controller.check = None;
                let process = ui.controller.unlock.process();
                after(ui, delay, move |ui| {
                    if ui.controller.unlock.process() == process {
                        ui.controller.spawn();
                    }
                });
            }
            Effect::Pulse => ui.pulse(),
            Effect::Shake => ui.shake(),
            Effect::Unlock => {
                info!("unlocked");
                ui.unlock_session();
            }
            Effect::NoCheck => ui.exit(LockError::NoCheck),
        }
    }
    ui.changed();
}

fn after(ui: &mut Overlay<App>, delay: Duration, run: impl FnOnce(&mut Overlay<App>) + 'static) {
    let mut run = Some(run);
    let timer = Timer::from_duration(delay);
    let inserted = ui
        .handle()
        .insert_source(timer, move |_, (), ui: &mut Overlay<App>| {
            if let Some(run) = run.take() {
                run(ui);
            }
            TimeoutAction::Drop
        });
    if let Err(err) = inserted {
        warn!(%err, "lock screen timer");
    }
}
