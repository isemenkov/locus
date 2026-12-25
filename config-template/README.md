# Locus user config

Your Locus configuration is this small Rust crate: `src/main.rs` builds a
`Config` and hands it to `locus::run`, and the binary it produces is your
compositor.

```sh
cp -r config-template ~/.config/locus
cd ~/.config/locus
cargo test            # validates the config: bad rules, keys, names
cargo build --release # target/release/my-locus is your compositor
```

`cargo test` runs `config_is_valid`, which reports every problem at once,
each pointing at the builder call it is about:

```
error[unclaimed_scratchpad]: scratchpad `term` can never get a window: no rule assigns windows to it
  --> src/main.rs:20:10
```

Start from `locus::default_config()` instead of `Config::builder()` if you
only want to change a few things; its fields are plain data.

The dependency names the `v0.11.0` tag. To follow untagged versions,
point it at a branch or a local checkout instead:

```toml
locus = { git = "https://github.com/isemenkov/locus", branch = "master" }
# or
locus = { path = "/path/to/locus/crates/locus" }
```

The bar is a separate program, `locus-bar`, which the compositor starts
and restarts. Install the one built from the same Locus version as your
config crate: a bar speaking another IPC protocol refuses to start
(`error[bar_incompatible]`).

```sh
cargo install --git https://github.com/isemenkov/locus --tag v0.11.0 locus-bar
```

Locus finds it through `LOCUS_BAR`, next to your compositor binary, or on
`PATH`.

The template's bar uses icons from a [Nerd Font](https://www.nerdfonts.com)
("JetBrainsMono Nerd Font"); without one installed the bar falls back to
"JetBrains Mono", then `monospace`, and the icons show as boxes. Every
widget's defaults are plain ASCII (`BAT`, `VOL`, `WIFI`), so dropping the
`icons` lines works with any font. Icons (every `{icon}` value whatever
its characters, workspace icons, Nerd Font and emoji characters typed
into a format or printed by a script, tray icons) are drawn at
`style.icon_size` pixels, the template's 18 against 12 for text; a
widget's own `style.icon_size` overrides it, and `None` draws glyphs at
the text size and tray icons at the bar's height less padding. Widgets
with state formats size each state's icons on their own with
`icon_size_<state>` beside `format_<state>` (`volume` and `microphone`
`icon_size_muted`, `battery` `icon_size_charging` and `icon_size_full`,
`network` `icon_size_wifi`, `icon_size_ethernet`, `icon_size_other` and
`icon_size_disconnected`, `bluetooth` `icon_size_none` and
`icon_size_off`); `layout` takes `icon_sizes` by layout and
`keyboard_layout` `icon_sizes` by short name. The template's volume
and microphone icons are 17 and their muted icons 18.

Widgets hide while their source is missing (no battery, no adapter, no
player) or their format is empty. `hide_<state>` options hide them in
a state too: `bluetooth` `hide_disconnected` (nothing connected) and
`hide_off`, `battery` `hide_full` (full, or plugged in and not
charging), `network` `hide_disconnected`, `volume` and `microphone`
`hide_muted`, `mpris` `hide_paused`.

`layout` shows the active layout's `{name}`, its `{icon}` or both;
`keyboard_layout` the keyboard's layout as `{short}` (its entry in
`keyboard.layout`), `{name}` (xkb's) or `{icon}` (from its `icons` map
by short name; the template maps `us` and `ua` to their flag emoji,
which need an emoji font such as Noto Color Emoji). A click or the wheel on `keyboard_layout` switches
layouts, as `Action::NextKeyboardLayout` and `PrevKeyboardLayout` do
from a binding.

The bar reads its data directly, no scripts involved: `cpu`, `memory`,
`temperature` (`sensors` picks hwmon sensors by label, as `sensors`
prints them, or by chip name) and `net_speed` poll `/proc` and `/sys`
every `interval_ms`; `bluetooth` follows BlueZ, `microphone` the
PipeWire default source. Each widget in `left`, `center` and `right`
carries its own options (`WidgetConfig::Cpu(CpuOptions { .. })`), so a
kind can be listed more than once: the template's date and time are two
`clock`s with different formats. Text formats use `{placeholder}`s,
checked by `cargo test`; each widget's documentation lists its own.

