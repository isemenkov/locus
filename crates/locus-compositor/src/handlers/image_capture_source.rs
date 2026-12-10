//! `ext_image_capture_source_v1`: what an image copy session captures,
//! named by an output or by a window of the toplevel list. Smithay has no implementation; this one sits on the
//! generated server bindings.

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_foreign_toplevel_image_capture_source_manager_v1::{
        self, ExtForeignToplevelImageCaptureSourceManagerV1,
    },
    ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
    ext_output_image_capture_source_manager_v1::{self, ExtOutputImageCaptureSourceManagerV1},
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;

use super::foreign_toplevel_list;
use crate::capture::Source;
use crate::state::LocusState;

/// A source object's source; `None` when it was already gone.
#[derive(Debug)]
pub(crate) struct SourceData(Option<Source>);

/// What `source` names.
pub(crate) fn source(source: &ExtImageCaptureSourceV1) -> Option<Source> {
    source.data::<SourceData>()?.0
}

pub(crate) fn create_globals(display: &DisplayHandle) {
    display.create_global::<LocusState, ExtOutputImageCaptureSourceManagerV1, ()>(1, ());
    display.create_global::<LocusState, ExtForeignToplevelImageCaptureSourceManagerV1, ()>(1, ());
}

impl GlobalDispatch<ExtOutputImageCaptureSourceManagerV1, ()> for LocusState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ExtOutputImageCaptureSourceManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for LocusState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ExtOutputImageCaptureSourceManagerV1,
        request: ext_output_image_capture_source_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let ext_output_image_capture_source_manager_v1::Request::CreateSource { source, output } =
            request
        else {
            return;
        };
        let output = Output::from_resource(&output)
            .and_then(|output| state.outputs.iter().find(|e| e.output == output))
            .map(|entry| Source::Output(entry.id));
        data_init.init(source, SourceData(output));
    }
}

impl GlobalDispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for LocusState {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ExtForeignToplevelImageCaptureSourceManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for LocusState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _manager: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: ext_foreign_toplevel_image_capture_source_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let ext_foreign_toplevel_image_capture_source_manager_v1::Request::CreateSource {
            source,
            toplevel_handle,
        } = request
        else {
            return;
        };
        let window = ForeignToplevelHandle::from_resource(&toplevel_handle)
            .and_then(|handle| foreign_toplevel_list::window(&handle))
            .map(Source::Window);
        data_init.init(source, SourceData(window));
    }
}

impl Dispatch<ExtImageCaptureSourceV1, SourceData> for LocusState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _source: &ExtImageCaptureSourceV1,
        _request: ext_image_capture_source_v1::Request,
        _data: &SourceData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}
