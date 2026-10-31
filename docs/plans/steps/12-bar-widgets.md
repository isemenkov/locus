# Step 12 Implementation Plan — Bar system widgets

Detailed plan for the bar's system widgets and their providers, per
[roadmap.md](../../roadmap.md). Builds on
[step 11](11-bar-engine.md) (its deviations table is the
baseline). Background: [README.md](../../architecture/README.md) sections 1 (bar
widget list), 2 (only `bar` touches D-Bus/PipeWire/sysfs; `xtask deps`),
11 (IPC, subscriptions), 12 (providers as calloop sources, zbus on its own
thread, no polling shell-outs, no tokio), 13 (error codes) and 14 (PNG
paint snapshots).

## Scope recap

Today `AnyWidget::Later` turns `clock`, `battery`, `volume`, `network`,
`tray`, `mpris`, `custom_script` and `ipc_text` into zero-width widgets,
and the default config puts four of them on every bar. The bar's model is
only the compositor snapshot, and a click can only produce compositor
`Action`s. Step 12 makes every configured widget real:

- **Schema** (`locus-config`): per-kind options for the new widgets
  (formats, icons, thresholds, click commands), behind `#[serde(default)]`;
  extra fields on the `CustomScript` and `IpcText` variants; validation of
  format strings, placeholders and intervals.
- **IPC** (`locus-ipc`, `locus-compositor`, `locusctl`): `ipc_text` needs
  somewhere to set text. New requests `set_bar_text` / `bar_texts`, topic
  `bar_text`, event `bar_text_changed`; the compositor keeps the values so
  a restarted bar gets them back. `locusctl bar-text NAME [TEXT]`.
- **Engine** (`locus-bar`, pure part): `SystemState` next to the snapshot,
  a `View` handed to widgets, a `Click` type wider than `Action`, a
  placeholder formatter, eight widgets, tray icon pixmaps.
- **Providers** (`locus-bar`, imperative part): clock timer, sysfs battery
  (timer + uevent), PipeWire volume (its loop fd as a calloop source),
  child-process scripts, `ipc_text` on the existing IPC connection, and one
  zbus thread for NetworkManager, MPRIS and the StatusNotifierItem tray.

