# System GUI research: review

As of 2026-10-15, workspace version 0.4.0.

A review of [system-gui-research.md](system-gui-research.md), the
external answer to [gui-elements-brief.md](gui-elements-brief.md), checked
against the code and [architecture/](../architecture/README.md). It
records what to keep, what is wrong for Locus, the direction that
follows and decisions on the questions the research left open. It is
input for future change plans, not a plan: each phase gets its own plan
in [plans/changes/](../plans/changes/), which may depart from it and
says why.

## Verdict

The headline recommendation holds: grow the bar's own CPU engine
(`tiny-skia` + `cosmic-text`) into a small retained widget layer and keep
GUI toolkits out for now. The primitive catalogue and the testing
strategy are usable as a starting point.

The surface model, IPC design, process split, config validation and
phase plan are not usable as written. They assume a wlroots compositor,
a runtime config file and compositor-side panel management, none of
which Locus has, and they mix up what `xdg_popup` and layer surfaces can
do. The research answered the brief's section 9.2 only partly: no
per-element states table, no PipeWire object list, no notification
capability list, no sources with versions and dates. Many citations are
blog posts, forum threads or unrelated pages (a Slint release note cited
for PipeWire introspection, a finance news site for GPUI).

## What to keep

| Point | Why it fits |
| --- | --- |
| Extend the bar engine first, no toolkit | No new rendering stack, `calloop` already drives input, PNG snapshot tests already exist (`insta`, fixture font, scale 1 and 2). |
| Retained widget tree with 2D layout, hover / pressed / focused / disabled states, pointer capture while dragging | Exactly the gaps listed in the brief's section 8. |
| Primitive list: button, icon button, toggle, radio, horizontal and vertical slider, list item, scroll area, separator, label, progress bar, empty / error states | Covers volume, calendar, notifications and the optional panels. |
| Slider keys: arrows small step, Page Up/Down large step, Home/End to the ends; click on the track jumps, drag moves | Matches common toolkits; wheel keeps the bar's 15 px per step. |
| Panel options inside the widget's options (`VolumeOptions { panel: Option<VolumePanelOptions> }`) | One widget instance, one set of options, as change 010 made the rule. |
| Notifications in their own process, owning `org.freedesktop.Notifications` | A bar restart must not drop notifications or the bus name. |
| Static theme from `BarStyle` first, XDG portal colour scheme later with a fallback | No new runtime input for the first phases. |
| AccessKit for accessibility, phased | `accesskit_unix` 0.24 speaks AT-SPI over `zbus` 5 with `async-io` by default (`tokio` is an opt-in feature), the same stack the bar uses. |
| Calendar events out of the first version; local ICS before CalDAV or Evolution Data Server | Avoids network services and heavy dependencies. |
| Testing: snapshots per primitive and per panel, provider tests against fakes, end-to-end against the headless compositor, PipeWire checked by hand | Already the project's model ([testing.md](../architecture/testing.md)). |

## What is wrong for Locus

### Facts about Locus

| Research says | Locus fact |
| --- | --- |
| "underlying wlroots-based compositor"; layer shell support assumed | Locus is Smithay-based; `zwlr_layer_shell_v1` and `xdg_popup` from layer surfaces are implemented ([compositor.md](../architecture/compositor.md)). |
| Supervision with backoff is an assumption | It exists: 1 s doubling to 30 s, reset after 60 s alive, exit code 3 stops ([bar.md](../architecture/bar.md)). `locus-wallpaper` uses the same pattern. |
| `xkbcommon` is a new C dependency against the "pure Rust ideal" | `xkbcommon` 0.8 is already in `Cargo.lock` through Smithay and libxkbcommon is already linked by the compositor. For the bar it is a new crate edge, not a new system library; `smithay-client-toolkit` can drive keyboard handling with it. |
| Validation errors like `config/system_gui/volume_panel.toml:3:5` | There is no runtime config file. Errors stay in the existing form, e.g. `right[3] (volume): panel.step must be > 0`. |
| Adding the portal needs `zbus` | `zbus` 5 is already in the bar (feature `dbus`). |
| IPC JSON `{ "id": "show_osd", "version": 1, "payload": … }` | Every message is `{"v":1,"id":<n>,"type":"…",…}`; `id` is a request number, not a type ([ipc.md](../architecture/ipc.md)). |
| `piet-tiny-skia` and `image` for snapshot tests | Paint tests already render `tiny-skia` pixmaps and compare PNGs through `insta`. |
| Network panel data from `wlr-taskbar` | Network state comes from NetworkManager over D-Bus, already followed by the bar. |

