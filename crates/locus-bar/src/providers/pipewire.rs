//! The default sink's volume from `PipeWire`, on the bar's own loop: the
//! `PipeWire` loop's fd is a calloop source and each wakeup runs one
//! non-blocking iteration.
//!
//! Tracks the `default` metadata's `default.audio.sink`, binds that node
//! and follows its `Props` (`channelVolumes`, `mute`). Commands write
//! `Props` back. When the daemon goes away the widget hides and the
//! connection is retried after 1 s, doubling to 30 s.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use pipewire as pw;
use pw::spa::param::ParamType;
use pw::spa::pod::deserialize::PodDeserializer;
use pw::spa::pod::serialize::PodSerializer;
use pw::spa::pod::{Object, Pod, Property, Value, ValueArray};
use pw::spa::sys as spa_sys;
use pw::types::ObjectType;
use tracing::{debug, info, warn};

use super::backoff::Backoff;
use super::volume;
use crate::engine::VolumeCommand;
use crate::model::{SystemUpdate, VolumeState};

const DEFAULT_SINK_KEY: &str = "default.audio.sink";

/// What the `PipeWire` callbacks learned; read after each iteration.
#[derive(Default)]
struct Shared {
    /// `node.name` of every `Audio/Sink` node, by global id.
    sinks: HashMap<u32, String>,
    default_sink: Option<String>,
    bound: Option<Bound>,
    /// The bound sink's `Props`, once received.
    props: Option<(Vec<f32>, bool)>,
    /// The daemon closed the connection.
    dead: bool,
}

struct Bound {
    id: u32,
    node: pw::node::Node,
    _listener: pw::node::NodeListener,
}

struct Session {
    mainloop: pw::main_loop::MainLoopRc,
    _context: pw::context::ContextRc,
    _core: pw::core::CoreRc,
    _registry: pw::registry::RegistryRc,
    _core_listener: pw::core::Listener,
    _registry_listener: pw::registry::Listener,
    _metadata: Rc<RefCell<Vec<(pw::metadata::Metadata, pw::metadata::MetadataListener)>>>,
    shared: Rc<RefCell<Shared>>,
    token: Option<RegistrationToken>,
}

/// The connection, shared by the loop source and click commands.
#[derive(Default)]
pub struct Pipewire {
    session: Option<Session>,
    backoff: Backoff,
    shown: Option<VolumeState>,
}

impl std::fmt::Debug for Pipewire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipewire")
            .field("connected", &self.session.is_some())
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

pub type PipewireHandle = Rc<RefCell<Pipewire>>;

/// Connects and keeps the volume applied with `apply`.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    apply: fn(&mut D, SystemUpdate),
) -> PipewireHandle {
    pw::init();
    let pipewire = Rc::new(RefCell::new(Pipewire::default()));
    connect(handle, &pipewire, apply);
    pipewire
}

/// Runs `command` on the default sink; nothing without one.
pub fn command(pipewire: &PipewireHandle, command: VolumeCommand) {
    let p = pipewire.borrow();
    let Some(session) = &p.session else {
        return;
    };
    let shared = session.shared.borrow();
    let (Some(bound), Some((channels, muted))) = (&shared.bound, &shared.props) else {
        return;
    };
    let (channels, muted) = volume::apply(channels, *muted, command);
    let bytes = props_pod(channels, muted);
    if let Some(pod) = bytes.as_deref().and_then(Pod::from_bytes) {
        bound.node.set_param(ParamType::Props, 0, pod);
    } else {
        warn!("volume Props pod not built");
    }
}

fn connect<D: 'static>(
    handle: &LoopHandle<'static, D>,
    pipewire: &PipewireHandle,
    apply: fn(&mut D, SystemUpdate),
) {
    let session = match Session::new() {
        Ok(session) => session,
        Err(err) => {
            debug!(%err, "PipeWire not reachable");
            retry(handle, pipewire, apply);
            return;
        }
    };
    let fd = match session.mainloop.loop_().fd().try_clone_to_owned() {
        Ok(fd) => fd,
        Err(err) => {
            warn!(%err, "PipeWire loop fd");
            retry(handle, pipewire, apply);
            return;
        }
    };
    let weak = Rc::downgrade(pipewire);
    let source_handle = handle.clone();
    let inserted = handle.insert_source(
        Generic::new(fd, Interest::READ, Mode::Level),
        move |_, _, data| {
            let Some(pipewire) = weak.upgrade() else {
                return Ok(PostAction::Remove);
            };
            let (update, dead) = pipewire.borrow_mut().iterate();
            if let Some(update) = update {
                apply(data, update);
            }
            if dead {
                info!("PipeWire went away; volume hidden");
                pipewire.borrow_mut().session = None;
                apply(data, SystemUpdate::Volume(None));
                retry(&source_handle, &pipewire, apply);
                return Ok(PostAction::Remove);
            }
            Ok(PostAction::Continue)
        },
    );
    match inserted {
        Ok(token) => {
            let mut p = pipewire.borrow_mut();
            let mut session = session;
            session.token = Some(token);
            p.session = Some(session);
            debug!("PipeWire connected");
        }
        Err(err) => {
            warn!(%err, "PipeWire loop not watched");
            retry(handle, pipewire, apply);
        }
    }
}