Out of scope: tray context menus (`com.canonical.dbusmenu` needs
`xdg_popup` on layer surfaces, which the compositor gets in step 14; the
tray sends `ContextMenu` to the item and leaves menus to items that draw
their own), tooltips and any other popup, notifications, rich script
output (JSON lines, colours per line), a network fallback without
NetworkManager, bluetooth/brightness/CPU/memory widgets (`custom_script`
covers them), per-widget redraw damage (the whole surface is still
damaged), theming from the system.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Model split | `BarModel` gains `system: SystemState { clock, battery, volume, network, tray, mpris, scripts: Vec<Option<String>>, texts: BTreeMap<String, String>, generation: u64 }`. Providers apply updates through `SystemState::apply(SystemUpdate) -> bool` (false when nothing changed, so `generation` only moves on a real change). Widgets get `View { output: &OutputView, system: &SystemState }`. | System data is the same on every output; keeping it out of `OutputView` keeps the per-output comparison cheap and step 11's view tests unchanged. |
| Redraw | A surface records `(OutputView, width, scale, generation)` of its committed buffer; it redraws when any differs. | Same "idle session commits nothing" rule as step 11; a generation counter avoids comparing tray pixmaps byte for byte. |
| Clicks | `Widget::hit(view, cx, span, x, button: Button { Left, Middle, Right })` and `scroll(…, steps)` return `Vec<Click>`, `enum Click { Wm(Action), Volume(VolumeCommand), Mpris(MprisCommand), Tray(TrayCommand), ToggleClock(usize) }`. The engine prepends `FocusOutput` only when the list contains a `Wm` click and the output is unfocused (as step 11). Configured click commands become `Click::Wm(Action::Spawn(cmd))`, so spawned programs open on the clicked output with the compositor's environment. Step 11 widgets map right/middle to nothing. | Most system clicks are not compositor actions; one return type keeps hit-testing in one place. |
| Click commands | Shared `ClickCommands { left, middle, right: Option<Command>, scroll_up, scroll_down: Option<Command> }` in every system widget's options and on the `CustomScript` / `IpcText` variants. A set command replaces the built-in action for that button. | Covers "open pavucontrol on right click" and script widgets with one mechanism and no shell-outs from the bar itself. |
| Formats | One placeholder syntax for every text widget: `{name}` and `{{`/`}}` escapes, implemented in `engine/format.rs` (pure). Each widget declares its placeholder set; `validate()` rejects unknown placeholders and unbalanced braces. | One small formatter instead of eight ad hoc ones; mistakes fail at `cargo test config_is_valid`, not as odd text. |
| Icons | Icon placeholders pick from per-widget `icons: Vec<String>` lists by level (battery/volume percent, wifi strength), split into equal bands. Defaults are plain ASCII (`BAT`, `VOL`, `MUTE`, `WIFI`, `ETH`, `OFF`) so the default `monospace` stack renders them; the template shows Nerd Font glyphs. | Works with no icon font installed; users opt into glyph fonts. |
| Validation errors | New `ConfigErrorKind::InvalidWidget { widget, field, value, expected }` (code `bar_widget`): unknown placeholder, unbalanced braces, bad clock format (checked by formatting a fixed date with `jiff`), unknown time zone name, `interval_ms == 0`, `step == 0`, `max < step`, `warning < critical`, empty icon list, duplicate `ipc_text` names in one bar, `ipc_text` name not `[a-z0-9_-]{1,64}`. | §8 loud errors at load, named by widget and field; separate from `bar_style` (layout numbers). |
| Clock | `ClockOptions { format = "%a %d %b  %H:%M", alt_format: Option<String>, timezone: Option<String>, commands }`, `jiff` strtime. Left click toggles `alt_format` (bar-local, per clock instance). Timer: a calloop `Timer` re-armed each tick to the next wall-clock boundary of the format's finest unit (second if it contains `%S`, `%T`, `%s`, `%r`, `%X`, else minute). | The minute default redraws once a minute. Re-arming from `now` each tick limits drift and suspend skew to one period. |
| `jiff` in `locus-config` | `jiff` with `default-features = false, features = ["std"]` in `locus-config` (format and fixed-offset checks only; time zone names checked by the bar at startup → `bar_config`); `locus-bar` uses `jiff` with `tz-system` + `tzdb-bundle-platform`. | Pure crate stays free of file I/O; `jiff` is not on the forbidden list and is MIT/Unlicense. |
| Battery | `providers/sysfs.rs`: root `/sys/class/power_supply` (injectable for tests). Supplies with `type = Battery` and `scope != Device` (no mouse batteries); `device: Option<String>` selects one, else all are combined by energy (`energy_*`, else `charge_* × voltage`). Status from `status`; time left/to full from `energy_now / power_now` (or `charge_now / current_now`), absent when the rate is 0. `mains` online from `type = Mains`. Re-read on a 30 s calloop timer and on a `NETLINK_KOBJECT_UEVENT` socket (`rustix`) filtered on `SUBSYSTEM=power_supply`. No battery → widget hidden. | §12 "sysfs on uevent/timer". Many batteries emit no uevent on capacity change, so the timer stays; plug/unplug shows at once via uevent. |
| Battery options | `format = "{icon} {percent}%"`, `format_charging = "{icon} {percent}% +"`, `format_full = "{icon} full"`, placeholders `icon percent time status`; `icons`; `warning = 20`, `critical = 10` (percent; warning → `accent`, critical while discharging → `urgent`). | Common waybar/i3status shape. |
| Volume | `providers/pipewire.rs` behind the `pipewire` feature (default on): `pipewire` 0.10 on the bar's thread; its loop fd is a calloop `Generic` source, each wakeup runs `loop.iterate(0)`. Tracks `default` metadata `default.audio.sink` → that node's `Props` (`channelVolumes`, `mute`). Shown percent = cube root of the linear volume × 100 (pactl/wpctl convention). Writes: `Props` on the node; if WirePlumber reverts it on ALSA sinks, write the device's `Route` param instead (see risks). PipeWire gone → widget hidden, reconnect after 1 s doubling to 30 s. | §12 "volume listens to PipeWire" as a calloop source: no thread, and pipewire-rs objects are `!Send` anyway. |
| Volume options | `format = "{icon} {percent}%"`, `format_muted = "MUTE"`, placeholders `icon percent`; `icons`; `step = 5`, `max = 100` (percent). Left click → toggle mute, wheel → ±`step` clamped to `[0, max]`. | Defaults match pavucontrol's behaviour. |
| D-Bus thread | `providers/dbus/` behind the `dbus` feature (default on): `zbus` 5 with its `async-io` executor on one thread, started only if a network, mpris or tray widget is configured. Out: `calloop::channel::Sender<SystemUpdate>`. In: an `async-channel` of `DbusCommand`s. Connections come from `DbusAddresses { session, system }`, read from the environment in `main` and passed in, so tests point them at a private bus. A bus that cannot be reached hides its widgets (`warn!` once) and is retried every 30 s. | §12: zbus needs an executor; keeping it on its own thread keeps tokio out and the bar's loop non-blocking. |
| Network | NetworkManager on the system bus: `PrimaryConnection` → `Type`, `Id`; for `802-11-wireless` the device's `ActiveAccessPoint` → `Ssid`, `Strength`; `Connectivity`. Updates from `PropertiesChanged`. Options `format_wifi = "{icon} {ssid}"`, `format_ethernet = "ETH"`, `format_other = "{name}"`, `format_disconnected = "OFF"`, placeholders `icon ssid strength name`; `icons` for strength. No NetworkManager → hidden. | Covers the common desktop; a netlink fallback is out of scope. |
| MPRIS | Watch `NameOwnerChanged` for `org.mpris.MediaPlayer2.*`; per player `PlaybackStatus`, `Metadata` (`xesam:title`, `xesam:artist`), `CanGoNext/Previous`. Shown player: the one most recently switched to `Playing`, else the most recently appeared; `ignore: Vec<String>` drops players by bus-name suffix. Options `format = "{status} {artist} - {title}"`, placeholders `status artist title player`; shrinkable like the title. Left click → `PlayPause`, wheel → `Next`/`Previous`. No player → hidden. | The usual "show what's playing" behaviour without a player picker popup. |
| Tray | StatusNotifierItem: own `org.kde.StatusNotifierWatcher` when free (else use the running one), register `org.kde.StatusNotifierHost-<pid>`. Items: `Id`, `Title`, `Status` (`Passive` hidden unless `show_passive`), `IconName`/`IconPixmap`, `AttentionIcon*`, `IconThemePath`, `ItemIsMenu`; refetch on `NewIcon`/`NewStatus`/`NewTitle`. Order: registration order. Clicks: left → `Activate(0,0)` (or `ContextMenu` when `ItemIsMenu`), middle → `SecondaryActivate`, right → `ContextMenu(0,0)`, wheel → `Scroll(delta, "vertical")`. | §1 tray widget. Coordinates mean nothing to a layer client; items that open their own menu still work. dbusmenu waits for step 14 popups. |
| Tray icons | Resolved on the D-Bus thread so the bar thread never touches files: `IconPixmap` (ARGB32 big-endian) → pick the smallest size ≥ the icon's physical size, else the largest; convert to premultiplied RGBA. `IconName` → `freedesktop-icons` lookup (theme `tray.icon_theme`, default `hicolor`, plus `IconThemePath`), PNG decoded by `tiny-skia`, SVG by `resvg` (if its `tiny-skia` matches ours, else SVG names fall back to the item's `Title` initial). Cached by (name or pixmap hash, size). Sent as `TrayIcon { width, height, rgba: Arc<[u8]> }`. Size = bar height − 2 × padding, re-resolved when the scale changes. | Icon lookup and SVG rasterising are slow file work; keep them off the drawing thread. |
| Scripts | `providers/script.rs`: `std::process::Command` (stdin null, stdout piped, stderr inherited), stdout fd as a calloop `Generic` source, one `read` per wakeup, lines split by a pure `LineSplitter` (1 KiB cap, longer lines cut). Continuous (no `interval_ms`): every line is an update; exit 0 keeps the last text; any other exit restarts with step 11's backoff (1 s doubling to 30 s, reset after 60 s alive), moved to a pure `Backoff` in the bar crate. Interval: run every `interval_ms` from start; the last line at exit is the text; a run still alive at the next tick skips it (`warn!` once). Children are killed and reaped on drop; a crashed bar closes the pipe, so a continuous script dies on its next write. | §12 "only `custom_script` spawns processes"; no `unsafe` `pre_exec`/`PR_SET_PDEATHSIG`. |
| `ipc_text` (wire) | `Request::SetBarText { name, text: Option<String> }` (`None` clears) → `Ok`; `Request::BarTexts` → `Message::BarTexts { texts: BTreeMap<String, String> }`; `Topic::BarText`; `Event::BarTextChanged { name, text: Option<String> }`. Limits: name `[a-z0-9_-]{1,64}`, text ≤ 1 KiB, 64 names; violations → `invalid_request` with the rule named. Additive: no `PROTOCOL_VERSION` bump (step 11 precedent; the bar already logs and skips lines it cannot decode). | Scripts and keybinding helpers set text with `locusctl bar-text mode resize`; the compositor is the only process that outlives a bar restart. |
| `ipc_text` (compositor) | `ipc_server.rs` keeps the map (not `wm`: it is not window state, so it stays out of `StateSnapshot`), broadcasts on change only. `ipc_text` widgets show nothing while their name is unset. The bar's provider sends `subscribe [all]`, then `state` and `bar_texts`. | Same subscribe-then-query race-freedom as the state. |
| `locusctl` | `locusctl bar-text NAME TEXT…` (joined by spaces), `locusctl bar-text NAME` clears, `locusctl bar-texts [--json]`. | Every request reachable from the CLI, like actions. |
| Features | `locus-bar` features `pipewire` and `dbus`, both default; without one its widgets are hidden and `info!` once at startup names the missing feature. `xtask ci` builds `--all-features` (dev container has `libpipewire-0.3-dev` and `libclang`) and `--no-default-features`. | A machine without PipeWire headers can still build the bar. |
| Dependencies | Workspace: `jiff = "0.2"`, `zbus = { version = "5", default-features = false, features = ["async-io"] }`, `async-channel = "2"`, `pipewire = "0.10"`, `freedesktop-icons = "0.4"`, `resvg = "0.48"` (if its `tiny-skia` is 0.12), `rustix` (`net`, already in the tree via sctk). Patch versions pinned at implementation. Only `locus-bar` (and `jiff` in `locus-config`) use them. | All MIT / Apache / Unlicense-or-MIT, within `deny.toml`; `xtask deps` already lists `zbus`/`pipewire*` as forbidden for pure crates only. |

