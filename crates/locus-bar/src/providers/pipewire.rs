//! The default sink's and source's volumes from `PipeWire`, on the bar's
//! own loop: the `PipeWire` loop's fd is a calloop source and each wakeup
//! runs one non-blocking iteration.
//!
//! Tracks the `default` metadata's `default.audio.sink` and
//! `default.audio.source`, binds those nodes and follows their `Props`
//! (`channelVolumes`, `mute`). Commands write `Props` back. When the
//! daemon goes away the widgets hide and the connection is retried after
//! 1 s, doubling to 30 s.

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

/// The default sink (`volume`) or the default source (`microphone`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Sink,
    Source,
}

impl Endpoint {
    const ALL: [Self; 2] = [Self::Sink, Self::Source];

    fn default_key(self) -> &'static str {
        match self {
            Self::Sink => "default.audio.sink",
            Self::Source => "default.audio.source",
        }
    }

    /// Virtual sources (echo cancellation, noise filters) can be the
    /// default too.
    fn has_class(self, class: &str) -> bool {
        match self {
            Self::Sink => class == "Audio/Sink",
            Self::Source => class == "Audio/Source" || class == "Audio/Source/Virtual",
        }
    }

    fn update(self, state: Option<VolumeState>) -> SystemUpdate {
        match self {
            Self::Sink => SystemUpdate::Volume(state),
            Self::Source => SystemUpdate::Microphone(state),
        }
    }
}

/// Which endpoints the bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Endpoints {
    pub sink: bool,
    pub source: bool,
}

impl Endpoints {
    fn wants(self, endpoint: Endpoint) -> bool {
        match endpoint {
            Endpoint::Sink => self.sink,
            Endpoint::Source => self.source,
        }
    }
}

/// One endpoint's nodes, default and bound node.
#[derive(Default)]
struct Track {
    /// `node.name` of every node of the endpoint's class, by global id.
    nodes: HashMap<u32, String>,
    default: Option<String>,
    bound: Option<Bound>,
    /// The bound node's `Props`, once received.
    props: Option<(Vec<f32>, bool)>,
}

/// What the `PipeWire` callbacks learned; read after each iteration.
#[derive(Default)]
struct Shared {
    sink: Track,
    source: Track,
    /// The daemon closed the connection.
    dead: bool,
}

impl Shared {
    fn track(&mut self, endpoint: Endpoint) -> &mut Track {
        match endpoint {
            Endpoint::Sink => &mut self.sink,
            Endpoint::Source => &mut self.source,
        }
    }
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
    endpoints: Endpoints,
    /// Sink, then source.
    shown: [Option<VolumeState>; 2],
}

impl std::fmt::Debug for Pipewire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipewire")
            .field("connected", &self.session.is_some())
            .field("endpoints", &self.endpoints)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

pub type PipewireHandle = Rc<RefCell<Pipewire>>;

/// Connects and keeps the `endpoints`' volumes applied with `apply`.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    endpoints: Endpoints,
    apply: fn(&mut D, SystemUpdate),
) -> PipewireHandle {
    pw::init();
    let pipewire = Rc::new(RefCell::new(Pipewire {
        endpoints,
        ..Pipewire::default()
    }));
    connect(handle, &pipewire, apply);
    pipewire
}

