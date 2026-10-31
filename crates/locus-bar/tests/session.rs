//! The real `locus-bar` binary against a headless compositor in this
//! process, on real Wayland and IPC sockets.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::float_cmp,
    reason = "test fixtures"
)]

mod common;

use std::io::{ErrorKind, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use locus_bar::engine::{Button, Click, Engine};
use locus_bar::model::{SystemState, View};
use locus_bar::{BarHandoff, BarModel, OutputView};
use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, Layer, OutputSpec, SocketSpec,
};
use locus_config::{BarConfig, ClickCommands, Config, KeyboardConfig, WidgetConfig, WidgetStyle};
use locus_core::{Action, Command, OutputName, WorkspaceNumber, WorkspaceRef};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_callback::WlCallback, wl_compositor::WlCompositor,
    wl_registry::WlRegistry, wl_shm::WlShm, wl_shm_pool::WlShmPool, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase,
};

const FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fonts/JetBrainsMono-Regular.ttf"
);
const BTN_LEFT: u32 = 0x110;
const MAIN: &str = "HDMI-A-1";

fn config() -> Config {
    Config::builder()
        .gaps(0.0, 0.0)
        .border(0.0, "#7aa2f7", "#3b4261", "#f7768e")
        .default_width(0.5)
        .keyboard(KeyboardConfig {
            layout: "us".into(),
            ..KeyboardConfig::default()
        })
        .bar(BarConfig {
            left: vec![
                WidgetConfig::Workspaces(locus_config::WorkspacesOptions::default()),
                WidgetConfig::Title(locus_config::TitleOptions::default()),
            ],
            center: Vec::new(),
            right: vec![WidgetConfig::Layout(locus_config::LayoutOptions::default())],
            ..BarConfig::default()
        })
        .build()
}

/// Waits for the bar to exit after the compositor in `Session` drops,
/// so no test ends with the bar or its scripts still holding the test's
/// output.
struct Bar(Child);