## Files created / modified

```
Cargo.toml                          jiff, zbus, async-channel, pipewire, freedesktop-icons, resvg in [workspace.dependencies]
deny.toml                           only if new advisories/duplicates need recorded reasons
docker/dev/Dockerfile               dbus-daemon (tests' private bus)
crates/locus-config/
  Cargo.toml                        jiff (std only)
  src/bar.rs                        ClockOptions, BatteryOptions, VolumeOptions, NetworkOptions,
                                    TrayOptions, MprisOptions, ClickCommands; CustomScript/IpcText
                                    gain style + commands (serde default)
  src/format.rs                     placeholder parser shared with the bar (pure)
  src/validate.rs                   widget checks
  src/error.rs                      InvalidWidget (code `bar_widget`)
  tests/…                           error snapshots, default wire format, old forms still parse
crates/locus-ipc/
  src/request.rs                    SetBarText, BarTexts; Topic::BarText
  src/message.rs                    Message::BarTexts, Event::BarTextChanged
  tests/…                           schema snapshots, round-trip proptest covers the new forms
crates/locus-compositor/
  src/ipc_server.rs                 bar text map, limits, broadcast
  tests/ipc_bar_text.rs             set/clear/limits/broadcast/survives reconnect
crates/locusctl/src/…               bar-text, bar-texts
crates/locus-bar/
  Cargo.toml                        features pipewire, dbus; new deps
  src/model.rs                      SystemState, SystemUpdate, View
  src/engine/format.rs              placeholder rendering, icon bands
  src/engine/paint.rs               Click, Button, generation-aware redraw inputs, tray image drawing
  src/widgets/{clock,battery,volume,network,tray,mpris,script,ipc_text}.rs
  src/widgets/mod.rs                AnyWidget variants; Later removed
  src/providers/clock.rs            next-boundary timer
  src/providers/sysfs.rs            battery read, uevent socket
  src/providers/pipewire.rs         loop fd source, default sink, Props/Route writes
  src/providers/script.rs           runner, LineSplitter
  src/providers/backoff.rs          Backoff (moved logic from bar_supervisor's shape)
  src/providers/locus_ipc.rs        bar_texts after state, BarTextChanged → SystemUpdate
  src/providers/dbus/{mod,network,mpris,tray,icons}.rs
  src/transport/layer_shell.rs      providers wired into the loop; middle/right buttons; Click dispatch
  tests/format.rs                   placeholders, icon bands, proptest
  tests/sysfs.rs                    fixture trees
  tests/script.rs                   LineSplitter, Backoff, one real sh script
  tests/clock.rs                    next boundary table, alt toggle
  tests/volume.rs                   cubic conversion, step/clamp, mute (pure)
  tests/dbus.rs                     private dbus-daemon with fake NM, MPRIS, SNI services
  tests/model.rs                    click tables for the new widgets
  tests/paint.rs                    PNG snapshots of the new widgets
  tests/session.rs                  ipc_text + custom_script end to end
config-template/src/main.rs         system widgets example (Nerd Font icons, click commands)
config-template/README.md           fonts, features
xtask/src/main.rs                   ci: also --no-default-features build of locus-bar
```

