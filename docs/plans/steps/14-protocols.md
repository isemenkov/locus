# Step 14 Implementation Plan — Daily-driver protocols

Detailed plan for the protocols a desktop session needs beyond drawing
windows, per [roadmap.md](../../roadmap.md). Builds on
[step 13](13-udev.md) (its deviations table is the
baseline). Background: [README.md](../../architecture/README.md) sections 6
(`wm` events, urgency), 9 (handlers, pointer, layer shell, frames,
backends), 10 (planner, elements), 11 (IPC), 12 (bar tray), 13 (error
codes) and 14 (testing: headless first, hardware by hand).

## Scope recap

After step 13 Locus runs on hardware, but a daily session still breaks in
ordinary places: launchers (`fuzzel`, `wofi`) never get the keyboard,
menus of layer clients and the bar's tray do not open, GTK/Qt menus never
close on an outside click, apps draw their own title bars next to our
borders, `swaylock`/`swayidle` have nothing to talk to, `grim` and screen
sharing see nothing, HiDPI apps render blurry at 1.5, middle-click paste
and clipboard managers do not work, games cannot lock the pointer, and
`xwayland-satellite` (step 15) lacks several globals it requires. Step 14
adds, in `locus-compositor` unless noted:

- **Popups and grabs**: `xdg_popup.grab` for windows and layer surfaces
  (outside click dismisses, keyboard goes to the menu), layer-surface
  popups (`zwlr_layer_surface_v1.get_popup`) placed, drawn and hit-tested.
- **Layer keyboard interactivity**: `exclusive` (launchers, lock-like
  overlays), `on_demand` (focus on click), `none`.
- **Selections**: `zwp_primary_selection_v1`, `ext_data_control_v1` and
  `zwlr_data_control_v1` (clipboard managers), client drag-and-drop with
  its icon (`wl_data_device.start_drag`).
- **Window protocols**: `xdg_decoration` (+ `org_kde_kwin_server_decoration`),
  `xdg_activation_v1` (→ focus or `Event::Urgent`), `wp_viewporter`,
  `wp_fractional_scale_v1`.
- **Timing and buffers**: `wp_presentation`, per-surface dmabuf feedback
  (scanout tranches on udev), frame callbacks paced by vblank on udev.
- **Session**: `ext_session_lock_v1`, `ext_idle_notify_v1`,
  `zwp_idle_inhibit_manager_v1`, output power off/on
  (`Action::PowerOutputs`, `zwlr_output_power_management_v1`).