### Surface model

The research puts panels on layer surfaces with an exclusive zone and an
"exclusive grab", dismissed by `popup_done`, with the compositor driving
open and close animations. Each part conflicts with the protocols:

- `popup_done` and grabs exist only for `xdg_popup`. A layer surface
  cannot grab the pointer; `exclusive` keyboard interactivity takes keys
  only and gives no outside-click dismissal.
- An exclusive zone on a panel would shrink the tiling area every time
  the panel opens, re-laying out every window.
- Clients animate their own content; the compositor does not drive a
  client's animation or report its end through `popup_done`.
- A dying client's surfaces are destroyed by the compositor with its
  connection; a crashing bar cannot "send `popup_done` before
  terminating".
- Notifications on the `bottom` layer would sit under tiled windows.

What fits instead:

| Element | Surface | Keyboard | Dismissal | Output |
| --- | --- | --- | --- | --- |
| Panel opened by a click (volume, microphone, calendar, media, network, Bluetooth, power) | `xdg_popup` of the bar's layer surface, grab on the click's serial, as tray menus do | through the grab | outside press (`popup_done`), Esc, the toggle click | the bar's output, for free |
| Panel opened by a key binding or IPC | the same popup, grabbed with the serial the compositor passes along (decision 1) | through the grab | same | the focused output's bar |
| Notification stack | one layer surface per output on `top`, keyboard `none`, exclusive zone `0` so the compositor keeps it clear of the bar | none | timeout, click, action | the focused output, or a configured one (decision 4) |
| OSD | layer surface on `overlay`, keyboard `none`, empty input region | none | timeout, restarted on each update | the focused output |

Fullscreen scratchpads are scene items, drawn under the `top` layer, so
notifications and the OSD stay visible over them. While the session is
locked only lock surfaces draw and popup grabs fail, so nothing else is
needed for locking beyond closing open panels.

### Process model

- **Panels in `locus-bar`, no later move to `locus-panel`.** The research
  starts panels in the bar (its phase 2) and moves them into a new
  `locus-panel` client in its phase 6, calling it a major refactor with
  hard state hand-off. Popups of the bar's own surface are the simplest
  correct model: placement, output and dismissal come from the protocol.
  A separate panel client would need a cross-client parent surface,
  which Wayland does not offer, so it would fall back to layer surfaces
  and lose grabs. Split only if crash data shows panels destabilise the
  bar.
- **`locus-notify` as a supervised client, not D-Bus activated.**
  Activation needs a service file that competes with mako, dunst or
  swaync for the name in every session, needs `WAYLAND_DISPLAY` in the
  activation environment, and gives no idle win: a daemon that keeps
  history or DND stays resident. Spawning it from the compositor like
  `locus-wallpaper` reuses supervision, the hand-off and the config. If
  the name is taken, it logs and exits without restart.
- **Bar ↔ notifications without the compositor.** The research routes
  `notification_count` and DND through compositor IPC. The bar's D-Bus
  thread can follow a small `org.locus.Notifications` interface (count,
  DND, open history) exported by `locus-notify`, as swaync does, leaving
  the compositor and its protocol untouched.

### IPC

The proposed bar → compositor `open_volume_panel` is backwards: the bar
owns its panels. The real gap is the other direction, from a key binding
or script to the bar, which today has only `set_bar_text`. Decisions 1
and 7 fill it; everything is additive to protocol version 1, and the new
`Action` variant is a minor bump before 1.0 (brief section 7).

### Toolkit facts