Modified docs: `ARCHITECTURE.md` §1 (tray menus deferred), §11 (`set_bar_text`,
`bar_texts`, topic `bar_text`, `locusctl bar-text`), §12 (`SystemState`,
`View`, `Click`, providers as actually wired: PipeWire on the loop, zbus
thread, icon work on that thread, scripts, features), §13 (`bar_widget`),
§14 (bar provider tests, private dbus-daemon); `implementation-plan.md`
(step 12 status; step 14 gains layer-surface popups → tray menus).

---

## Phase A — Schema: config, IPC, compositor text store

Option structs with defaults, `ClickCommands`, `format.rs` parser,
`InvalidWidget`; IPC request/message/topic/event; `ipc_server.rs` store;
`locusctl` spelling. Tests: one per `bar_widget` rule (unknown placeholder,
unbalanced brace, bad clock format, `interval_ms == 0`, `step == 0`,
`max < step`, `warning < critical`, empty icons, duplicate and invalid
`ipc_text` names); default `BarConfig` wire snapshot updated; step 11's
unit-variant config (`"clock"`, `{"custom_script":{"command":…}}`) still
parses; the default config and the template still validate; IPC schema
snapshots for the four new forms; `set_bar_text` then `bar_texts` returns
it, `None` clears, over-limit name/text/count → `invalid_request` naming
the rule, an unchanged value broadcasts nothing, a subscriber to
`bar_text` gets `bar_text_changed`, a second connection after the first
closed still reads the values; `locusctl bar-text mode resize` sends
`{"name":"mode","text":"resize"}`, without text sends `null`.

