//! `xdg_activation_v1`. Who may take focus:
//!
//! - a token a client created with the serial of the latest key or button
//!   press it had focus for (a click on a link in a terminal) is fresh;
//! - a token Locus exported to a child it spawned is fresh for 10 s.
//!
//! A fresh token focuses the window through `wm`; any other known token
//! only marks it urgent, so nothing steals the keyboard while typing.
//! Unknown tokens are ignored, and each token works once. A window that has
//! not drawn yet is activated when it does.

use std::time::{Duration, Instant};

use locus_core::Action;
use locus_wm::Event;
use smithay::delegate_xdg_activation;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Serial;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use tracing::debug;

use crate::state::LocusState;

/// How long a token Locus exported to a spawned child stays fresh.
pub(crate) const SPAWN_TOKEN_LIFETIME: Duration = Duration::from_secs(10);

/// Tokens nobody used are forgotten after this long.
const TOKEN_LIFETIME: Duration = Duration::from_secs(60);

/// Kept in a token's user data.
#[derive(Debug)]
struct Issued {
    at: Instant,
    /// Locus made it for a child it spawned.
    spawn: bool,
    /// Created with the latest press by the client that had focus then.
    fresh: bool,
}

/// The latest key or button press and the client focused for it.
#[derive(Clone, Debug)]
pub(crate) struct Press<C = ClientId> {
    pub(crate) serial: Serial,
    pub(crate) client: Option<C>,
}

/// Whether a client token with `serial` from `client` counts as asked for
/// by the user: its serial is the latest press or newer, and `client` had
/// the focus for that press.
pub(crate) fn fresh<C: PartialEq>(
    press: Option<&Press<C>>,
    serial: Option<Serial>,
    client: Option<&C>,
) -> bool {
    match (press, serial, client) {
        (Some(press), Some(serial), Some(client)) => {
            serial >= press.serial && press.client.as_ref() == Some(client)
        }
        _ => false,
    }
}

impl XdgActivationHandler for LocusState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let fresh = fresh(
            self.press.as_ref(),
            data.serial.as_ref().map(|(serial, _)| *serial),
            data.client_id.as_ref(),
        );
        let at = self.clock.now();
        data.user_data.insert_if_missing(|| Issued {
            at,
            spawn: false,
            fresh,
        });
        true
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.activation_state.remove_token(&token);
        let Some(id) = self.windows.id_of(&surface) else {
            debug!(surface = ?surface.id(), "activation of a surface that is no window");
            return;
        };
        let now = self.clock.now();
        let fresh = data.user_data.get::<Issued>().is_some_and(|issued| {
            if issued.spawn {
                now.saturating_duration_since(issued.at) <= SPAWN_TOKEN_LIFETIME
            } else {
                issued.fresh
            }
        });
        debug!(window = %id, fresh, "activation requested");
        if let Some(entry) = self.windows.by_id_mut(id)
            && !entry.has_buffer
        {
            entry.activation = Some(fresh || entry.activation == Some(true));
            return;
        }
        if fresh {
            self.handle(Event::Action(Action::FocusWindow(id)));
        } else {
            self.handle(Event::Urgent(id));
        }
    }
}

delegate_xdg_activation!(LocusState);

impl LocusState {
    /// A token for a child about to be spawned.
    pub(crate) fn spawn_token(&mut self) -> String {
        let at = self.clock.now();
        let (token, data) = self.activation_state.create_external_token(None);
        data.user_data.insert_if_missing(|| Issued {
            at,
            spawn: true,
            fresh: true,
        });
        token.to_string()
    }

    /// Forgets tokens nobody used.
    pub(crate) fn expire_tokens(&mut self) {
        let now = self.clock.now();
        self.activation_state.retain_tokens(|_, data| {
            data.user_data
                .get::<Issued>()
                .is_some_and(|issued| now.saturating_duration_since(issued.at) < TOKEN_LIFETIME)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness() {
        let press = Press {
            serial: Serial::from(10),
            client: Some(1),
        };
        let cases = [
            ("the press itself", Some(&press), Some(10), Some(1), true),
            ("its release", Some(&press), Some(11), Some(1), true),
            ("an older serial", Some(&press), Some(9), Some(1), false),
            ("another client", Some(&press), Some(10), Some(2), false),
            ("no serial", Some(&press), None, Some(1), false),
            ("no press yet", None, Some(10), Some(1), false),
            ("from nobody", Some(&press), Some(10), None, false),
        ];
        for (case, press, serial, client, expected) in cases {
            assert_eq!(
                fresh(press, serial.map(Serial::from), client.as_ref()),
                expected,
                "{case}"
            );
        }
        let unfocused: Press<u32> = Press {
            serial: Serial::from(10),
            client: None,
        };
        assert!(!fresh(Some(&unfocused), Some(Serial::from(10)), Some(&1)));
    }
}
