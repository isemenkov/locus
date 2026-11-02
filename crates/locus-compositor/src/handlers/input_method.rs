//! `zwp_text_input_v3`, `zwp_input_method_v2` and `zwp_virtual_keyboard_v1`
//! behind `input.input_method`. Smithay moves text-input focus with the
//! keyboard focus and sends keys to an input method that grabbed the
//! keyboard (bindings run first). Candidate popups hang off the focused
//! surface in the [`PopupManager`]; the frame places them under the text
//! cursor, inside the output. While the session is locked no input method
//! or virtual keyboard input reaches anyone.
//!
//! The manager is wrapped: smithay 0.7.0 sends `unavailable` to the input
//! method already bound instead of the new one, and destroying the ignored
//! new one unregisters the first. Here a second input method gets an inert
//! object that hears `unavailable` and nothing else.

use smithay::desktop::{PopupKind, PopupManager, WindowSurfaceType, layer_map_for_output};
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::{
    self, ZwpVirtualKeyboardV1,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::{
    zwp_input_method_keyboard_grab_v2::{self, ZwpInputMethodKeyboardGrabV2},
    zwp_input_method_manager_v2::{self, ZwpInputMethodManagerV2},
    zwp_input_method_v2::{self, ZwpInputMethodV2},
    zwp_input_popup_surface_v2::{self, ZwpInputPopupSurfaceV2},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::input_method::{
    InputMethodHandler, InputMethodManagerState, InputMethodUserData, PopupSurface,
};
use smithay::wayland::text_input::TextInputSeat;
use smithay::wayland::virtual_keyboard::{VirtualKeyboardManagerState, VirtualKeyboardUserData};
use smithay::delegate_text_input_manager;
use tracing::{debug, warn};

use crate::state::LocusState;

impl InputMethodHandler for LocusState {
    fn new_popup(&mut self, surface: PopupSurface) {
        if let Err(err) = self.popups.track_popup(PopupKind::InputMethod(surface)) {
            warn!(?err, "input method popup not tracked");
        }
        self.schedule_all_frames();
    }

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if let Some(parent) = surface.get_parent().map(|parent| parent.surface.clone())
            && let Err(err) = PopupManager::dismiss_popup(&parent, &PopupKind::InputMethod(surface))
        {
            debug!(?err, "input method popup already gone");
        }
        self.schedule_all_frames();
    }

    fn popup_repositioned(&mut self, _surface: PopupSurface) {
        self.schedule_all_frames();
    }

    /// The parent's geometry inside its surface, as the popup offsets of
    /// the frame and the hit test take it: a window's geometry, a layer
    /// surface's whole size.
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        if let Some(entry) = self.windows.get(parent) {
            return entry.window.geometry();
        }
        self.layer_output(parent)
            .and_then(|index| {
                let map = layer_map_for_output(&self.outputs[index].output);
                let layer = map.layer_for_surface(parent, WindowSurfaceType::TOPLEVEL)?;
                map.layer_geometry(layer)
            })
            .map(|geometry| Rectangle::from_size(geometry.size))
            .unwrap_or_default()
    }
}

delegate_text_input_manager!(LocusState);

smithay::reexports::wayland_server::delegate_global_dispatch!(LocusState: [
    ZwpInputMethodManagerV2: smithay::wayland::input_method::InputMethodManagerGlobalData
] => InputMethodManagerState);
smithay::reexports::wayland_server::delegate_dispatch!(LocusState: [
    ZwpInputMethodKeyboardGrabV2: smithay::wayland::input_method::InputMethodKeyboardUserData<Self>
] => InputMethodManagerState);
smithay::reexports::wayland_server::delegate_dispatch!(LocusState: [
    ZwpInputPopupSurfaceV2: smithay::wayland::input_method::InputMethodPopupSurfaceUserData
] => InputMethodManagerState);