## Phase B — Engine: model, clicks, formatter, widgets (pure)

`SystemState`/`SystemUpdate`/`View`, `Click`/`Button`, `engine/format.rs`,
eight widgets painting from `SystemState`, tray pixmap drawing (scaled
with `tiny-skia` bilinear if the pixmap is not the requested size).
Tests: `format.rs` (every placeholder, escapes, icon bands at the edges
0/100 and band boundaries, proptest: rendering never panics and has no
`{`/`}` left for valid templates); `model.rs` click tables (volume
left → `ToggleMute`, wheel → ±step; mpris left → `PlayPause`; tray
left/middle/right/wheel per item span, `ItemIsMenu` → `ContextMenu`;
clock left toggles; a configured `right` command → `[FocusOutput, Spawn]`
on an unfocused output, `[Spawn]` on a focused one; no `FocusOutput`
before non-`Wm` clicks; step 11 widgets: middle/right → nothing);
`SystemState::apply` returns false and keeps `generation` for a repeated
identical update; paint PNG snapshots (scale 1, fixture font): clock,
battery at 80/15/5 % discharging and charging and full, volume 40 % and
muted, network wifi/ethernet/disconnected, tray with three items (one
`NeedsAttention`, one `Passive` hidden), mpris playing and paused with a
long title truncated, script text, ipc text, hidden widgets leave no gap;
tray at scale 2.