`ipc_text` widgets show what scripts set over IPC:
`locusctl bar-text mode resize` sets the `mode` widget, `locusctl bar-text
mode` clears it. `custom_script` widgets show the last line a command
printed, either continuously or re-run every `interval_ms`.

`locus-bar` is built with two default features: `pipewire` (the volume
and microphone widgets; needs `libpipewire-0.3` headers and `libclang` to
build) and `dbus` (network, Bluetooth, MPRIS and tray). Without one, its widgets stay hidden:

```sh
cargo install --git https://github.com/isemenkov/locus --tag v0.11.0 locus-bar \
    --no-default-features --features dbus
```

Locus needs Rust 1.99 or newer.

## Wallpaper

The wallpaper is drawn by `locus-wallpaper`, another separate program the
compositor starts (before autostart) and restarts, only when the config
names an image. Install it from the same Locus version, like the bar
(`error[wallpaper_incompatible]` otherwise); Locus finds it through
`LOCUS_WALLPAPER`, next to your compositor binary, or on `PATH`.

```sh
cargo install --git https://github.com/isemenkov/locus --tag v0.11.0 locus-wallpaper
```

`.wallpaper(path)` sets the image of every workspace; `path` is absolute
or starts with `~/`, a JPEG, PNG or WebP. A workspace can have its own,
shown on whichever output shows that workspace, with a mode (`Fill`, the
default, `Fit`, `Stretch`, `Center`, `Tile`, as swaybg's `-m`) and a
colour for the area the image leaves uncovered:

```rust
Config::builder()
    .wallpaper("~/.config/wallpaper/wallpaper.jpg")
    .workspace_wallpaper(SPOTIFY, "~/.config/wallpaper/spotify.png")
    .workspace_wallpaper_with(
        SECURITY,
        Wallpaper::new("~/.config/wallpaper/lock.png")
            .mode(WallpaperMode::Fit)
            .color("#000000"),
    )
```

An image that cannot be read is logged once and its outputs show the
colour (else `.background(..)`). Do not also autostart `swaybg`: two
wallpaper programs stack their surfaces and the later one wins.

## Polkit agent

Locus registers its own polkit agent, `locus-polkit`, another separate
program the compositor starts and restarts: when something asks for an
administrator's password (`pkexec`, `systemctl`, a package manager)
every output dims and the focused one asks for it; the typed characters
are never shown. Install it from the same Locus version, like the bar:

```sh
cargo install --git https://github.com/isemenkov/locus --tag v0.11.0 locus-polkit
```

Do not also autostart another agent (`lxqt-policykit-agent`,
`polkit-gnome`): only one can serve a session. To keep another agent,
turn Locus's off with
`.polkit(locus::config::Polkit::new().enabled(false))`.

## Passwords and keyrings

Apps that keep a login or token through libsecret (Chromium and Electron
apps, `secret-tool`, Python `secretstorage`) need a Secret Service.
Locus has its own, `locus-secrets`, another separate program the
compositor starts and restarts. Install it from the same Locus version,
like the bar:

```sh
cargo install --git https://github.com/isemenkov/locus --tag v0.11.0 locus-secrets
```

It keeps secrets in encrypted keyrings under
`~/.local/share/locus/keyrings/`. The first app that stores a secret
opens a card asking for a password for the new `login` keyring (typed
twice; it cannot be empty). After each login the first app that needs a
secret asks for that password on the same card as the polkit agent,
naming the program that asks. Locking the screen locks the keyrings
again; to keep them open, use
`.secrets(locus::config::Secrets::new().lock_on_session_lock(false))`.
Autostarted apps wait for it at session start, at most a second.

By default (`SecretsMode::Auto`) it gives way to a keyring you already
have: it does not start when another program owns the Secret Service
name or D-Bus can start one (gnome-keyring, KWallet, oo7-daemon
installed), so your secrets stay where they are. The log says which
(`secrets_service_exists` or `secrets_service_activatable`, naming the
program or its D-Bus service file). `SecretsMode::Always` gives way only
to a running one. KeePassXC takes the name only after it starts, so with
its Secret Service integration turned on, turn Locus's off:

```rust
Config::builder()
    .secrets(locus::config::Secrets::new().mode(locus::config::SecretsMode::Off))
```

## Screen sharing, locking and idle

Screenshots (`grim`) and recording (`wf-recorder`) work out of the box.
Screen sharing in browsers and OBS goes through
`xdg-desktop-portal-wlr`; Locus names itself `locus` in
`XDG_CURRENT_DESKTOP`, so the portal reads `locus-portals.conf`. Until
packages install it, copy the one from the Locus repository:

```sh
mkdir -p ~/.config/xdg-desktop-portal
cp dist/locus-portals.conf ~/.config/xdg-desktop-portal/
```

On a real session Locus exports `WAYLAND_DISPLAY`, `XDG_CURRENT_DESKTOP`,
`XDG_SESSION_TYPE`, `LOCUS_SOCKET` and, with X11 apps on, `DISPLAY` to the
D-Bus and systemd activation environment when it starts, so the portal
finds it.

The portal asks what to share with a menu program: install one of
`wmenu`, `wofi`, `rofi`, `bemenu`, `mew` or `fuzzel` and it lists your
monitors and windows. When an app asks for monitors only, it runs `slurp`
if installed and you click the monitor. A shared window is shown alone,
without what covers it, and keeps updating on a hidden workspace or in a
closed scratchpad. Locking the screen freezes the picture until you
unlock. After updating Locus, log in again (or restart the portal) so the
portal sees what the new version offers.

Locking and blanking are left to `swaylock` and `swayidle`, e.g. as an
autostart command:

```sh
swayidle -w \
    timeout 300 'swaylock -f' \
    timeout 600 'locusctl action power-outputs off' \
        resume 'locusctl action power-outputs on' \
    before-sleep 'swaylock -f'
```

Any key or pointer motion turns the outputs back on by itself; a crashed
`swaylock` leaves the session locked until you run it again.

## X11 apps

X11-only programs (Steam, Wine games, older Electron and JetBrains
builds, `xterm`) run through
[`xwayland-satellite`](https://github.com/Supreeeme/xwayland-satellite)
0.7 or newer, with Xwayland installed. Locus reserves an X display
(`:0` or the first free one) when it starts and gives every program it
spawns `DISPLAY`; satellite itself starts only when the first X11 program
connects, so sessions without X11 programs pay nothing.

Locus looks for `LOCUS_XWAYLAND_SATELLITE`, then `xwayland-satellite` on
`PATH`. Without it, or with a version that lacks `-listenfd`, the session
runs without `DISPLAY`. `locusctl debug state` shows the display, whether
satellite is running and how many windows are X11 windows.

To not reserve an X display at all:

```rust
Config::builder()
    .xwayland(false)
```

## Starting Locus from a display manager

`cargo xtask install` in a Locus checkout builds `locus`, `locus-bar`,
`locus-wallpaper`, `locus-polkit`, `locus-secrets`, `locus-greeter`, `locus-lock` and `locusctl` in release and installs them with the
`locus-session` launcher, the session entry and the portals file (`--prefix`, default
`/usr/local`; `--destdir` for packaging):

```sh
cargo xtask install --destdir "$PWD/pkg"   # builds as you, lays out pkg/usr/local
sudo cp -a pkg/usr/local/. /usr/local/
```

GDM, SDDM and other display managers then list "Locus". The launcher
starts `$LOCUS_BIN` if set, else your compiled config
(`~/.config/locus/target/release/my-locus`), else the installed `locus`;
it starts a D-Bus session bus when there is none and sends the output to
the journal (`journalctl --user -t locus`), or to
`$XDG_RUNTIME_DIR/locus.log` without systemd.

Locus also has a login screen of its own for greetd, `locus-greeter`. It
takes this config's look, keyboard, input and outputs, and no other part
of it. The Arch package turns it on; the checkout's `README.md` tells how
to set it up otherwise.

## Reporting a bug

A session can record every window-management event so the bug replays
without your setup:

```sh
LOCUS_RECORD=/tmp/locus.jsonl locus-session   # or your my-locus binary
```

Reproduce the problem and quit (Super+Shift+E in the default config).
The log holds window titles; strip them before attaching it:

```sh
cargo xtask replay /tmp/locus.jsonl --redact /tmp/locus-redacted.jsonl
```

`replay` also tells you whether the log reproduces the session
(`replayed N events, M checkpoints equal`). `locusctl debug frames` shows
frame times and damage per output when the problem is slowness.