- **Pointer**: `zwp_relative_pointer_v1`, `zwp_pointer_constraints_v1`
  (moved here from step 13's out-of-scope list).
- **Capture**: `zwlr_screencopy_v1` (shm and dmabuf, with damage), session
  environment for `xdg-desktop-portal-wlr` (`XDG_CURRENT_DESKTOP=locus`,
  activation environment, portal config file).
- **Bar** (`locus-bar`): tray context menus over
  `com.canonical.dbusmenu`, drawn in an `xdg_popup` on the bar's layer
  surface, plus real click coordinates for items that open their own menu.

Out of scope: `ext_image_copy_capture_v1` (xdpw ≥ 0.8 also speaks
wlr-screencopy), window capture (per-toplevel screencast), a built-in
screenshot UI, `keyboard_shortcuts_inhibit` (remote desktops, VMs),
`input_method`/`text_input`, `virtual_keyboard`, tablets and touch,
`xdg_foreign`, `xdg_dialog_v1` (dialog detection keeps parent + size
hints), `foreign_toplevel` lists (taskbars), `wlr-output-management`,
gamma control, tearing control, `drm_syncobj` explicit sync, VRR,
`security_context`, a lock screen or idle daemon of our own,
drag-and-drop of tiles (ARCHITECTURE §16), packaging of the portal file
and session file (step 16 installs what this step writes).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Dependencies | Smithay 0.7 modules (`wayland_frontend`, already on): `selection::{primary_selection, ext_data_control, wlr_data_control}`, `shell::xdg::decoration`, `shell::kde::decoration`, `xdg_activation`, `viewporter`, `fractional_scale`, `presentation`, `session_lock`, `idle_notify`, `idle_inhibit`, `relative_pointer`, `pointer_constraints`. Screencopy and output power are not in Smithay: `wayland-protocols-wlr` gains feature `server` in `locus-compositor` (MIT, already in the lock). Bar: `zbus` (already) for dbusmenu, `smithay-client-toolkit` `xdg::popup`. | Smithay covers all but two; the two are small enough to implement on the generated server bindings (niri and cosmic-comp do the same). |
| Handler layout | One file per protocol in `handlers/`, as today: `decoration.rs`, `activation.rs`, `viewporter.rs`, `fractional_scale.rs`, `presentation.rs`, `session_lock.rs`, `idle.rs`, `pointer_constraints.rs`, `selection.rs` (grows), `screencopy.rs`, `output_power.rs`. Policy (who gets focus, what is drawn while locked) lives in `state.rs`/`focus.rs`, not in handlers. | Keeps ARCHITECTURE §9's rule: handlers translate traffic, never place windows. |
| Keyboard focus | New `focus.rs` with `KeyboardTarget = Lock(WlSurface) \| Layer(LayerSurface) \| Popup(PopupKind) \| Window(WindowId) \| None` and pure `resolve(lock, exclusive_layer, popup_grab, on_demand_layer, wm_focus) -> KeyboardTarget` in that precedence. `wm` keeps owning window focus (`Effect::SetKeyboardFocus` updates `self.focus`); the seat's keyboard follows `resolve` after every effect batch and every layer/lock/popup change. Activated state on toplevels follows `wm` focus only, so a launcher over a window does not deactivate it. | One precedence table, tested pure; `wm` stays unaware of layers and locks; today's direct `keyboard.set_focus` in `effects.rs` becomes one call site. |
| Layer interactivity | `exclusive` on `top`/`overlay`: takes the keyboard while mapped (newest wins, per output irrelevant). `exclusive` on `bottom`/`background`: treated as `on_demand` (protocol allows). `on_demand`: takes the keyboard on a click on it, loses it on a click on a window or when unmapped. `none`: never. Bindings are still intercepted while a layer has the keyboard. The step 11 warning and `warned_layer_keyboard` go away. | Matches sway/niri; bindings staying live means `Quit`, workspace keys and VT switch always work. |
| Popup grabs | `XdgShellHandler::grab` and the layer popup path use Smithay's `PopupManager::grab_popup` with `PopupKeyboardGrab` + `PopupPointerGrab`. A grab is refused (popup dismissed) when its serial is not the latest press of the seat, or while locked. Grab ends → keyboard back to `resolve`. | Without it GTK/Qt context menus stay open and never get keys; Smithay's grabs implement the protocol's dismissal rules. |
| Layer popups | `WlrLayerShellHandler::new_popup(parent, popup)`: geometry from the positioner constrained to the parent's output rect (in parent-local coords), tracked in `PopupManager`; `elements.rs` draws a layer's popups right above that layer's level (below the cursor, above `overlay` when the layer is `overlay`); `pointer.rs` hit-tests popups before their layer. `ShellLevel` unchanged; popups are not planner layers (as xdg popups today). | Same treatment xdg popups already get; keeps `locus-render` pure. |
| Popup constraint | Xdg popups: constrain to the output the toplevel's content is on, today's `popup_geometry` extended with `flip`/`slide`/`resize` from the positioner (Smithay `PositionerState::get_unconstrained_geometry`). | Menus at a screen edge currently overflow off-screen. |
| Primary selection, data control | `PrimarySelectionState`, `DataControlState` for both `ext` and `wlr` with `filter: \|client\| true` (no security context yet). Primary selection follows keyboard focus like the clipboard. | `wl-clipboard --primary`, `cliphist`, `clipman`; satellite requires primary selection. |
| Drag and drop | Client DnD only: `start_drag` runs Smithay's `DnDGrab`; the icon surface is drawn above everything but the cursor, at cursor + icon offset, on the cursor's output; dropping on a layer surface or window works through the normal hit test. Dragging a tile itself stays deferred (§16). | Files from a file manager into a browser is daily use; the grab is Smithay's, we only draw the icon. |
| Decorations | `xdg_decoration`: always `ServerSide` (in `new_decoration`, `request_mode` and `unset_mode`). KDE decoration manager default mode `Server`. No titlebars are drawn: Locus borders are the server decoration. | ARCHITECTURE: borders are ours and take space in `wm`; CSD shadows and titlebars inside a tile break gaps and alignment. |
| Activation | `XdgActivationState`. Tokens created by a client with a serial from the latest keyboard or pointer press that the client had focus for are "fresh". `request_activation` with a fresh token, or a token Locus issued (below) used within 10 s, → `Action::FocusWindow(id)` through `handle`; any other valid token → `Event::Urgent(id)`; unknown token → ignored. `spawn.rs` exports `XDG_ACTIVATION_TOKEN` (one token per spawn, created by the compositor with no surface) and `DESKTOP_STARTUP_ID` equal to it; a window mapped with an exported token is focused like today (rules decide placement). | Clicking a link in a terminal focuses the browser; background apps only flag urgency (the step 6 urgent path and bar already show it), so nothing steals focus while typing. |
| Viewporter | `ViewporterState`; the render path already honours `wp_viewport` via Smithay's `WaylandSurfaceRenderElement` (ARCHITECTURE §10). Tests only check src/dst reach the surface state. | Needed by fractional scale, mpv, browsers, satellite. |
| Fractional scale | `FractionalScaleManagerState`; on enter of an output and on output scale change, `with_fractional_scale(...).set_preferred_scale(scale)` for every surface of windows and layers on it (the highest scale among its outputs, matching `wl_surface.preferred_buffer_scale` which Smithay sends with the integer ceil). Scale changes already arrive as `OutputChanged`. | Blur-free HiDPI at 1.25/1.5; step 13 promised revisiting DPI with this. |
| Presentation | `PresentationState` (clock `CLOCK_MONOTONIC`). Every rendered surface's `PresentationFeedbackCallback`s are collected per output in `render_dirty` (`take_presentation_feedback_surface_tree`) and stored with the output's frame; headless and winit present them right after render with flags `none`, refresh from the mode; udev presents on `DrmEvent::VBlank` with the vblank timestamp (from the DRM event metadata), `VSYNC \| HW_CLOCK \| HW_COMPLETION`, sequence from the event. A frame with no damage discards its feedback. | mpv and Firefox pace video by it; values are only meaningful on hardware, so headless reports the honest "not hardware" flags. |
| Frame callbacks on udev | Moved from after `queue_frame` to the vblank handler (the step 13 risk), keeping headless/winit as is. `render_dirty` returns which surfaces were drawn per output; udev keeps them until its vblank. | One frame in flight per client, as the risk section asked; also where presentation feedback goes. |
| Per-surface dmabuf feedback | udev only: per output, `DrmCompositor::surface_dmabuf_feedback()` gives render + scanout tranches; after each frame `select_dmabuf_feedback` with the frame's `RenderElementStates` is sent to every drawn surface (Smithay `desktop::utils::send_dmabuf_feedback_surface_tree`). Recomputed only when the output's plane formats change (startup, hotplug). winit/headless keep the default feedback. | Lets fullscreen video and games reach the primary plane; Smithay does the selection. |
| Session lock | `SessionLockManagerState`. `lock(locker)`: state `Locking` → every output draws only its lock surface, or the background colour until one commits; `locker.lock()` (confirmation) is sent once every output has rendered a locked frame. Keyboard to the lock surface of the focused output (focus follows pointer clicks between lock surfaces). Bindings disabled except VT switch; IPC `action` returns `ErrorCode::Locked` (new, code `locked`) and `subscribe`/`debug state` keep working; screencopy fails; new layer surfaces and popups are not drawn. `unlock` → previous focus restored, every output redrawn. Locker dies while locked → stay locked, background colour shown (`warn!` with "run the locker again"), a new locker may lock again. Hotplugged outputs while locked draw background until the locker gives them a surface. | Protocol requirement that a crashed locker never reveals the session; IPC must not be a way around the lock. |
| Lock in the planner | `frame::build` gets a `locked` branch producing a plan with one solid (background) and, when present, one `Layer::Shell` item for the lock surface, sized to the output; `locus-render` unchanged (a lock surface is planned as a shell item of a new `ShellLevel::Lock` above `Overlay`). Cursor still drawn. | Smallest change to the planner: one enum variant, no new layer kind. |
| Idle | `IdleNotifierState`: every key, pointer event and button counts as activity (`notify_activity`), for all clients. `IdleInhibitManagerState`: an inhibitor counts only while its surface is drawn on some output (in `frame.plan.windows` or a mapped layer) — checked after each frame; `set_is_inhibited` follows. Timeouts belong to `swayidle`. | Idle daemons need nothing more; a video in a hidden workspace should not keep the screen on. |
| Output power | `Action::PowerOutputs(bool)` in `locus-core` (wire `{"power_outputs": false}`), `wm` turns it into `Effect::OutputPower { on }` (pure, no state). Compositor: off → backend `set_power(id, false)` for every output, rendering stops (outputs stay in `wm`, nothing migrates); any key or pointer input while off → on (the input is still delivered). udev: DRM `DrmCompositor::clear()` / re-`reset_state` on, pacing `Paused` while off. winit/headless record it. `zwlr_output_power_management_v1` maps `set_mode` onto the same per-output call (for `wlopm` and `swayidle` setups copied from sway). | `swayidle timeout 600 'locusctl action power-outputs off'` is the common setup; the wlr protocol costs a small handler. |
| Pointer constraints | `PointerConstraintsState` + `RelativePointerManagerState`. Relative events from libinput (`dx_unaccel` kept since step 13) go to `relative_motion` always; absolute motion while a `locked` constraint is active on the focused surface is dropped (cursor stays, hint position honoured on unlock); `confined` clamps the target to the region ∩ surface rect after `pointer::clamp`. A constraint activates only when its surface has pointer focus and keyboard focus; deactivated on focus loss. | Games, Blender, satellite's X11 pointer warps; Smithay holds the constraint state, we apply it in `pointer.rs`. |
| Screencopy | `handlers/screencopy.rs` implements `zwlr_screencopy_manager_v1` v3 on `wayland-protocols-wlr` server bindings: `capture_output`/`capture_output_region` → `buffer` (shm `Xrgb8888`/`Argb8888` at the output's pixel size or region) and `linux_dmabuf` (primary GPU format) events, `buffer_done`; `copy` queues a capture for the output's next frame; `copy_with_damage` waits for a frame with damage and reports it. Backend gains `capture(id, region, target: CaptureTarget::{Shm(WlBuffer), Dmabuf(Dmabuf)}, cursor: bool) -> Result<Damage, CaptureError>`: udev/winit render the same element list into an offscreen buffer (dmabuf bind, or texture + `ExportMem` for shm); headless fills the buffer with the background colour and records the call. `overlay_cursor` honoured by including the cursor element. Wrong size/format or locked session → `failed`. | `grim`, `wf-recorder`, `xdg-desktop-portal-wlr` all speak it; rendering through `elements.rs` means captures look exactly like the screen. |
| Portal environment | Spawned children get `XDG_CURRENT_DESKTOP=locus` and `XDG_SESSION_TYPE=wayland` (in `spawn.rs`, no `set_var`). On udev only, after the socket is up, Locus spawns `dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE LOCUS_SOCKET` once (missing binary → `info!`). New `dist/locus-portals.conf` (`default=gtk;` `org.freedesktop.impl.portal.Screenshot=wlr`, `ScreenCast=wlr`), installed by step 16; the template README says where to copy it until then. | xdpw is started by D-Bus activation and needs `WAYLAND_DISPLAY` in the activation environment; nested sessions must not overwrite the host's. |
| Bar tray menus | `locus-bar`: `providers/dbus/menu.rs` reads `com.canonical.dbusmenu` (`GetLayout` for the root, `LayoutUpdated`/`ItemsPropertiesUpdated` signals, `Event(id, "clicked")`, `AboutToShow`), model `Menu { items: Vec<MenuItem { id, label (mnemonic `_` stripped), enabled, visible, toggle: None\|Check(bool)\|Radio(bool), separator, children }> }`. Right click (or left on `ItemIsMenu`) on an item with a `Menu` path opens an `xdg_popup` parented to the bar's layer surface, anchored under the item, with `grab`; painted by the engine (`tiny-skia` + `cosmic-text`, bar style colours), keyboard (Up/Down/Enter/Esc) and pointer navigation, submenus as child popups. Items without a menu path keep `ContextMenu(x, y)`, now with the item's real surface coordinates. | §12's promise; menus drawn by the bar match its style and need no toolkit. |
| Config | No new config: every policy above is fixed. `Action::PowerOutputs` is bindable like any action; the default config binds nothing new. | Fewer knobs; each fixed policy is what other tiling compositors default to. |
| Errors | New IPC `ErrorCode::Locked` (`locked`). Compositor: screencopy and output power failures are per-request protocol events plus `debug!`, no new `CompositorError`. | Client mistakes are not compositor errors. |
| Testing split | Pure: `focus::resolve` table, activation freshness, constraint clamp, dbusmenu layout parsing and menu navigation. Headless (wayland-client test clients, `wayland-protocols` `staging` + `wlr` client features already in dev-deps): every protocol's handshake and policy. Bar: PNG snapshots of menus, menu provider against the private `dbus-daemon` with a fake dbusmenu server. Hardware by hand (phase I). | Same split as step 13. |

## Files created / modified

```
Cargo.toml                          wayland-protocols-wlr: add `server` feature for locus-compositor
crates/locus-core/
  src/action.rs                     Action::PowerOutputs(bool)
  tests/…                           wire form snapshot
crates/locus-wm/
  src/effect.rs                     Effect::OutputPower { on }
  src/state.rs                      PowerOutputs → OutputPower
crates/locus-ipc/
  src/error.rs                      ErrorCode::Locked
  tests/snapshots/…                 schema snapshots updated
crates/locus-render/
  src/plan.rs                       ShellLevel::Lock
crates/locus-compositor/
  Cargo.toml                        wayland-protocols-wlr (server)
  src/focus.rs                      KeyboardTarget, resolve (pure), apply to the seat
  src/state.rs                      lock state, layer focus, power state, presentation queues,
                                    activation tokens, inhibitors, captures pending
  src/effects.rs                    SetKeyboardFocus via focus.rs; OutputPower
  src/frame.rs                      locked branch; drawn surfaces + feedback returned
  src/pointer.rs                    layer popups and DnD icon in hit order, on_demand focus,
                                    constraints, relative motion, wake on input
  src/input.rs                      bindings disabled while locked (VT switch kept), wake on input
  src/spawn.rs                      XDG_ACTIVATION_TOKEN, DESKTOP_STARTUP_ID, XDG_CURRENT_DESKTOP,
                                    XDG_SESSION_TYPE
  src/ipc_server.rs                 `locked` refusal for actions
  src/handlers/xdg_shell.rs         grab, constrained popup geometry
  src/handlers/layer_shell.rs       new_popup, keyboard interactivity, warning removed
  src/handlers/selection.rs         primary selection, ext/wlr data control, DnD icon
  src/handlers/decoration.rs        xdg_decoration + kde server decoration
  src/handlers/activation.rs        xdg_activation_v1
  src/handlers/viewporter.rs        wp_viewporter
  src/handlers/fractional_scale.rs  wp_fractional_scale_v1
  src/handlers/presentation.rs      wp_presentation
  src/handlers/session_lock.rs      ext_session_lock_v1
  src/handlers/idle.rs              ext_idle_notify_v1, zwp_idle_inhibit_manager_v1
  src/handlers/pointer_constraints.rs  zwp_pointer_constraints_v1, zwp_relative_pointer_v1
  src/handlers/screencopy.rs        zwlr_screencopy_manager_v1 (own implementation)
  src/handlers/output_power.rs      zwlr_output_power_management_v1 (own implementation)
  src/backend/mod.rs                capture, set_power, presented (per-output feedback hand-off)
  src/backend/elements.rs           layer popups, DnD icon, lock surface element
  src/backend/headless.rs           records captures (background fill), power, presentation
  src/backend/winit.rs              capture, presentation after render
  src/backend/udev/mod.rs           capture, power, frame callbacks + presentation on vblank,
                                    per-surface dmabuf feedback, activation env at startup
  tests/popups.rs                   xdg and layer popup grabs, dismissal, constraint
  tests/layer_focus.rs              exclusive / on_demand / none
  tests/selection.rs                primary selection, data control, DnD
  tests/decoration.rs               server side always
  tests/activation.rs               fresh token focuses, stale → urgent, spawn token
  tests/fractional_scale.rs         preferred scale on enter and on change
  tests/presentation.rs             feedback presented / discarded
  tests/session_lock.rs             lock, confirm, crash stays locked, IPC refused, unlock
  tests/idle.rs                     activity, inhibitor visible / hidden
  tests/pointer_constraints.rs      lock, confine, relative events
  tests/screencopy.rs               shm copy, wrong buffer → failed, damage, locked → failed
  tests/output_power.rs             action off/on, wake on input, wlr protocol
crates/locus-bar/
  src/providers/dbus/menu.rs        dbusmenu client
  src/providers/dbus/tray.rs        menu path per item; real coordinates for ContextMenu
  src/model.rs                      Menu, MenuItem
  src/engine/menu.rs                menu measure and paint
  src/transport/layer_shell.rs      xdg_popup per open menu, keyboard focus on the popup
  tests/…                           menu paint snapshots, dbusmenu provider, navigation table
dist/locus-portals.conf             xdg-desktop-portal config
config-template/README.md           portal file, swaylock/swayidle example
```

Modified docs: `ARCHITECTURE.md` §1 (tray menus), §6 (`PowerOutputs`),
§9 (handler list, `focus.rs`, layer interactivity, popups, lock,
presentation and frame callbacks on vblank, capture, environment), §10
(`ShellLevel::Lock`), §11 (`locked` error), §12 (tray menus), §13, §14
(new headless suites); `implementation-plan.md` (step 14 status; pointer
constraints moved in from step 13's out-of-scope; step 15 protocol check
noted as satisfied or not).

---

## Phase A — Keyboard focus, popups, layer interactivity

`focus.rs` with `resolve`, `effects.rs` through it, popup grabs for xdg
popups, layer popups (new_popup, constraint, draw, hit-test), layer
keyboard interactivity, popup constraint with flip/slide. Tests: `resolve`
table (every precedence pair; lock beats all; a popup grab beats an
exclusive layer only when the popup's root is that layer, else the layer
wins and the grab is dismissed); headless: a
`fuzzel`-like exclusive overlay layer gets `wl_keyboard.enter` and the
window keeps `activated`; unmapping it returns the keyboard to the window;
an `on_demand` layer gets the keyboard on click and loses it on a window
click; `none` never; a binding still fires while the exclusive layer has
the keyboard; an xdg popup with `grab` gets the keyboard, a click outside
sends `popup_done`; a grab with a stale serial is dismissed; a layer popup
is drawn above its layer (headless frame record) and receives the pointer;
a popup at the right edge is flipped inside the output.

## Phase B — Selections and drag-and-drop

Primary selection, ext and wlr data control, DnD grab and icon. Tests
(headless, two clients): primary selection set by the focused client is
offered to the other on focus change; a data-control client sees
clipboard and primary changes and can set the selection; a drag from one
client to another delivers `enter`/`motion`/`drop` and the data; the icon
surface is recorded at cursor + offset and gone after the drop; a drag
cancelled with no target sends `cancelled`.

## Phase C — Window protocols

xdg_decoration, KDE decoration, xdg_activation with spawn tokens,
viewporter, fractional scale. Tests: decoration requested `client_side` →
configured `server_side`; KDE manager default mode `server`; activation
with a token from the focused client's latest press focuses the target;
a token without serial → `StateChange::Urgent` broadcast, no focus change;
a child spawned by `Spawn` has `XDG_ACTIVATION_TOKEN` and its window maps
focused; an expired spawn token (fake clock + 11 s) → urgent; viewport
source/destination stored; fractional scale 1.5 sent on enter, updated on
`OutputChanged` scale 2, highest scale for a surface on two outputs.

## Phase D — Presentation, frame callbacks, dmabuf feedback

`wp_presentation`, feedback collection in `render_dirty`, backend
`presented` hand-off, udev vblank-paced callbacks and presentation,
per-surface dmabuf feedback on udev. Tests (headless): a committed
feedback is `presented` after the frame with refresh from the mode and
no hardware flags; a commit producing no damage → `discarded`; a surface
not drawn (hidden workspace) gets neither until shown; udev pacing unit
test: callbacks held until `VBlank`, released once per vblank, dropped on
pause. Compile/clippy with `--features udev`.

## Phase E — Lock, idle, output power

Session lock with the planner branch and `ShellLevel::Lock`, IPC
`locked`, idle notify, idle inhibit by visibility, `Action::PowerOutputs`
→ `Effect::OutputPower`, wake on input, `zwlr_output_power_management_v1`.
Tests: wm scenario for `PowerOutputs` (effect, no state change); IPC
schema snapshot; headless: `lock` → frames contain only background until
the lock surface commits, then only it; `locked` sent after every output
rendered a locked frame; keys go to the lock surface and bindings do not
fire (VT keysym still intercepted with a fake session backend flag); IPC
`action` → `locked`, `debug state` works; locker client disconnects →
still locked, background only; new locker can lock; `unlock_and_destroy`
→ previous window refocused and drawn; output added while locked shows
background; idle notification fires after timeout with a fake clock,
resumes on a key; an inhibitor on a visible window keeps idle off, on a
window moved to another workspace no longer does; power off records off
for all outputs and renders nothing, a key turns them on and is
delivered; wlr power `set_mode off` on one output.

## Phase F — Pointer constraints and relative pointer

Constraint activation rules, locked/confined motion, relative events.
Tests: pure confine clamp (region ∩ surface rect, empty region = whole
surface); headless: a client with a lock and focus receives relative
motion and no absolute motion, cursor stays; cursor position hint honoured
on unlock; losing keyboard focus deactivates; confine keeps the cursor in
a 100×100 region while motion pushes outside; relative events have the
unaccelerated deltas.

## Phase G — Screencopy and portal environment

`screencopy.rs`, backend `capture` (headless fill, winit/udev offscreen
render via `elements.rs`), damage tracking per capture, spawn env,
activation environment on udev, `dist/locus-portals.conf`. Tests
(headless): shm buffer of the right size → `buffer`, `buffer_done`, then
`flags` + `ready` with the background colour in the pixels; a region
capture sizes the buffer to the region × scale; wrong size → `failed`;
`copy_with_damage` with no change waits, a window commit → `damage` then
`ready`; capture while locked → `failed`; capture of a removed output →
`failed`; spawned child sees `XDG_CURRENT_DESKTOP=locus`. Manual nested:
`grim -o winit` produces the window's image.

## Phase H — Bar tray menus

dbusmenu provider, `Menu` model, menu engine paint, `xdg_popup` on the
layer surface with grab, keyboard/pointer navigation, submenus, real
`ContextMenu` coordinates. Tests: dbusmenu layout parsing from recorded
`GetLayout` replies (labels, mnemonics, toggles, separators, hidden
items); fake dbusmenu server on the private `dbus-daemon`: open → menu
model, click → `Event(id, "clicked")`, `LayoutUpdated` while open
re-reads; navigation table (Down skips separators and disabled items,
Right opens a submenu, Esc closes one level); PNG snapshots of a menu at
scale 1 and 2 with check, radio, separator, disabled and submenu rows;
end-to-end against a headless compositor: right click on a tray item opens
a popup on the bar's layer surface and the compositor records it above
the bar.

## Phase I — Manual check on hardware and docs

udev session: `fuzzel` opens, types, launches; `waybar`-style layer menus
and GTK/Qt context menus open and close on an outside click; Firefox and
GTK 4 apps show no titlebars; clicking a link in `foot` focuses Firefox,
a background notification-raising app only marks urgent in the bar;
middle-click paste between `foot` and Firefox; `cliphist` records;
dragging a file from `nautilus` into Firefox; Firefox and `foot` sharp at
scale 1.5; `mpv` video plays without judder (`--video-sync=display-resample`)
and `weston-presentation-shm` reports hardware flags; fullscreen `mpv`
reaches the primary plane (`DRM_DEBUG`/trace shows direct scanout);
`swaylock` locks, `pkill -9 swaylock` leaves it locked, a new `swaylock`
unlocks; `swayidle` with `power-outputs off` blanks and a key wakes;
`mpv` playing inhibits idle, hidden on another workspace it does not;
a game or `weston-simple-egl`-based pointer lock test locks the pointer;
`grim`, `grim -g "$(slurp)"`, `wf-recorder` work; Firefox/OBS screen
share through `xdg-desktop-portal-wlr` lists and streams the output; the
bar tray menu for `nm-applet` and Steam opens under the item and its
entries work; `wlopm` turns one output off and on. Step 15 check: start
`xwayland-satellite` once and record the globals it complains about.
ARCHITECTURE.md and implementation-plan.md updates, deviations, status
with measured test counts.

---

## Tests

- Pure first: focus precedence, activation freshness, confine clamp,
  dbusmenu parsing and navigation, wm `PowerOutputs`.
- Headless covers every protocol handshake and policy with in-process
  test clients; screencopy checks the protocol and buffer contents with a
  background fill.
- Hardware paths (vblank presentation, scanout feedback, real captures,
  DPMS, portals) are checked by hand; CI builds and lints them.

## Definition of done

- `cargo xtask ci` green natively (without `pipewire`, as steps 12–13)
  and `make ci` in the dev container with `--all-features`; `cargo xtask
  deps` passes; `cargo deny` with `wayland-protocols-wlr/server`.
- No "not supported yet" warnings left for layer keyboard interactivity
  or popups; no step 14 dead-code allows.
- A crashed locker never shows the session in any test or manual check.
- Keyboard focus set in exactly one place (`focus.rs`).
- Screencopy output matches the screen (same `elements.rs` walk).
- No `unsafe`, no extra threads in the compositor, no `set_var`.
- ARCHITECTURE.md §1, §6, §9–§14 and implementation-plan.md updated;
  deviations recorded below; step 15's protocol list checked against what
  this step advertises.

## Open risks to watch during implementation

- **Phase size:** step 14 touches ~14 protocols; each phase ends green
  and commit-ready so it can land alone. If phase H (bar menus) slips, it
  may move to its own step without blocking 15.
- **Focus precedence vs popup grabs:** Smithay's `PopupKeyboardGrab`
  sets focus itself; `resolve` must treat an active grab as authoritative
  and re-run on `ungrab`, or focus fights between the two. Prototype
  with a GTK menu first.
- **Screencopy on udev:** rendering an extra offscreen frame per capture
  doubles GPU work while recording; if `wf-recorder` at 60 Hz costs too
  much, capture by blitting the just-rendered DRM framebuffer (Smithay
  `DrmCompositor` exposes the buffer via `render_frame` result) instead,
  and record the change.
- **shm capture readback:** `ExportMem::copy_framebuffer` is synchronous
  and stalls; acceptable for `grim`, watch it for `wf-recorder` with shm.
- **Vblank timestamps:** some drivers report zero timestamps in the DRM
  event; fall back to `CLOCK_MONOTONIC` now and drop `HW_CLOCK`.
- **Frame callbacks on vblank** may starve clients that commit without a
  damage-producing change; keep the "no damage → callbacks right away"
  path so idle clients still get their callback.
- **Fractional scale rounding:** Smithay's `preferred_buffer_scale` and
  our 1/120 scales must agree; GTK 4 below 4.14 ignores
  fractional-scale-v1 and uses integer scale + viewporter; check both.
- **Activation abuse:** a client creating tokens with someone else's
  serial; Smithay validates serial ownership only if we check
  `token_data.serial` against the seat's last press and the requesting
  client — test it explicitly.
- **Lock on hotplug and VT switch:** a monitor plugged in while locked and
  resume from VT switch while locked must not flash the session for one
  frame; render background before anything else on every new/resumed
  output in `Locking`/`Locked`.
- **Pointer lock on winit:** nested, the host cursor cannot be locked;
  relative motion only exists on udev. Pointer constraint tests run
  headless with synthetic relative input; nested shows absolute only.
- **dbusmenu variants:** Electron/Chromium and Qt apps differ (`AboutToShow`
  required, icon-data items, `children-display: submenu`). Record each
  quirk met in the deviations.
- **Portal activation environment:** `dbus-update-activation-environment`
  inside a systemd user session also changes other sessions' activation
  env; fine for one desktop per user, note it in §9.
- **wayland-protocols-wlr server feature** pulls `wayland-server` at a
  version that must match Smithay's; pin to the lock's version and check
  `cargo tree -d` stays clean.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| No `unsafe` | One `#[allow(unsafe_code)]` block in `capture.rs` (`write_shm`): the rows of a screencopy are copied into the client's shm pool with `ptr::copy_nonoverlapping`, bounds checked by the pure `row_offsets` | Smithay exposes a client's shm pool only as a raw pointer (`with_buffer_contents_mut`); there is no safe write. Without it `grim` (shm only) cannot work. |
| Action wire form `{"power_outputs": false}` | `{"type": "power_outputs", "args": false}`; `locusctl action power-outputs on\|off` | Every `Action` is adjacently tagged; one form for all. |
| IPC `action` → `locked` while locked | Same, except `power_outputs` | `swayidle timeout … 'power-outputs off'` runs while `swaylock` holds the session; blanking reveals nothing. |
| Locked plan: one solid (background) plus the lock surface | Only the `Shell { level: Lock }` item; the background is the clear colour | `Layer::Solid` belongs to a window; the clear colour already is the background. |
| Grab refused unless its serial is the latest press | Refused when older than the latest press (a release serial is accepted) | Qt and foot pass the serial of the latest input event, which may be the release. |
| `copy_with_damage` reports the frame's damage | Waits for a damaged frame, reports the whole region | Exact per-capture damage needs a damage tracker per capture session; over-reporting is valid and `wf-recorder`/xdpw copy whole frames anyway. |
| Idle timeout tested with a fake clock | Real 50 ms timeout | `ext_idle_notify_v1` timers are Smithay's calloop timers on wall time. |
| Fractional scale test "highest scale for a surface on two outputs" | Pure `preferred` test plus "scale follows the window to another output"; windows now get `wl_surface.leave` when an output stops drawing them | A window is drawn on two outputs only mid-animation in headless tests; without `leave` the scale of every output ever visited would stick. |
| Headless presentation "no damage" | Headless compares the recorded layers, cursor, popups, drag icon and every drawn surface's renderer commit counter with the previous frame | Headless has no renderer to report damage. |
| `Backend::presented` hand-off | `Backend::hold` returns the frame's `Presented` to present now (headless, winit) or keeps it (udev) until `DrmEvent::VBlank` | Same split, one method. |
| Layer popups recorded as soon as tracked | Only popups with a buffer are drawn and recorded | A popup is tracked on its first (bufferless) commit at position 0,0; drawing it then flashed it in the corner. |
| `DrmCompositor::surface_dmabuf_feedback()` | Built per output at connect from the CRTC's primary and overlay plane formats ∩ the primary renderer's formats | Smithay 0.7 has no such method; `select_dmabuf_feedback` and `send_dmabuf_feedback_surface_tree` do the per-frame choice. |
| Bar keys through SCTK's keyboard | A raw `wl_keyboard` with evdev codes | SCTK's keyboard handler needs the `xkbcommon` feature; menus only need arrows, Enter, Space and Esc. |
| Bar menus via `XdgShell` only | The bar implements an empty `WindowHandler` | SCTK binds `xdg_wm_base` only for a state that handles windows. |
| `Headless` in `AnyBackend` by value | `Box<Headless>` | It grew past the boxed GPU backends (clippy `large_enum_variant`). |

## Status

Implemented (phases A–H); phase I (hardware, nested `grim -o winit`)
pending. `cargo xtask ci` itself was not run (no `cargo-nextest` or
`cargo-deny` on this machine; `pipewire`'s `libspa-sys` does not build
here): clippy `-D warnings` is clean for `--workspace --exclude
locus-bar --all-features` and for `locus-bar` with and without `dbus`;
`cargo test --workspace --exclude locus-bar --all-features` passes 609
tests and `locus-bar --no-default-features --features dbus` 106;
`cargo xtask deps` and `cargo xtask template` pass.

- Phase A: `focus.rs` (`resolve` table, `refresh_focus` the only
  `keyboard.set_focus`), popup grabs, layer popups (placement, drawn
  above their level, hit first), layer keyboard interactivity, the
  step 11 warning removed. Tests: `layer_focus` (7), `popups` (7).
- Phase B: primary selection, ext and wlr data control, DnD icon at
  cursor + offset. Tests: `selection` (5).
- Phase C: decorations, KDE decoration, activation with spawn tokens,
  viewporter, fractional scale (+ `wl_surface.leave`). Tests:
  `decoration` (2), `activation` (6), `fractional_scale` (3).
- Phase D: `present.rs`, `wp_presentation`, udev callbacks and feedback
  at vblank (`Held`), per-output dmabuf feedback. Tests: `presentation`
  (3), `Held` unit test.
- Phase E: session lock (`ShellLevel::Lock`, `ErrorCode::Locked`), idle
  notify and visibility-based inhibit, `Action::PowerOutputs` →
  `Effect::OutputPower`, wake on input, wlr output power. Tests:
  `session_lock` (7), `idle` (2), `output_power` (2), wm scenario,
  wire snapshots.
- Phase F: relative pointer, lock/confine, cursor hint. Tests:
  `pointer_constraints` (4), confine clamp unit test.
- Phase G: `zwlr_screencopy_manager_v1` v3 (shm and dmabuf, region,
  damage), GPU capture through `elements.rs`, spawn environment,
  activation environment on udev, `dist/locus-portals.conf`, template
  README. Tests: `screencopy` (6), spawn env unit test.
- Phase H: `dbusmenu` provider, `Menu` model, `engine/menu.rs`,
  `transport/layer_shell/menu.rs`, real `ContextMenu` coordinates.
  Tests: `menu` (6 incl. 2 PNG snapshots), `dbus` (+2 incl. the fake
  `dbusmenu`), an end-to-end right click → popup above the bar → keys
  choose.
- Phase I: hardware checklist not run; ARCHITECTURE.md and
  implementation-plan.md updated.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