## Phase C — Local providers: clock, battery, scripts, IPC text

`providers/clock.rs`, `sysfs.rs`, `script.rs`, `backoff.rs`; the IPC
provider asks `bar_texts`. Tests: clock next-boundary table (`%H:%M` at
`12:00:59.5` → 0.5 s; `%T` → next second; time zone option applied;
`alt_format` toggle); `sysfs.rs` on tempdir trees (one battery
discharging with `energy_*`, charging with `charge_*` + `voltage_now`,
full, two batteries combined by energy, `power_now = 0` → no time, a
`scope = Device` mouse ignored, `device = "BAT1"` selects, no battery →
hidden, unreadable file → previous value kept and `debug!`); uevent
parsing from recorded datagrams (power_supply change accepted, other
subsystems ignored); `LineSplitter` (partial lines across reads, CRLF,
over-cap line cut, no trailing newline at EOF); `Backoff` (1, 2, 4 … 30 s,
reset after 60 s alive); one real script per mode in a tempdir (`printf
'a\nb\n'` → `b`; interval script run twice; exit 1 restarts); IPC provider
against the scripted server: `subscribe`, `state`, `bar_texts` in order,
`bar_text_changed` updates `texts`, disconnect clears them.

## Phase D — PipeWire volume

`providers/pipewire.rs` behind `pipewire`. Tests (pure, no daemon):
linear ↔ percent (cube root) round trip, `±step` clamped to `[0, max]`,
mute toggle from either state, `channelVolumes` with different channels
→ shown as their maximum, set keeps the channel balance. The live path is
checked by hand (phase G): no PipeWire daemon in CI.

## Phase E — D-Bus thread: network, MPRIS, tray

`providers/dbus/` behind `dbus`: thread start/stop, address injection,
the three services, icon resolution. Tests (`tests/dbus.rs`): each test
starts `dbus-daemon --session --print-address` with a tempdir config
(required in the dev container; natively the test fails naming the
missing binary instead of skipping), and serves fakes with zbus
`#[interface]`s: fake NetworkManager (wifi with SSID and strength →
update; switching to ethernet → update; daemon gone → hidden);
two fake MPRIS players (the one switched to `Playing` is shown, the other
taking over when it plays; `ignore` drops one; `PlayPause` command reaches
the fake); tray (the bar owns the watcher when none runs; an item
registers and its pixmap icon arrives converted; `NewStatus` to
`NeedsAttention` updates; item disappearing from the bus removes it;
`Activate`/`SecondaryActivate`/`ContextMenu`/`Scroll` reach the fake;
an existing watcher is used instead of claimed). Icon unit tests: ARGB
big-endian → premultiplied RGBA, size pick, `IconName` resolved from an
`IconThemePath` tempdir with a PNG, missing name → `Title` initial.

## Phase F — Wiring and end to end

Providers registered in `transport/layer_shell.rs` only for configured
kinds; middle/right buttons; `Click` dispatch (IPC for `Wm`, PipeWire
commands, `DbusCommand`s, clock toggle); generation-aware redraw.
Tests: `session.rs` extended — a hand-off with `ipc_text "mode"` and a
`custom_script` printing one line: the bar commits a new buffer after the
script line and after a `set_bar_text`, none while idle, and a click on
a `custom_script` with a `left` command makes the compositor spawn it
(the command touches a file in the tempdir). `locus-bar
--no-default-features` builds and paints volume/network/tray/mpris as
hidden.