/// Smithay's manager while no input method is bound; afterwards each new
/// one is inert and told it is unavailable.
impl Dispatch<ZwpInputMethodManagerV2, ()> for LocusState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpInputMethodManagerV2,
        request: zwp_input_method_manager_v2::Request,
        data: &(),
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use zwp_input_method_manager_v2::Request;
        let request = match request {
            Request::GetInputMethod { input_method, .. } if state.input_method_client.is_some() => {
                debug!("input method refused: another one is bound");
                data_init.init(input_method, ()).unavailable();
                return;
            }
            Request::GetInputMethod { seat, input_method } => {
                state.input_method_client = Some(client.id());
                Request::GetInputMethod { seat, input_method }
            }
            request => request,
        };
        <InputMethodManagerState as Dispatch<ZwpInputMethodManagerV2, (), Self>>::request(
            state, client, resource, request, data, dhandle, data_init,
        );
    }
}

/// The bound input method: smithay's, and the manager hears when it goes.
impl Dispatch<ZwpInputMethodV2, InputMethodUserData<Self>> for LocusState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        data: &InputMethodUserData<Self>,
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<Self>,
            Self,
        >>::request(state, client, resource, request, data, dhandle, data_init);
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpInputMethodV2,
        data: &InputMethodUserData<Self>,
    ) {
        state.input_method_client = None;
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<Self>,
            Self,
        >>::destroyed(state, client, resource, data);
    }
}

/// An input method refused as unavailable: every request is ignored, as
/// the protocol asks; objects it creates are as inert.
impl Dispatch<ZwpInputMethodV2, ()> for LocusState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        (): &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_input_method_v2::Request::GetInputPopupSurface { id, .. } => {
                data_init.init(id, ());
            }
            zwp_input_method_v2::Request::GrabKeyboard { keyboard } => {
                data_init.init(keyboard, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputPopupSurfaceV2, ()> for LocusState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwpInputPopupSurfaceV2,
        _: zwp_input_popup_surface_v2::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for LocusState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwpInputMethodKeyboardGrabV2,
        _: zwp_input_method_keyboard_grab_v2::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

smithay::reexports::wayland_server::delegate_global_dispatch!(LocusState: [
    smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1:
    smithay::wayland::virtual_keyboard::VirtualKeyboardManagerGlobalData
] => VirtualKeyboardManagerState);
smithay::reexports::wayland_server::delegate_dispatch!(LocusState: [
    smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1: ()
] => VirtualKeyboardManagerState);

/// Smithay's virtual keyboard, except that keys and modifiers sent while
/// the session is locked are dropped: smithay would type them into the
/// lock surface.
impl Dispatch<ZwpVirtualKeyboardV1, VirtualKeyboardUserData<Self>> for LocusState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpVirtualKeyboardV1,
        request: zwp_virtual_keyboard_v1::Request,
        data: &VirtualKeyboardUserData<Self>,
        dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if state.locked()
            && matches!(
                request,
                zwp_virtual_keyboard_v1::Request::Key { .. }
                    | zwp_virtual_keyboard_v1::Request::Modifiers { .. }
            )
        {
            debug!("virtual keyboard input dropped: the session is locked");
            return;
        }
        <VirtualKeyboardManagerState as Dispatch<
            ZwpVirtualKeyboardV1,
            VirtualKeyboardUserData<Self>,
            Self,
        >>::request(state, client, resource, request, data, dhandle, data_init);
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpVirtualKeyboardV1,
        data: &VirtualKeyboardUserData<Self>,
    ) {
        <VirtualKeyboardManagerState as Dispatch<
            ZwpVirtualKeyboardV1,
            VirtualKeyboardUserData<Self>,
            Self,
        >>::destroyed(state, client, resource, data);
    }
}

impl LocusState {
    /// While locked: no keyboard grab and no text-input focus, so no input
    /// method hears a key or types into the lock surface. Popup grabs end
    /// with the lock, so a grab left is the input method's. It grabs again
    /// when activated after the unlock.
    pub(crate) fn seal_input_method(&mut self) {
        if !self.locked() {
            return;
        }
        let keyboard = self.keyboard.clone();
        if keyboard.is_grabbed() {
            debug!("keyboard grab released: the session is locked");
            keyboard.unset_grab(self);
        }
        self.seat.text_input().set_focus(None);
    }
}
