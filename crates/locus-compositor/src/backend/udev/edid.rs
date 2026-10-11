use libdisplay_info::info::Info;
use smithay::reexports::drm::control::{Device, connector, property};
use tracing::debug;

use crate::Physical;

const UNKNOWN: &str = "Unknown";

/// What the monitor on `info` says about itself in its EDID; "Unknown"
/// for what it does not say. Refresh and pixels are the caller's.
pub(super) fn physical(drm: &impl Device, info: &connector::Info) -> Physical {
    let edid = edid(drm, info.handle()).and_then(|blob| {
        Info::parse_edid(&blob)
            .inspect_err(|err| debug!(?err, "EDID not parsed"))
            .ok()
    });
    let field = |get: fn(&Info) -> Option<String>| {
        edid.as_ref().and_then(get).filter(|s| !s.trim().is_empty())
    };
    let (w, h) = info.size().unwrap_or((0, 0));
    Physical {
        make: field(Info::make).unwrap_or_else(|| UNKNOWN.into()),
        model: field(Info::model).unwrap_or_else(|| UNKNOWN.into()),
        serial: field(Info::serial).unwrap_or_default(),
        size_mm: (i32::try_from(w).unwrap_or(0), i32::try_from(h).unwrap_or(0)),
        refresh_mhz: 0,
        pixels: None,
    }
}

/// The connector's `EDID` property blob.
fn edid(drm: &impl Device, connector: connector::Handle) -> Option<Vec<u8>> {
    let properties = drm.get_properties(connector).ok()?;
    properties.iter().find_map(|(&handle, &raw)| {
        let property = drm.get_property(handle).ok()?;
        if property.name().to_bytes() != b"EDID" {
            return None;
        }
        match property.value_type().convert_value(raw) {
            property::Value::Blob(blob) if blob != 0 => drm.get_property_blob(blob).ok(),
            _ => None,
        }
    })
}