- Slint is offered under GPLv3, a royalty-free licence (attribution
  required, no embedded) and a commercial licence; there is no MPL-2.0
  option (checked in its `LICENSE.md`, 2026-10-15). None of the three
  passes `cargo-deny`'s permissive list.
- Iced is not immediate mode: it keeps a widget tree and follows the Elm
  architecture. `iced_tiny_skia` is a real CPU path; layer shell needs a
  third-party crate or libcosmic's fork. Worth re-evaluating only if the
  own engine stalls.
- The touch target minimum of 48 dp conflicts with a 28 px bar and is
  not a requirement of the brief; minimum sizes follow the bar height.
- "Clicking a day sends the selected date via IPC" has no consumer;
  the calendar is view-only until events exist.

## Direction

A phase sequence that fits the above, one change request each:

1. **Widget layer and popup host.** New `locus-widgets` crate (decision
   2): retained tree, 2D layout, hover, pressed, focus ring, pointer
   capture; xkb key handling in the bar; a popup host in the bar's
   transport. The tray menu moves onto it, proving it without new
   features. Snapshot tests per primitive at scale 1 and 2, navigation
   tables.
2. **Volume popup.** Master slider, mute, output device list from
   PipeWire nodes (`media.class` `Audio/Sink`) and the `default`
   metadata. Provider tests against fake data, PipeWire by hand.
3. **Microphone popup and calendar.** Source side of 2; calendar per
   decision 6. Also `Action::TogglePanel` and the `bar` topic (decision
   1), so both open from key bindings.
4. **OSD.** Per decision 7; brightness provider (sysfs backlight).
5. **`locus-notify`.** Decisions 3 to 5; bar widget with count and DND.
   Provider tests on a private `dbus-daemon` with `notify-send`-style
   calls; snapshot tests of the stack.
6. **Later:** notification history panel, per-application streams,
   media, network, Bluetooth and power panels, portal theming,
   AccessKit, inline replies.

Each phase lands on [deferred.md](../architecture/deferred.md) until a
plan takes it.

## Decisions

The review's answers to the questions the research left open. Each is
the starting point for the plan of its phase; a plan may still change
it and records why.

### 1. Key bindings open popups through a passed serial

The compositor refuses a popup grab whose serial is older than the
latest key or button press (`handlers/xdg_shell.rs`), and a key press
that matches a binding still updates that press (`input.rs`). So the
compositor can hand the binding's own serial to the bar, and the bar's
grab passes the existing check unchanged:

- `Action::TogglePanel { widget: String }`, `widget` a kind name
  (`"volume"`, `"clock"`); the first instance of that kind on the
  focused output's bar answers, searching left, center, right.
- The compositor emits `{"type":"panel_requested","widget":"volume",
  "output":"DP-1","serial":1234}` on a new `bar` topic, `serial` being
  the latest press. The bar opens or closes the popup and grabs with
  that serial.
- From `locusctl` the latest press is whatever the user pressed last,
  so a binding that `Spawn`s `locusctl action toggle-panel volume`
  works too. A press in between makes the grab fail and the popup
  close: the right outcome, since the user moved on.
- No widget of that kind, no bar on the output, or the bar not running:
  nothing happens, logged at `debug`.

All popups stay `xdg_popup`s; no panel needs an exclusive layer
surface.

### 2. Widgets get their own crate, `locus-widgets`

Pure (no Wayland, calloop or D-Bus), on `tiny-skia`, `cosmic-text` and
`xkeysym` for key names: the retained tree, layout, hit testing, focus,
painting of the primitives, and the decorations moved from the bar's
`engine/decor.rs` so panels share `Pill`, `Box` and `Powerline`. It gets
a row in the DAG table; `locus-bar` and later `locus-notify` depend on
it. Transports stay in each client. Keeping it apart from the start
avoids extracting it from the bar in phase 5, and keeps its snapshot
tests free of Wayland.

### 3. Notifications live in `locus-notify`, a supervised client

- Spawned and supervised by the compositor like `locus-wallpaper`, with
  its section from the hand-off. A top-level `notifications` config
  section, `enabled: false` in the schema default so existing users of
  mako, dunst or swaync keep theirs; the template turns it on.