impl Drop for Bar {
    fn drop(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Session {
    comp: Compositor,
    bar: Bar,
    handoff: BarHandoff,
    ipc: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Session {
    fn start() -> Self {
        Self::start_with(tempfile::tempdir().unwrap(), config())
    }

    fn start_with(dir: tempfile::TempDir, config: Config) -> Self {
        let wayland = dir.path().join("wayland-test");
        let ipc_dir = dir.path().join("locus");
        std::fs::create_dir(&ipc_dir).unwrap();
        std::fs::set_permissions(
            &ipc_dir,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let ipc = ipc_dir.join("ipc.sock");
        let comp = Compositor::new(
            config.clone().validate().unwrap(),
            BackendChoice::Headless(HeadlessSpec {
                outputs: vec![
                    OutputSpec::new(MAIN, 1920, 1080),
                    OutputSpec::new("DP-1", 1280, 720).at(1920, 0),
                ],
                socket: SocketSpec::Path(wayland.clone()),
                ipc: IpcSpec::Path(ipc.clone()),
                bar: ClientSpec::Disabled,
                ..HeadlessSpec::default()
            }),
        )
        .unwrap();
        let handoff = BarHandoff::new(&config.validate().unwrap(), locus_ipc::PROTOCOL_VERSION);
        let bar = Bar(spawn_bar(&wayland, &ipc, &handoff));
        Self {
            comp,
            bar,
            handoff,
            ipc,
            _dir: dir,
        }
    }

    /// Sends one IPC request on a fresh connection and waits for its
    /// reply, dispatching the compositor meanwhile.
    fn request(&mut self, request: &serde_json::Value) -> serde_json::Value {
        let mut stream = UnixStream::connect(&self.ipc).unwrap();
        let mut line = request.to_string();
        line.push('\n');
        stream.write_all(line.as_bytes()).unwrap();
        stream.set_nonblocking(true).unwrap();
        let mut reply = Vec::new();
        self.wait_for("an IPC reply", |s| {
            s.comp.dispatch(Duration::ZERO).unwrap();
            let mut chunk = [0u8; 4096];
            match std::io::Read::read(&mut stream, &mut chunk) {
                Ok(n) => reply.extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                Err(err) => panic!("{err}"),
            }
            reply.contains(&b'\n')
        });
        serde_json::from_slice(&reply[..reply.iter().position(|&b| b == b'\n').unwrap()]).unwrap()
    }

    /// Where `output`'s bar, `width` wide, places its right-hand widget
    /// `index` while it shows `system`.
    fn right_x(&self, output: &str, width: f32, system: &SystemState, index: usize) -> f32 {
        let fonts = locus_bar::engine::text::Text::from_fonts([std::fs::read(FONT).unwrap()]);
        let mut engine = Engine::new(self.handoff.clone(), fonts).unwrap();
        let model = BarModel {
            snapshot: Some(self.comp.wm().snapshot()),
            ..BarModel::new(self.handoff.clone())
        };
        let view = OutputView::new(&model, &OutputName::new(output).unwrap());
        let view = View {
            output: &view,
            system,
        };
        let span = engine.place(view, width, 1.0).right[index].unwrap();
        span.x + span.width / 2.0
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            if let Ok(Some(status)) = self.bar.0.try_wait() {
                panic!("locus-bar exited with {status} while waiting for {what}");
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    /// Lets the bar catch up with the last state change: its click
    /// targets move with what it shows.
    fn settle(&mut self) {
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    fn bar_drawn(&self, output: &str) -> bool {
        self.comp
            .frame(output)
            .is_some_and(|layers| layers.iter().any(|l| matches!(l, Layer::Shell { .. })))
    }

    /// A logical x on `output`'s bar where a click gives exactly `action`,
    /// from the same engine and fonts the bar uses.
    fn x_of(&self, output: &str, action: &Action) -> f32 {
        let fonts = locus_bar::engine::text::Text::from_fonts([std::fs::read(FONT).unwrap()]);
        let mut engine = Engine::new(self.handoff.clone(), fonts).unwrap();
        let model = BarModel {
            snapshot: Some(self.comp.wm().snapshot()),
            ..BarModel::new(self.handoff.clone())
        };
        let view = OutputView::new(&model, &OutputName::new(output).unwrap());
        (0..1920u16)
            .map(|x| f32::from(x) + 0.5)
            .find(|&x| {
                engine.click(&view, 1920.0, x, Button::Left, 1.0) == [Click::Wm(action.clone())]
            })
            .unwrap_or_else(|| panic!("no place on the bar does {action:?}"))
    }

    fn click(&mut self, output: &str, x: f32) {
        self.comp.pointer_move(output, f64::from(x), 14.0);
        self.comp.pointer_button(BTN_LEFT, true);
        self.comp.pointer_button(BTN_LEFT, false);
    }
}

fn spawn_bar(wayland: &Path, ipc: &Path, handoff: &BarHandoff) -> Child {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_locus-bar"))
        .env("WAYLAND_DISPLAY", wayland)
        .env("LOCUS_SOCKET", ipc)
        .env("LOCUS_BAR_FONTS", FONT)
        .env("LOCUS_LOG", "warn")
        .env_remove("WAYLAND_SOCKET")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(&serde_json::to_vec(handoff).unwrap())
        .unwrap();
    drop(stdin);
    child
}

/// A client mapping toplevels with blank buffers, in this thread.
struct Windows {
    conn: Connection,
    queue: EventQueue<WindowsData>,
    data: WindowsData,
}

#[derive(Default)]
struct WindowsData {
    compositor: Option<WlCompositor>,
    wm_base: Option<XdgWmBase>,
    shm: Option<WlShm>,
    size: (i32, i32),
    toplevels: Vec<(WlSurface, XdgSurface, XdgToplevel)>,
}

impl Windows {
    fn new(comp: &mut Compositor) -> Self {
        let (server, client) = UnixStream::pair().unwrap();
        comp.insert_client(server).unwrap();
        client.set_nonblocking(true).unwrap();
        let conn = Connection::from_socket(client).unwrap();
        let queue = conn.new_event_queue();
        conn.display().get_registry(&queue.handle(), ());
        let mut windows = Self {
            conn,
            queue,
            data: WindowsData::default(),
        };
        windows.roundtrip(comp);
        windows.roundtrip(comp);
        windows
    }

    fn roundtrip(&mut self, comp: &mut Compositor) {
        let done = Arc::new(AtomicBool::new(false));
        self.conn
            .display()
            .sync(&self.queue.handle(), Arc::clone(&done));
        for _ in 0..1000 {
            self.conn.flush().unwrap();
            comp.dispatch(Duration::ZERO).unwrap();
            if let Some(guard) = self.queue.prepare_read() {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(err))
                        if err.kind() == ErrorKind::WouldBlock => {}
                    Err(err) => panic!("client read: {err}"),
                }
            }
            self.queue.dispatch_pending(&mut self.data).unwrap();
            if done.load(Ordering::SeqCst) {
                return;
            }
        }
        panic!("roundtrip never completed");
    }

    fn map(&mut self, comp: &mut Compositor, app_id: &str) {
        let qh = self.queue.handle();
        let surface = self
            .data
            .compositor
            .as_ref()
            .unwrap()
            .create_surface(&qh, ());
        let xdg = self
            .data
            .wm_base
            .as_ref()
            .unwrap()
            .get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg.get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.into());
        toplevel.set_title(app_id.into());
        surface.commit();
        self.roundtrip(comp);
        let (width, height) = (self.data.size.0.max(1), self.data.size.1.max(1));
        let buffer = self.buffer(width, height);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        self.data.toplevels.push((surface, xdg, toplevel));
        self.roundtrip(comp);
    }

    fn buffer(&self, width: i32, height: i32) -> WlBuffer {
        let qh = self.queue.handle();
        let stride = width * 4;
        let len = stride * height;
        let file = tempfile::tempfile().unwrap();
        file.set_len(u64::try_from(len).unwrap()).unwrap();
        let pool = self
            .data
            .shm
            .as_ref()
            .unwrap()
            .create_pool(file.as_fd(), len, &qh, ());
        let buffer = pool.create_buffer(
            0,
            width,
            height,
            stride,
            wayland_client::protocol::wl_shm::Format::Argb8888,
            &qh,
            (),
        );
        pool.destroy();
        buffer
    }
}

impl Dispatch<WlRegistry, ()> for WindowsData {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wayland_client::protocol::wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, 4, qh, ())),
                "xdg_wm_base" => state.wm_base = Some(registry.bind(name, 2, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<WlCallback, Arc<AtomicBool>> for WindowsData {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        _: wayland_client::protocol::wl_callback::Event,
        done: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        done.store(true, Ordering::SeqCst);
    }
}

impl Dispatch<XdgWmBase, ()> for WindowsData {
    fn event(
        _: &mut Self,
        wm_base: &XdgWmBase,
        event: wayland_protocols::xdg::shell::client::xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for WindowsData {
    fn event(
        _: &mut Self,
        xdg: &XdgSurface,
        event: wayland_protocols::xdg::shell::client::xdg_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_surface::Event::Configure { serial } =
            event
        {
            xdg.ack_configure(serial);
        }
    }
}

delegate_noop!(WindowsData: ignore WlCompositor);
delegate_noop!(WindowsData: ignore WlSurface);
impl Dispatch<XdgToplevel, ()> for WindowsData {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: wayland_protocols::xdg::shell::client::xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_protocols::xdg::shell::client::xdg_toplevel::Event::Configure {
            width,
            height,
            ..
        } = event
        {
            state.size = (width, height);
        }
    }
}

delegate_noop!(WindowsData: ignore WlShm);
delegate_noop!(WindowsData: ignore WlShmPool);
delegate_noop!(WindowsData: ignore WlBuffer);

#[test]
fn the_bar_maps_per_output_and_its_clicks_act() {
    let mut s = Session::start();
    let mut windows = Windows::new(&mut s.comp);
    for app in ["one", "two", "three"] {
        windows.map(&mut s.comp, app);
    }

    s.wait_for("bars on both outputs", |s| {
        s.comp.usable_area(MAIN).is_some_and(|a| a.origin.y == 28.0)
            && s.comp
                .usable_area("DP-1")
                .is_some_and(|a| a.origin.y == 28.0)
            && s.bar_drawn(MAIN)
            && s.bar_drawn("DP-1")
    });
    let snapshot = s.comp.wm().snapshot();
    assert_eq!(snapshot.outputs[0].area.size.height, 1052.0);
    assert_eq!(snapshot.outputs[1].area.size.height, 692.0);

    let ws2 = Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(2).unwrap()));
    let x = s.x_of(MAIN, &ws2);
    s.click(MAIN, x);
    s.wait_for("workspace 2", |s| {
        s.comp.wm().snapshot().outputs[0]
            .active_workspace
            .get()
            .get()
            == 2
    });

    let ws1 = Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(1).unwrap()));
    s.settle();
    let x = s.x_of(MAIN, &ws1);
    s.click(MAIN, x);
    s.wait_for("workspace 1", |s| {
        s.comp.wm().snapshot().outputs[0]
            .active_workspace
            .get()
            .get()
            == 1
    });

    s.settle();
    let snapshot = s.comp.wm().snapshot();
    let second = snapshot.workspaces[0].columns[1].window;
    assert_ne!(snapshot.focused_window, Some(second));
    let x = s.x_of(MAIN, &Action::FocusWindow(second));
    s.click(MAIN, x);
    s.wait_for("the second column focused", |s| {
        s.comp.wm().snapshot().focused_window == Some(second)
    });

    s.settle();
    let renders = s.comp.renders();
    s.settle();
    assert_eq!(
        s.comp.renders(),
        renders,
        "an idle bar commits nothing, so nothing is redrawn"
    );

    drop(windows);
    let Session { comp, mut bar, .. } = s;
    drop(comp);
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = bar.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "locus-bar outlived the compositor"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
}

#[test]
fn scripts_and_ipc_text_redraw_the_bar_and_click_commands_spawn() {
    let dir = tempfile::tempdir().unwrap();
    let clicked = dir.path().join("clicked");
    let script = WidgetConfig::CustomScript {
        command: Command::new(["sh", "-c", "sleep 1; echo hello; exec sleep 60"]).unwrap(),
        interval_ms: None,
        style: WidgetStyle::default(),
        commands: ClickCommands {
            left: Some(Command::new(["touch", clicked.to_str().unwrap()]).unwrap()),
            ..ClickCommands::default()
        },
    };
    let mut config = config();
    config.bar.center = vec![WidgetConfig::ipc_text("mode")];
    config.bar.right = vec![script];
    let mut s = Session::start_with(dir, config);
    s.wait_for("bars drawn", |s| s.bar_drawn(MAIN) && s.bar_drawn("DP-1"));
    s.settle();
    let before = s.comp.renders();
    s.wait_for("the script's line drawn", |s| s.comp.renders() > before);

    s.settle();
    let idle = s.comp.renders();
    s.settle();
    assert_eq!(s.comp.renders(), idle, "an idle bar commits nothing");

    let reply = s.request(&serde_json::json!(
        {"v": 1, "id": 1, "type": "set_bar_text", "name": "mode", "text": "resize"}
    ));
    assert_eq!(reply["type"], "ok");
    s.wait_for("the text drawn", |s| s.comp.renders() > idle);

    s.settle();
    let system = SystemState {
        scripts: [(0, "hello".to_owned())].into(),
        texts: [("mode".to_owned(), "resize".to_owned())].into(),
        ..SystemState::default()
    };
    let x = s.right_x("DP-1", 1280.0, &system, 0);
    s.click("DP-1", x);
    s.wait_for("the click command run", |_| clicked.exists());
    s.wait_for("DP-1 focused by the click", |s| {
        s.comp.wm().snapshot().outputs[1].focused
    });
}
