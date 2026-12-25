//! The real `locus-wallpaper` binary against a headless compositor in
//! this process, on real Wayland and IPC sockets.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgb, RgbImage};
use locus_compositor::{
    BackendChoice, ClientSpec, Compositor, HeadlessSpec, IpcSpec, OutputSpec, SocketSpec,
};
use locus_config::{Config, ConfigBuilder, KeyboardConfig, Wallpaper, WallpaperHandoff};
use locus_core::{Action, OutputName, OutputRef, WorkspaceNumber, WorkspaceRef};
use locus_ipc::{Codec, Envelope, JsonLines, Request};

const MAIN: &str = "HDMI-A-1";
const SIDE: &str = "DP-1";
const RED: [u8; 3] = [220, 30, 30];
const BLUE: [u8; 3] = [30, 40, 210];
const GREEN: [u8; 3] = [20, 200, 60];

fn builder() -> ConfigBuilder {
    Config::builder().workspaces(4).keyboard(KeyboardConfig {
        layout: "us".into(),
        ..KeyboardConfig::default()
    })
}

/// A solid image file of `colour`, in `format`.
fn solid(dir: &Path, name: &str, colour: [u8; 3], format: ImageFormat) -> String {
    let path = dir.join(name);
    let [r, g, b] = colour;
    RgbImage::from_pixel(64, 48, Rgb([r, g, b]))
        .save_with_format(&path, format)
        .unwrap();
    path.to_str().unwrap().to_owned()
}

struct Session {
    comp: Compositor,
    client: Child,
    ipc: PathBuf,
    _dir: tempfile::TempDir,
}

impl Session {
    fn start(dir: tempfile::TempDir, config: &Config) -> Self {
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
                    OutputSpec::new(MAIN, 1280, 720),
                    OutputSpec::new(SIDE, 640, 480).at(1280, 0).scale(1.5),
                ],
                socket: SocketSpec::Path(wayland.clone()),
                ipc: IpcSpec::Path(ipc.clone()),
                bar: ClientSpec::Disabled,
                wallpaper: ClientSpec::Disabled,
                ..HeadlessSpec::default()
            }),
        )
        .unwrap();
        let handoff = WallpaperHandoff::new(
            &config.clone().validate().unwrap(),
            locus_ipc::PROTOCOL_VERSION,
        );
        let client = spawn(&wayland, &ipc, &handoff);
        Self {
            comp,
            client,
            ipc,
            _dir: dir,
        }
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            if let Ok(Some(status)) = self.client.try_wait() {
                panic!("locus-wallpaper exited with {status} while waiting for {what}");
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    fn settle(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.comp.dispatch(Duration::from_millis(10)).unwrap();
        }
    }

    /// Runs `actions` over IPC, each answered before the next.
    fn act(&mut self, actions: &[Action]) {
        let mut stream = UnixStream::connect(&self.ipc).unwrap();
        stream.set_nonblocking(true).unwrap();
        for action in actions {
            let mut line = Vec::new();
            JsonLines
                .encode(
                    &Envelope::new(
                        Some(1),
                        &Request::Action {
                            action: action.clone(),
                        },
                    ),
                    &mut line,
                )
                .unwrap();
            stream.write_all(&line).unwrap();
            let mut reply = Vec::new();
            self.wait_for("an IPC reply", |s| {
                s.comp.dispatch(Duration::ZERO).unwrap();
                let mut chunk = [0u8; 4096];
                if let Ok(n) = std::io::Read::read(&mut stream, &mut chunk) {
                    reply.extend_from_slice(&chunk[..n]);
                }
                reply.contains(&b'\n')
            });
        }
    }

    /// Shows workspace `n` on `output`.
    fn show(&mut self, output: &str, n: u8) {
        self.act(&[
            Action::FocusOutput(OutputRef::Name(OutputName::new(output).unwrap())),
            Action::FocusWorkspace(WorkspaceRef::Number(WorkspaceNumber::new(n).unwrap())),
        ]);
    }

    fn wait_colour(&mut self, output: &str, colour: Option<[u8; 3]>) {
        self.wait_for(&format!("{output} to show {colour:?}"), |s| {
            match (s.comp.background_pixel(output), colour) {
                (None, None) => true,
                (Some(pixel), Some(colour)) => close(pixel, colour),
                _ => false,
            }
        });
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.client.kill();
        let _ = self.client.wait();
    }
}

/// JPEG moves solid colours a little.
fn close([r, g, b, a]: [u8; 4], colour: [u8; 3]) -> bool {
    a == 0xff
        && [r, g, b]
            .iter()
            .zip(colour)
            .all(|(&got, want)| got.abs_diff(want) <= 8)
}