fn retry<D: 'static>(
    handle: &LoopHandle<'static, D>,
    pipewire: &PipewireHandle,
    apply: fn(&mut D, SystemUpdate),
) {
    let delay = pipewire.borrow_mut().backoff.delay(Duration::ZERO);
    let weak: Weak<RefCell<Pipewire>> = Rc::downgrade(pipewire);
    let timer_handle = handle.clone();
    let inserted = handle.insert_source(Timer::from_duration(delay), move |_, (), _| {
        if let Some(pipewire) = weak.upgrade() {
            connect(&timer_handle, &pipewire, apply);
        }
        TimeoutAction::Drop
    });
    if let Err(err) = inserted {
        warn!(%err, "PipeWire reconnect timer");
    }
}

impl Pipewire {
    /// One non-blocking iteration; the volume when it changed, and
    /// whether the daemon is gone.
    fn iterate(&mut self) -> (Option<SystemUpdate>, bool) {
        let Some(session) = &self.session else {
            return (None, false);
        };
        session
            .mainloop
            .loop_()
            .iterate(pw::loop_::Timeout::Finite(Duration::ZERO));
        let shared = session.shared.borrow();
        if shared.dead {
            return (None, true);
        }
        let shown = shared.props.as_ref().map(|(c, m)| volume::state(c, *m));
        drop(shared);
        if shown == self.shown {
            return (None, false);
        }
        if shown.is_some() {
            self.backoff.reset();
        }
        self.shown = shown;
        (Some(SystemUpdate::Volume(shown)), false)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.borrow_mut().bound = None;
    }
}

impl Session {
    fn new() -> Result<Self, pw::Error> {
        let mainloop = pw::main_loop::MainLoopRc::new(None)?;
        let context = pw::context::ContextRc::new(&mainloop, None)?;
        let core = context.connect_rc(None)?;
        let registry = core.get_registry_rc()?;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let metadata = Rc::new(RefCell::new(Vec::new()));

        let errors = Rc::downgrade(&shared);
        let core_listener = core
            .add_listener_local()
            .error(move |id, _, res, message| {
                if id == pw::core::PW_ID_CORE {
                    debug!(res, message, "PipeWire core error");
                    if let Some(shared) = errors.upgrade() {
                        shared.borrow_mut().dead = true;
                    }
                }
            })
            .register();

        let on_global = Rc::downgrade(&shared);
        let on_remove = Rc::downgrade(&shared);
        let binder = registry.downgrade();
        let unbinder = registry.downgrade();
        let metadata_store = Rc::downgrade(&metadata);
        let registry_listener = registry
            .add_listener_local()
            .global(move |global| {
                let (Some(shared), Some(registry)) = (on_global.upgrade(), binder.upgrade()) else {
                    return;
                };
                let props = global.props;
                let prop = |key: &str| props.and_then(|p| p.get(key));
                match global.type_ {
                    ObjectType::Node if prop("media.class") == Some("Audio/Sink") => {
                        if let Some(name) = prop("node.name") {
                            shared.borrow_mut().sinks.insert(global.id, name.to_owned());
                            rebind(&shared, &registry);
                        }
                    }
                    ObjectType::Metadata if prop("metadata.name") == Some("default") => {
                        let Ok(meta) = registry.bind::<pw::metadata::Metadata, _>(global) else {
                            warn!("PipeWire default metadata not bound");
                            return;
                        };
                        let defaults = Rc::downgrade(&shared);
                        let rebinder = registry.downgrade();
                        let listener = meta
                            .add_listener_local()
                            .property(move |_, key, _, value| {
                                if key == Some(DEFAULT_SINK_KEY)
                                    && let (Some(shared), Some(registry)) =
                                        (defaults.upgrade(), rebinder.upgrade())
                                {
                                    shared.borrow_mut().default_sink = value.and_then(sink_name);
                                    rebind(&shared, &registry);
                                }
                                0
                            })
                            .register();
                        if let Some(store) = metadata_store.upgrade() {
                            store.borrow_mut().push((meta, listener));
                        }
                    }
                    _ => {}
                }
            })
            .global_remove(move |id| {
                let (Some(shared), Some(registry)) = (on_remove.upgrade(), unbinder.upgrade())
                else {
                    return;
                };
                if shared.borrow_mut().sinks.remove(&id).is_some() {
                    rebind(&shared, &registry);
                }
            })
            .register();

        Ok(Self {
            mainloop,
            _context: context,
            _core: core,
            _registry: registry,
            _core_listener: core_listener,
            _registry_listener: registry_listener,
            _metadata: metadata,
            shared,
            token: None,
        })
    }
}

