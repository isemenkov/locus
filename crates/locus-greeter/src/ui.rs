//! The greeter's side of the shared prompt overlay: greetd's replies and
//! keys go through the [`Login`] state machine, which becomes the card.

use std::os::unix::net::UnixStream;
use std::rc::Rc;

use calloop::channel::Event as ChannelEvent;
use locus_prompt::ui::text::Text;
use locus_prompt::{Card, Controller, Field, Key, Logo, Overlay, Role, Settings, Theme};
use tracing::{info, warn};

use crate::greetd::Greetd;
use crate::login::{Effect, Event, Login, Session, Stage};
use crate::users::User;
use crate::{GreeterError, GreeterHandoff};

pub const NAMESPACE: &str = "locus-greeter";

const LOGO: &[u8] = include_bytes!("../../../assets/locus_logo.png");

struct App {
    login: Login,
    greetd: Greetd,
    host: String,
    logo: Option<Rc<Logo>>,
    /// The key that switches the backdrop.
    toggle: String,
}

/// Runs until greetd accepted a login and the compositor was asked to
/// quit, or the compositor goes away.
///
/// # Errors
///
/// [`GreeterError::Wayland`] without a compositor, layer shell or shm;
/// [`GreeterError::GreetdGone`] when greetd closes the connection.
pub fn run(
    handoff: &GreeterHandoff,
    greetd: UnixStream,
    users: Vec<User>,
    session: Session,
    host: String,
    text: Text,
) -> Result<(), GreeterError> {
    let settings = Settings {
        namespace: NAMESPACE,
        role: Role::Overlay,
        theme: Theme::new(&handoff.style),
        text,
        lock: false,
        backdrop: Some(handoff.backdrop),
    };
    let (events, channel) = calloop::channel::channel();
    let greetd = Greetd::start(greetd, move |event| events.send(event).is_ok())
        .map_err(|err| GreeterError::io("starting the greetd thread", err))?;
    let logo = Logo::from_png(LOGO).map(Rc::new);
    if logo.is_none() {
        warn!("the logo could not be decoded");
    }
    let (login, effects) = Login::new(users, session);
    for effect in effects {
        if let Effect::Send(message) = effect {
            greetd.send(message);
        }
    }
    let app = App {
        login,
        greetd,
        host,
        logo,
        toggle: handoff.backdrop.key_name(),
    };
    locus_prompt::run(settings, app, |handle| {
        handle
            .insert_source(channel, |event, (), ui: &mut Overlay<App>| {
                if let ChannelEvent::Msg(event) = event {
                    advance(ui, Event::Greetd(event));
                }
            })
            .map_err(|err| GreeterError::Wayland(err.error.to_string()))?;
        Ok(())
    })
}

impl Controller for App {
    type Error = GreeterError;

    fn shown(&self) -> Option<u64> {
        Some(0)
    }

    fn card(&self) -> Option<Card> {
        let card = card(&self.login, &self.host);
        Some(Card {
            logo: self.logo.clone(),
            hints: format!("{} \u{b7} {}: background", card.hints, self.toggle),
            ..card
        })
    }

    fn key(ui: &mut Overlay<Self>, key: Key) {
        advance(ui, Event::Key(key));
    }
}

/// The card without its logo and the backdrop's hint.
#[must_use]
pub fn card(login: &Login, host: &str) -> Card {
    let prompt = match login.stage() {
        Stage::Prompt(text) => text.trim_end(),
        Stage::Starting | Stage::Checking => "Password:",
        Stage::Stopped => "Press Enter to try again",
        Stage::Ready => "Press Enter to log in",
        Stage::Launching | Stage::Finished => "Starting the session",
    };
    let user = &login.user().name;
    let several = login.users() > 1;
    Card {
        title: host.to_owned(),
        identity: Some(if several {
            format!("Log in as {user}  (Tab: {} users)", login.users())
        } else {
            format!("Log in as {user}")
        }),
        fields: vec![Field::new(prompt)],
        busy: matches!(
            login.stage(),
            Stage::Starting | Stage::Checking | Stage::Launching | Stage::Finished
        ),
        hints: if several {
            "Enter: log in \u{b7} Tab: next user \u{b7} Esc: clear".to_owned()
        } else {
            "Enter: log in \u{b7} Esc: clear".to_owned()
        },
        info: login.info().map(str::to_owned),
        error: login.error().map(str::to_owned),
        ..Card::default()
    }
}

fn advance(ui: &mut Overlay<App>, event: Event) {
    for effect in ui.controller.login.handle(event) {
        match effect {
            Effect::Send(message) => ui.controller.greetd.send(message),
            Effect::Pulse => ui.pulse(),
            Effect::Shake => ui.shake(),
            Effect::Finished => {
                info!("logged in; leaving the screen to the session");
                ui.quit();
            }
            Effect::Lost => ui.exit(GreeterError::GreetdGone),
        }
    }
    ui.changed();
}