fn spawn(wayland: &Path, ipc: &Path, handoff: &WallpaperHandoff) -> Child {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_locus-wallpaper"))
        .env("WAYLAND_DISPLAY", wayland)
        .env("LOCUS_SOCKET", ipc)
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

#[test]
fn each_output_follows_its_active_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let red = solid(dir.path(), "red.png", RED, ImageFormat::Png);
    let blue = solid(dir.path(), "blue.jpg", BLUE, ImageFormat::Jpeg);
    let green = solid(dir.path(), "green.webp", GREEN, ImageFormat::WebP);
    let config = builder()
        .wallpaper(&red)
        .workspace_wallpaper(2, &blue)
        .workspace_wallpaper(3, &green)
        .build();
    let mut s = Session::start(dir, &config);
    s.wait_colour(MAIN, Some(RED));
    s.wait_colour(SIDE, Some(RED));

    s.show(MAIN, 2);
    s.wait_colour(MAIN, Some(BLUE));
    assert!(close(s.comp.background_pixel(SIDE).unwrap(), RED));

    s.show(SIDE, 3);
    s.wait_colour(SIDE, Some(GREEN));
    assert!(close(s.comp.background_pixel(MAIN).unwrap(), BLUE));

    s.show(MAIN, 4);
    s.wait_colour(MAIN, Some(RED));
    s.show(MAIN, 2);
    s.wait_colour(MAIN, Some(BLUE));
}

#[test]
fn the_surface_covers_the_output_in_physical_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let red = solid(dir.path(), "red.png", RED, ImageFormat::Png);
    let mut s = Session::start(dir, &builder().wallpaper(&red).build());
    s.wait_colour(SIDE, Some(RED));
    let frame = s.comp.frame(SIDE).unwrap();
    let rect = frame
        .iter()
        .find_map(|layer| match layer {
            locus_compositor::Layer::Shell { rect, level, .. }
                if *level == locus_compositor::ShellLevel::Background =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("a background shell layer");
    assert_eq!(rect.size.width, 640.0);
    assert_eq!(rect.size.height, 480.0);
    assert_eq!(rect.origin.x, 1280.0);
    assert_eq!(s.comp.usable_area(SIDE).unwrap().size.width, 640.0);
    assert_eq!(s.comp.background_buffer_size(SIDE), Some((960, 720)));
    assert_eq!(s.comp.background_buffer_size(MAIN), Some((1280, 720)));
}

#[test]
fn outputs_without_an_image_get_no_surface() {
    let dir = tempfile::tempdir().unwrap();
    let green = solid(dir.path(), "green.png", GREEN, ImageFormat::Png);
    let mut s = Session::start(dir, &builder().workspace_wallpaper(2, &green).build());
    s.settle(Duration::from_millis(300));
    assert_eq!(s.comp.background_pixel(MAIN), None);
    s.show(MAIN, 2);
    s.wait_colour(MAIN, Some(GREEN));
    assert_eq!(s.comp.background_pixel(SIDE), None);
    s.show(MAIN, 1);
    s.wait_colour(MAIN, None);
}

#[test]
fn a_missing_image_shows_its_colour() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.jpg");
    let config = builder()
        .background("#102030")
        .wallpaper_with(Wallpaper::new(missing.to_str().unwrap()).color("#c0a080"))
        .workspace_wallpaper(2, "/nonexistent/also-missing.png")
        .build();
    let mut s = Session::start(dir, &config);
    s.wait_colour(MAIN, Some([0xc0, 0xa0, 0x80]));
    s.show(MAIN, 2);
    s.wait_colour(MAIN, Some([0x10, 0x20, 0x30]));
}

#[test]
fn a_later_output_gets_a_surface() {
    let dir = tempfile::tempdir().unwrap();
    let red = solid(dir.path(), "red.png", RED, ImageFormat::Png);
    let mut s = Session::start(dir, &builder().wallpaper(&red).build());
    s.wait_colour(MAIN, Some(RED));
    s.comp
        .add_output(&OutputSpec::new("HDMI-A-2", 800, 600).at(0, 720));
    s.wait_colour("HDMI-A-2", Some(RED));
}

/// 1919x1079 pixels: the shm pool rounds that buffer up to 64 bytes.
#[test]
fn it_shows_when_the_image_is_smaller_than_its_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let red = solid(dir.path(), "red.png", RED, ImageFormat::Png);
    let mut s = Session::start(dir, &builder().wallpaper(&red).build());
    let output = OutputSpec::new("HDMI-A-2", 1371, 771);
    s.comp.add_output(&output.at(0, 720).scale(1.4));
    s.wait_colour("HDMI-A-2", Some(RED));
    assert_eq!(
        s.comp.background_buffer_size("HDMI-A-2"),
        Some((1919, 1079))
    );
}

#[test]
fn an_idle_session_and_the_same_image_commit_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let red = solid(dir.path(), "red.png", RED, ImageFormat::Png);
    let blue = solid(dir.path(), "blue.png", BLUE, ImageFormat::Png);
    let config = builder()
        .wallpaper(&red)
        .workspace_wallpaper(2, &blue)
        .build();
    let mut s = Session::start(dir, &config);
    s.wait_colour(MAIN, Some(RED));
    s.wait_colour(SIDE, Some(RED));
    s.settle(Duration::from_millis(300));
    let before = (
        s.comp.background_buffer_id(MAIN),
        s.comp.background_buffer_id(SIDE),
    );
    s.act(&[Action::CycleLayout]);
    s.show(MAIN, 3);
    s.settle(Duration::from_secs(2));
    assert_eq!(
        (
            s.comp.background_buffer_id(MAIN),
            s.comp.background_buffer_id(SIDE),
        ),
        before
    );
}