/// `{"name": "…"}`, the metadata's value for the default sink.
fn sink_name(value: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(value).ok()?;
    json.get("name")?.as_str().map(str::to_owned)
}

/// Binds the default sink's node unless it is bound already.
fn rebind(shared: &Rc<RefCell<Shared>>, registry: &pw::registry::RegistryRc) {
    let mut s = shared.borrow_mut();
    let wanted = s.default_sink.as_ref().and_then(|name| {
        s.sinks
            .iter()
            .find(|(_, sink)| *sink == name)
            .map(|(&id, _)| id)
    });
    if s.bound.as_ref().map(|b| b.id) == wanted {
        return;
    }
    s.bound = None;
    s.props = None;
    let Some(id) = wanted else {
        return;
    };
    let global = pw::registry::GlobalObject::<&pw::spa::utils::dict::DictRef> {
        id,
        permissions: pw::permissions::PermissionFlags::empty(),
        type_: ObjectType::Node,
        version: 0,
        props: None,
    };
    let node: pw::node::Node = match registry.bind(&global) {
        Ok(node) => node,
        Err(err) => {
            warn!(%err, "default sink not bound");
            return;
        }
    };
    let params = Rc::downgrade(shared);
    let listener = node
        .add_listener_local()
        .param(move |_, kind, _, _, pod| {
            if kind != ParamType::Props {
                return;
            }
            let (Some(shared), Some(pod)) = (params.upgrade(), pod) else {
                return;
            };
            let mut s = shared.borrow_mut();
            let (channels, muted) = parse_props(pod, s.props.clone());
            if let Some(channels) = channels {
                s.props = Some((channels, muted));
            }
        })
        .register();
    node.subscribe_params(&[ParamType::Props]);
    s.bound = Some(Bound {
        id,
        node,
        _listener: listener,
    });
}

/// The channel volumes and mute a `Props` pod carries, falling back to
/// `previous` for what it lacks.
fn parse_props(pod: &Pod, previous: Option<(Vec<f32>, bool)>) -> (Option<Vec<f32>>, bool) {
    let (mut channels, mut muted) = match previous {
        Some((c, m)) => (Some(c), m),
        None => (None, false),
    };
    let Ok((_, Value::Object(object))) = PodDeserializer::deserialize_any_from(pod.as_bytes())
    else {
        return (channels, muted);
    };
    for property in object.properties {
        match (property.key, property.value) {
            (spa_sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                channels = Some(v);
            }
            (spa_sys::SPA_PROP_mute, Value::Bool(m)) => muted = m,
            _ => {}
        }
    }
    (channels, muted)
}

fn props_pod(channels: Vec<f32>, muted: bool) -> Option<Vec<u8>> {
    let value = Value::Object(Object {
        type_: spa_sys::SPA_TYPE_OBJECT_Props,
        id: spa_sys::SPA_PARAM_Props,
        properties: vec![
            Property::new(
                spa_sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(channels)),
            ),
            Property::new(spa_sys::SPA_PROP_mute, Value::Bool(muted)),
        ],
    });
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &value)
        .ok()
        .map(|(cursor, _)| cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sink_value() {
        assert_eq!(
            sink_name(r#"{"name":"alsa_output.pci-0000_00_1f.3.analog-stereo"}"#).as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );
        assert_eq!(sink_name("{}"), None);
        assert_eq!(sink_name("nonsense"), None);
    }

    #[test]
    fn props_round_trip_through_a_pod() {
        let bytes = props_pod(vec![0.125, 0.25], true).unwrap();
        let pod = Pod::from_bytes(&bytes).unwrap();
        assert_eq!(parse_props(pod, None), (Some(vec![0.125, 0.25]), true));
    }
}