- Name taken at start: one warning, exit with a dedicated code that
  stops supervision, as code 3 does for protocol mismatch.
- History, DND and counts are in its memory only (stateless across
  restarts), history capped at 100 by default.
- Exports `org.locus.Notifications1` at `/org/locus/Notifications1`:
  properties `Count`, `Dnd`; methods `SetDnd`, `DismissAll`,
  `ToggleHistory`. The bar's D-Bus thread follows it for a
  `notifications` widget (count, DND icon; click toggles history,
  right click DND). The compositor is not involved.

### 4. Notifications appear on the focused output

`locus-notify` is an IPC client like the bar: it reads the focused
output from `state` and follows `outputs` and `workspace` events. A new
notification joins the stack on the output focused when it arrives and
stays there until it closes. Config `output: Option<String>` pins a
connector name and falls back to the focused output while that one is
missing. One layer surface per output with a non-empty stack, resized as
the stack changes; none while empty, so idle costs nothing. The sender's
window is not used: there is no reliable mapping from a D-Bus sender to
a window (sandboxed apps, helpers).

### 5. Notification spec 1.3 with a deliberate capability set

The current spec is version 1.3 (2024-08-18). First version advertises
`body`, `body-markup` (`b`, `i`, `u`; other tags stripped), `actions`,
`icon-static` and `persistence`. Hints honoured: `urgency` (critical
never times out, shows under DND), `category`, `desktop-entry`,
`image-data`, `image-path`, `transient`, `resident`. On an action click
it requests an `xdg_activation_v1` token with that click's serial and
emits `ActivationToken` before `ActionInvoked`, so the app can focus
its window (Locus already honours fresh tokens). Later, each behind its
own change: `body-hyperlinks`, `body-images`, `icon-multi`,
`action-icons`, `sound`. Inline replies are not in the spec; deferred
until a vendor extension worth following settles.

### 6. Calendar locale comes from config, not `LC_TIME`

Reading the first weekday from glibc needs `nl_langinfo` through FFI,
which `unsafe_code = "deny"` and the no-ICU stance rule out. The clock's
panel options carry it instead:

```rust
pub struct CalendarPanel {
    pub first_weekday: Weekday,            // Monday
    pub week_numbers: bool,                // false; ISO 8601 weeks from jiff
    pub day_names: Option<[String; 7]>,    // None → Mo Tu We …, Monday first
    pub month_names: Option<[String; 12]>, // None → January …
}
// ClockOptions { panel: Option<CalendarPanel>, .. }
```

Validation names empty entries (`right[4] (clock): panel.day_names[2]
is empty`). The grid uses the clock's `timezone`, so two clocks in
different zones show their own today. View-only: no date selection, no
events until a later change adds local ICS files.

### 7. OSD lives in the bar

An `overlay` layer surface on the focused output with an empty input
region, keyboard `none`, hidden after 1.5 s, restarted by each update.

- Volume and microphone: the bar shows it on a change of the default
  node's volume or mute, enabled by `VolumeOptions { osd: bool }`
  (default `false`), so keys bound to `wpctl` get feedback without any
  IPC.
- Anything else: `{"type":"show_osd","text":"…","value":0.5,
  "icon":"…"}` (`value` and `icon` optional) as a new request the
  compositor re-emits on the `bar` topic as `osd_requested`, with
  `locusctl osd --value 0.5 --icon … TEXT`. Brightness scripts use it
  until a backlight provider lands.

### Version and wire impact

| Phase | Adds | Bump before 1.0 |
| --- | --- | --- |
| 1 widgets | crate, xkb in the bar | patch |
| 2 volume popup | `VolumeOptions.panel` | minor |
| 3 mic, calendar, `TogglePanel` | `ClockOptions.panel`, `Action::TogglePanel`, `bar` topic, `panel_requested` event | minor |
| 4 OSD | `VolumeOptions.osd`, `show_osd`, `osd_requested`, `locusctl osd` | minor |
| 5 `locus-notify` | `notifications` section, new binary, `notifications` widget | minor |

`PROTOCOL_VERSION` stays 1 throughout: every IPC addition is a new type
or topic.