## Phase G — Manual check and docs

Nested session: default config shows clock, battery (laptop), volume,
tray; clock flips the minute on time; plugging the charger changes the
battery text at once; volume keys or `wpctl set-volume` move the volume
widget, wheel over it changes the volume, click mutes, the change sticks
(pavucontrol agrees); `nm-applet`/`blueman-applet`/a Qt app (e.g.
KeePassXC) appear in the tray, left click activates, attention status
recolours; Spotify/mpv(+mpris)/Firefox media show in mpris, click
pauses, wheel skips; disconnecting wifi updates network; `locusctl
bar-text mode resize` shows and `locusctl bar-text mode` clears; a
continuous script and an interval script update; `pkill locus-bar` →
the bar comes back with the same ipc text; killing `dbus`-side apps
removes tray items; restarting PipeWire (`systemctl --user restart
pipewire`) hides and restores volume; idle session (minute clock) commits
one buffer per minute per output. Steps 9–11 checklists in the same
session. ARCHITECTURE.md and implementation-plan.md updates, deviations,
status with measured test counts.

---

## Tests

- Pure first: formatter, click tables, `SystemState`, paint snapshots,
  clock boundaries, volume arithmetic, sysfs parsing on tempdir trees,
  line splitting and backoff run without a session, a bus or a sound
  server.
- D-Bus tests use a private `dbus-daemon` and fake services, never the
  user's session or system bus.
- PipeWire is checked by hand only; its pure half is unit-tested.
- One end-to-end test extends step 11's `session.rs` with scripts and
  IPC text against a headless compositor on real sockets.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container,
  with `--all-features` and `--no-default-features`; `cargo xtask deps`
  passes with no new workspace edges; `cargo deny` with the new
  dependencies (licences, no tokio).
- `AnyWidget::Later` gone: every `WidgetConfig` variant paints.
- Every new `ConfigErrorKind` rule and IPC limit produced by a test.
- Every new widget has a PNG snapshot at scale 1; tray also at scale 2.
- The bar's loop never blocks on D-Bus, PipeWire, icon files or child
  processes: sysfs reads are the only file reads on the loop thread.
- No `unsafe`, no tokio, no `set_var`; the bar is two threads at most
  (loop + zbus), one when no D-Bus widget is configured.
- An idle session commits bar buffers only on clock ticks.
- ARCHITECTURE.md §1, §11, §12, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **PipeWire volume writes:** on ALSA sinks WirePlumber keeps the volume
  in the device's `Route` param; a `Props` write on the node may be
  reverted or not persisted. Check with `wpctl inspect` after a wheel
  step; if it does not stick, write `Route` (`index`, `device`, `props`)
  as `wpctl`/pavucontrol do.
- **pipewire-rs loop integration:** confirm 0.10 exposes the loop fd and
  a non-blocking `iterate` usable from a calloop `Generic` source; if not,
  fall back to a dedicated thread with `pipewire::channel` in and
  `calloop::channel` out (then the bar has three threads; record it).
- **`libpipewire` build cost:** `pipewire-sys` runs bindgen (needs
  `libclang`); keep the feature default but make sure the template's
  `config_is_valid` path never builds the bar.
- **`resvg` vs `tiny-skia`:** `resvg` 0.48 may require another
  `tiny-skia` than our pinned 0.12; a second `tiny-skia` is not worth it.
  If they differ, ship without SVG (title initial fallback) and record it.
- **`rustix` netlink:** confirm `rustix` 1.x has `NETLINK_KOBJECT_UEVENT`
  binding; if not, battery runs on the 30 s timer only and plug events
  lag (acceptable, record it).
- **SNI watcher ownership:** another bar or `snixembed` may own the
  watcher; using it must work, and owning it must not break apps that
  registered with a previous watcher (re-request `RegisterStatusNotifierItem`
  is up to the apps; watch `NameOwnerChanged` on the watcher name and
  re-register the host when it changes).
- **Tray clicks without coordinates:** some items open their own menu at
  `(0, 0)` — top-left of the screen; acceptable until step 14 popups,
  note it in §12.