/// Runs `command` on the default sink or source; nothing without one.
pub fn command(pipewire: &PipewireHandle, endpoint: Endpoint, command: VolumeCommand) {
    let p = pipewire.borrow();
    let Some(session) = &p.session else {
        return;
    };
    let mut shared = session.shared.borrow_mut();
    let track = shared.track(endpoint);
    let (Some(bound), Some((channels, muted))) = (&track.bound, &track.props) else {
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
    let endpoints = pipewire.borrow().endpoints;
    let session = match Session::new(endpoints) {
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
            let (updates, dead) = pipewire.borrow_mut().iterate();
            for update in updates {
                apply(data, update);
            }
            if dead {
                info!("PipeWire went away; volume and microphone hidden");
                let mut p = pipewire.borrow_mut();
                p.session = None;
                p.shown = [None, None];
                drop(p);
                for endpoint in Endpoint::ALL {
                    apply(data, endpoint.update(None));
                }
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
    /// One non-blocking iteration; the volumes that changed, and whether
    /// the daemon is gone.
    fn iterate(&mut self) -> (Vec<SystemUpdate>, bool) {
        let Some(session) = &self.session else {
            return (Vec::new(), false);
        };
        session
            .mainloop
            .loop_()
            .iterate(pw::loop_::Timeout::Finite(Duration::ZERO));
        let mut shared = session.shared.borrow_mut();
        if shared.dead {
            return (Vec::new(), true);
        }
        let mut updates = Vec::new();
        for (slot, endpoint) in Endpoint::ALL.into_iter().enumerate() {
            let track = shared.track(endpoint);
            let shown = track.props.as_ref().map(|(c, m)| volume::state(c, *m));
            if shown == self.shown[slot] {
                continue;
            }
            if shown.is_some() {
                self.backoff.reset();
            }
            self.shown[slot] = shown;
            updates.push(endpoint.update(shown));
        }
        (updates, false)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut shared = self.shared.borrow_mut();
        shared.sink.bound = None;
        shared.source.bound = None;
    }
}

impl Session {
    fn new(endpoints: Endpoints) -> Result<Self, pw::Error> {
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
                    ObjectType::Node => {
                        if let (Some(class), Some(name)) = (prop("media.class"), prop("node.name"))
                        {
                            add_node(&shared, &registry, endpoints, global.id, class, name);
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
                                let endpoint = Endpoint::ALL
                                    .into_iter()
                                    .find(|e| endpoints.wants(*e) && key == Some(e.default_key()));
                                if let Some(endpoint) = endpoint
                                    && let (Some(shared), Some(registry)) =
                                        (defaults.upgrade(), rebinder.upgrade())
                                {
                                    shared.borrow_mut().track(endpoint).default =
                                        value.and_then(node_name);
                                    rebind(&shared, &registry, endpoint);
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
                for endpoint in Endpoint::ALL {
                    if shared
                        .borrow_mut()
                        .track(endpoint)
                        .nodes
                        .remove(&id)
                        .is_some()
                    {
                        rebind(&shared, &registry, endpoint);
                    }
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

/// `{"name": "…"}`, the metadata's value for a default node.
fn node_name(value: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(value).ok()?;
    json.get("name")?.as_str().map(str::to_owned)
}

/// Records a node of a shown endpoint's class.
fn add_node(
    shared: &Rc<RefCell<Shared>>,
    registry: &pw::registry::RegistryRc,
    endpoints: Endpoints,
    id: u32,
    class: &str,
    name: &str,
) {
    let Some(endpoint) = Endpoint::ALL
        .into_iter()
        .find(|e| endpoints.wants(*e) && e.has_class(class))
    else {
        return;
    };
    shared
        .borrow_mut()
        .track(endpoint)
        .nodes
        .insert(id, name.to_owned());
    rebind(shared, registry, endpoint);
}

/// Binds `endpoint`'s default node unless it is bound already.
fn rebind(shared: &Rc<RefCell<Shared>>, registry: &pw::registry::RegistryRc, endpoint: Endpoint) {
    let mut s = shared.borrow_mut();
    let s = s.track(endpoint);
    let wanted = s.default.as_ref().and_then(|name| {
        s.nodes
            .iter()
            .find(|(_, node)| *node == name)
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
            warn!(%err, ?endpoint, "default node not bound");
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
            let track = s.track(endpoint);
            let (channels, muted) = parse_props(pod, track.props.clone());
            if let Some(channels) = channels {
                track.props = Some((channels, muted));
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
    fn default_node_value() {
        assert_eq!(
            node_name(r#"{"name":"alsa_output.pci-0000_00_1f.3.analog-stereo"}"#).as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo")
        );
        assert_eq!(node_name("{}"), None);
        assert_eq!(node_name("nonsense"), None);
    }

    #[test]
    fn endpoints_pick_their_nodes() {
        assert!(Endpoint::Sink.has_class("Audio/Sink"));
        assert!(!Endpoint::Sink.has_class("Audio/Source"));
        assert!(Endpoint::Source.has_class("Audio/Source"));
        assert!(Endpoint::Source.has_class("Audio/Source/Virtual"));
        assert!(!Endpoint::Source.has_class("Stream/Input/Audio"));
        let only_source = Endpoints {
            sink: false,
            source: true,
        };
        assert!(!only_source.wants(Endpoint::Sink));
        assert!(only_source.wants(Endpoint::Source));
    }

    #[test]
    fn props_round_trip_through_a_pod() {
        let bytes = props_pod(vec![0.125, 0.25], true).unwrap();
        let pod = Pod::from_bytes(&bytes).unwrap();
        assert_eq!(parse_props(pod, None), (Some(vec![0.125, 0.25]), true));
    }
}