- **Electron/Chromium tray items** publish only `IconPixmap` at odd sizes
  and change it often; the pixmap hash cache must not grow without bound
  (evict on item removal and keep only the current icon per item).
- **Clock after suspend:** calloop timers run on the monotonic clock, so
  a minute clock may show the pre-suspend time for up to a minute after
  resume. Re-arming from wall time each tick bounds it; listening to
  logind `PrepareForSleep` would remove it, deferred unless it annoys.
- **D-Bus startup order:** in a session where Locus starts before the
  user's D-Bus services, the system bus is there but `org.freedesktop.NetworkManager`
  may appear later; watch `NameOwnerChanged` instead of failing once.
- **Script environment:** the bar spawns scripts itself (not via the
  compositor) so they inherit the bar's environment, which the supervisor
  set up (`WAYLAND_DISPLAY`, `LOCUS_SOCKET`); click commands go through
  `Action::Spawn` instead so they land on the right output.
- **Protocol additions:** an old `locus-bar` against a new compositor sees
  `bar_text_changed` lines it cannot decode; it logs and skips them
  (checked in step 11's provider). If any form turns out not to be purely
  additive, bump `PROTOCOL_VERSION` and let `bar_incompatible` handle it.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `locus-bar` uses `jiff` with `tz-system` + `tzdb-bundle-platform` | `tz-system` + `tzdb-zoneinfo` | `tzdb-bundle-platform` bundles nothing on Linux; IANA names need `/usr/share/zoneinfo`. |
| `SystemState.scripts: Vec<Option<String>>`, clock toggle bar-local | `scripts: BTreeMap<usize, String>`, `clock_alt: BTreeSet<usize>` in `SystemState` | A toggle is a state change like any other: it bumps `generation` and redraws through the same path. |
| Options for the six system kinds | Also `MprisOptions::max_chars` (60), `TrayOptions::icon_theme: String` (`hicolor`) | MPRIS is shrinkable like the title and needed the same cap; a theme is always used. |
| `{status}` of MPRIS | ASCII `>`, `\|\|`, `[]` | `▶`/`⏸` are missing from many monospace fonts; defaults stay ASCII like the icons. |
| A configured wheel command | Spawned once per wheel step | Same as the built-in actions, which act per step. |
| `set_bar_text` with `text` | `text` absent also clears | serde's `Option` default; documented in §11. |
| `deny.toml` changes only for advisories/duplicates | A licence exception: MPL-2.0 for `option-ext` only | `freedesktop-icons` (MIT) reaches it through `dirs`; unmodified file-level copyleft puts nothing on Locus's code, and the crate's spec-correct theme lookup beats a hand-rolled directory walk. |
| Volume writes `Props`, `Route` if reverted | `Props` only | No hand check yet (phase G); `Route` stays the fallback if `wpctl inspect` shows the write not sticking. |
| Two threads at most | Loop + D-Bus thread, plus `async-io`'s idle reactor helper thread | zbus runs without its internal executor thread, but `async-io` lazily starts one helper thread of its own. |
| A child whose stdout closed | Polled with `try_wait` every 20 ms, killed after 2 s | Never blocks the loop; a child that keeps running without stdout has nothing left to show. |
| `xtask ci` builds `--no-default-features` | Clippy `-p locus-bar --lib --bins --no-default-features -D warnings` | Checks the same code; `--all-targets` builds `locus-compositor` (a dev-dependency) without `winit`, where it has old dead-code warnings. |
| Native `cargo xtask ci` with `--all-features` | Green in the dev container; natively only without `pipewire` | `pipewire-sys` runs bindgen, which needs `libclang`; the host has none. |

## Status

Phases A–F done; phase G (manual check in a nested session) not done.
`make ci` (dev container, rebuilt with `dbus-daemon`) green: lint
(`--all-features` and `locus-bar` without default features), 601 nextest
tests, doctests, `cargo deny`, the template's `config_is_valid`. Per
crate: `locus-config` 43, `locus-ipc` 33, `locus-compositor` 100,
`locus-bar` 92, `locusctl` 21. Natively green without the `pipewire`
feature (no `libclang`).

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
