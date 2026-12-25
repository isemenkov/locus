# Compositor shell (`locus-compositor`)

The imperative shell around the pure core. It is the only crate allowed to
know Smithay exists.

```
locus-compositor/src/
  lib.rs            Compositor::new(ValidConfig, BackendChoice) / with_clock / run(); test-support API
  error.rs          CompositorError + code()
  state.rs          LocusState: wm::State + Smithay protocol states + windows + outputs + backend,
                    output power
  focus.rs          KeyboardTarget, pure resolve (lock > exclusive layer > popup grab >
                    on-demand layer > wm focus): the one place the seat's keyboard is set
  present.rs        a frame's presentation feedback, frame callbacks, FIFO barriers and
                    commit timers: presented, discarded, or held until vblank
  capture.rs        Capture/CaptureTarget, writing rows into client shm, the waiting and
                    fenced captures screencopy and image copy capture share
  windows.rs        WindowId ↔ Smithay Window/ToplevelSurface map, props extraction
  backend/
    mod.rs          Backend trait (kind, render → damaged, hold (presentation until vblank),
                    schedule_frame, output_removed, VT switch, dmabuf feedback/import,
                    set_power, capture, capture_window), enum-dispatched AnyBackend
    elements.rs     the one layer → Smithay element walk (+ cursor, drag icon, popups,
                    lock surface), generic over the renderer; offscreen capture through it
    headless.rs     no GPU: records each frame's layers, cursor, popups, drag icon,
                    power and captures (background fill) per output
    winit.rs        feature "winit": nested window, GLES via elements.rs, host cursor hidden,
                    redraw-paced frames, resize → OutputChanged, close → Quit, dmabuf
    udev/           feature "udev": mod.rs (session, udev monitor, GpuManager, render, VT),
                    device.rs (GPU add/change/remove, connector scan, CRTC pick, vblank),
                    input.rs (libinput → key/PointerInput, InputConfig), edid.rs (libdisplay-info)
  handlers/         one file per protocol: compositor, xdg_shell (popups, grabs), seat, output, shm,
                    selection (data device, primary selection, ext + wlr data control, DnD icon),
                    layer_shell (zwlr_layer_shell_v1: LayerMap per output, exclusive zones, popups),
                    cursor_shape (wp_cursor_shape_v1), dmabuf (zwp_linux_dmabuf_v1, import by the backend),
                    decoration (xdg server side always; KDE server by default, echoes the mode
                    asked), activation (xdg_activation_v1),
                    viewporter, fractional_scale, presentation, session_lock (ext_session_lock_v1),
                    idle (ext_idle_notify_v1, zwp_idle_inhibit_manager_v1), pointer_constraints
                    (+ relative_pointer), screencopy (zwlr_screencopy_manager_v1 v3) and output_power
                    (zwlr_output_power_management_v1), the last two on wayland-protocols-wlr's
                    server bindings, input_method (zwp_text_input_v3, zwp_input_method_v2,
                    zwp_virtual_keyboard_v1, behind input.input_method), foreign_toplevel_list
                    (ext_foreign_toplevel_list_v1), image_capture_source (outputs and listed
                    windows), image_copy_capture (ext_image_copy_capture_v1), fifo (wp_fifo_v1,
                    wp_commit_timing_v1: barriers cleared with frames, timers for
                    hidden surfaces and commit targets)
  input.rs          key events → binding lookup → wm::Action; interception, binding repeat
  bindings.rs       compiled keymap: (mods, keysym) and (mods, wheel) → Action, built once from ValidConfig
  effects.rs        wm::Effect executor: configure, focus, animate, spawn, close, redraw, exit
  spawn.rs          Command → child process in its own process group, session environment
                    (activation token, XDG_CURRENT_DESKTOP=locus), activation-environment export
  frame.rs          scene + animations → locus-render plan per output, plus the surfaces it names
  convert.rs        f64 layout geometry → Smithay integer geometry
  ipc_server.rs     IPC listener + connection sources, request dispatch, event fan-out, caps
  pointer.rs        PointerInput (any backend) → hit-test, enter/leave/motion/button/axis, click-to-focus,
                    focus follows mouse, wheel bindings, clamp (relative motion across outputs), cursor status
  cursor.rs         xcursor theme loading per name, built-in arrow, animation frames
  outputs.rs        pure: pick_mode, arrange, configured (output config over a backend's spec)
  pacing.rs         pure: per-output vblank pacing state (Idle / Pending { redraw } / Paused)
                    and the frame held for its vblank
  client_supervisor.rs ClientSpec, Handoffs; spawns locus-bar, locus-wallpaper, locus-polkit, locus-secrets, locus-greeter and locus-lock with
                    their hand-offs on stdin (non-blocking, written from a calloop source), restarts with backoff;
                    Startup: autostart held until locus-secrets reports ready
  frame_stats.rs    per-output ring of the last 600 frames: frame time and its parts, damaged share, layer count
  log_control.rs    LogControl: the log filter seam behind the `log_filter` IPC request
  xwayland/         (feature `xwayland`) mod.rs: XwaylandSpec discovery, --test-listenfd-support,
                    lazy satellite spawn, crash-loop guard, debug-state status; sockets.rs: X
                    display search, lock file, abstract + path listeners, cleanup on drop
```

- **Loop.** `Compositor` owns the calloop `EventLoop`, the Wayland
  `Display` and `LocusState`. One turn: dispatch calloop sources (the
  display's poll fd, the listening socket, the winit window, a 1 s timer
  sending `Event::Tick` and reaping children, key repeat timers), then
  `dispatch_clients`, popup cleanup, a frame for every dirty output,
  `flush_clients`, then the IPC connections' queued output is written and
  finished connections are closed. `run` turns until the `Exit` effect
  clears `running`.
  The display stays outside the loop so no `unsafe` access to a calloop
  `Generic` is needed.
- **Backends.** `Backend` covers only what frames need (`render` with
  the bottom-to-top layers, `schedule_frame`, `output_removed`); input
  and output changes reach `LocusState` through calloop sources.
  `headless` (always compiled) renders nothing and records the `Layer`s,
  and a scheduled frame renders at the end of the loop turn; outputs come
  from `HeadlessSpec`, and its socket is none, `wayland-N`, or a path.
  `winit` shows one output `winit` at `0,0` sized to the window in
  logical px, scale rounded to 1/120; winit converts pointer events to
  `PointerInput` and nothing more. winit and udev draw through the same
  `backend/elements.rs` walk, so popups, clips, borders and the cursor
  cannot drift between them. `OutputSpec.physical` (make, model, serial,
  size in mm, refresh, exact pixel mode) is what `wl_output` reports;
  headless and winit say make `Locus`, 60 Hz.
- **udev** (feature `udev`). `LibSeatSession` (seatd or logind; without
  one, startup fails with `session` telling to run from a TTY). Every GPU
  udev reports is opened through the session into a `DrmOutputManager`
  (GBM allocator and exporter, formats `Argb8888`/`Xrgb8888`) and added to
  a `GpuManager<GbmGlesBackend>`. Drawing always happens on the primary
  GPU (`LOCUS_DRM_DEVICE`, else the seat's boot GPU, else the first);
  outputs of another GPU get a `MultiRenderer` copy. Connectors are named
  `<type>-<id>` as the kernel spells them; each connected one gets the
  first free CRTC its encoders allow (greedy, in connector order; none
  free → `warn!`, stays dark), `pick_mode`, the configured scale (else 1,
  no DPI guessing), a place from `arrange` (configured positions kept,
  others left to right after the rightmost configured edge, top-aligned)
  and its EDID make/model/serial; outputs that move when a connector
  comes or goes, or another output is scaled, get `OutputChanged`. Hotplug (`UdevEvent::Changed`)
  rescans; a removed secondary GPU removes its outputs; a removed primary
  GPU logs `backend` and quits. Session pause: DRM paused, libinput
  suspended, intercepted held keys dropped, pacing `Paused`; resume:
  devices reactivated, buffers reset, connectors rescanned, every output
  redrawn. Keyboard libinput devices are kept so `led_state_changed`
  lights their Num/Caps/Scroll Lock LEDs; a device added (hotplug, or
  re-added by libinput on resume) gets the current LED state.
  `XF86Switch_VT_n` (xkb's `Ctrl+Alt+Fn`) is checked before
  bindings and switches VT (not an `Action`). The active xkb layout
  (`layout_effective`) is compared after every key and after
  `next_keyboard_layout` / `prev_keyboard_layout` (the `wm` effect
  `SwitchKeyboardLayout`, smithay's `cycle_next_layout` /
  `cycle_prev_layout`); a change is published as
  `keyboard_layout_changed` with `short` from the configured
  `keyboard.layout` list. dmabuf feedback comes from
  the primary render node; imports go through its renderer. Each output
  keeps its own `RenderCache` (`RenderCache::fresh`: shaders shared), so
  its sweep never drops another output's elements.
- **Layer shell and usable area.** Layer surfaces map on the output they
  name, else the focused one, into Smithay's `LayerMap`. Every layer
  commit arranges the map (sending the initial configure on the first) and,
  when `non_exclusive_zone()` differs from the area `wm` has, sends
  `OutputChanged { area }`: tiles, dialogs and scratchpads stay inside
  the usable area, so a bar is never covered. A null-buffer commit unmaps
  the surface until its next initial commit; removing an output sends
  `closed` to its layer surfaces. Keyboard interactivity: `exclusive` on
  `top`/`overlay` takes the keyboard while mapped (the newest such
  surface wins); `exclusive` below the scene and `on_demand` take it on a
  click and lose it on a click on a window or when unmapped; `none`
  never. Bindings stay live whoever has the keyboard, except while
  `locus-polkit`'s or `locus-secrets`' prompt (an exclusive layer of
  namespace `locus-polkit` or `locus-secrets`) is the keyboard focus: then only the keyboard layout
  switches run and every other bound key reaches the prompt; VT
  switches still switch. Layer popups
  (`get_popup`) are placed by their positioner inside the layer's output,
  drawn above every surface of the layer's level once they have a buffer,
  and hit before them.
- **Keyboard focus** (`focus.rs`). `wm` owns window focus;
  `SetKeyboardFocus` updates `self.focus` and `activated`, then
  `refresh_focus` runs `resolve`: the lock surface (nothing while locked
  without one), the newest exclusive layer, a popup grab (beating an
  exclusive layer only when rooted in it, else dismissed), a clicked
  on-demand layer, the `wm` window. It runs after every effect batch and
  every layer, lock and popup change; `activated` follows `wm` only, so a
  launcher over a window does not deactivate it.
- **Popups and grabs.** `xdg_popup.grab` installs Smithay's
  `PopupKeyboardGrab` and `PopupPointerGrab` (a press on another
  client's surface or on nothing dismisses; keys go to the menu). A grab
  is refused (`popup_done`) when its serial is older than the latest key
  or button press, while locked, or when its root is gone. A grab that
  loses to an exclusive layer or the lock is dismissed and its keyboard
  and pointer grabs released. Popup geometry is the positioner,
  relative to its root's window geometry (not its surface, which may
  hold client-side shadows), unconstrained by flip, slide and resize into
  the output of its root: a window's popups into the output's usable
  area (minus exclusive zones, so a menu never slides under the bar), a
  layer surface's into the whole output.
- **Selections.** The clipboard and `zwp_primary_selection_v1` follow the
  keyboard focus; `ext_data_control_v1` and `zwlr_data_control_v1` are
  open to every client (no security context yet). Client drag-and-drop is
  Smithay's `DnDGrab`; the icon is drawn above everything but the cursor,
  at the cursor plus the offset the client attached it with.
- **Window protocols.** Decorations: xdg-decoration is server side
  always; no titlebar is drawn, borders are the decoration. The KDE
  manager advertises `Server` as its default (Qt follows it) and answers
  `request_mode` with the mode asked, as KWin and wlroots do: GTK3 binds
  only the KDE manager, draws its own decorations whatever the answer,
  and asks again whenever the answer differs, so forcing `Server` made
  it loop for the window's lifetime.
  `xdg_activation_v1`: a token is fresh when created with a serial of the
  latest press (or newer) by the client that had the focus for it, or
  when Locus exported it to a child it spawned (`XDG_ACTIVATION_TOKEN`
  and `DESKTOP_STARTUP_ID`, fresh 10 s by the compositor clock); a fresh
  token runs `FocusWindow`, any other known token only `Urgent`, unknown
  ones are ignored, each works once, and unused tokens expire after
  60 s. Viewporter is Smithay's; the render path honours it.
  `wp_fractional_scale_v1` and `preferred_buffer_scale` (rounded up)
  tell each window the highest scale among the outputs it is on (it gets
  `wl_surface.leave` once no longer drawn on one), layer surfaces their
  output's, on enter, on scale changes and on request.
- **Session lock** (`ext_session_lock_v1`). On `lock` every output draws
  only its lock surface (`ShellLevel::Lock`) or the background until it
  commits; `locked` is sent once every powered output rendered such a
  frame, checked again when one is turned off or unplugged. An output
  turned on later shows the lock from its first frame.
  Keys go to the lock surface of the output last clicked (the focused
  one at first); bindings are off except VT switching and the keyboard
  layout switches, which a password may need; IPC `action`
  answers `locked` (except `power_outputs`, and `lock` until `locked` was
  sent); screencopy and popup grabs
  fail, pending screencopies fail, image copy captures wait for the
  unlock. A second lock while a live locker holds
  it is refused (`finished`). A locker that dies leaves the session
  locked on the background (warned once); `locus-lock` is started again
  (Supervision below), another locker has to be, and takes over at once. Outputs plugged while locked draw the
  background. `unlock` restores focus and redraws. `lock_changed` (IPC
  topic `lock`) goes out with `locked` and on the unlock; `state` carries
  `locked` from the request on
  ([ipc](ipc.md)).
- **Input methods** (`input.input_method`, off by default).
  `zwp_text_input_manager_v3`, `zwp_input_method_manager_v2` and
  `zwp_virtual_keyboard_manager_v1` exist only when it is on, open to
  every client like data control: the input method reads every text
  field and a virtual keyboard types into the focused surface. Smithay
  moves text-input focus with the keyboard focus (windows, layer
  surfaces, popups) and sends keys to an input method that grabbed the
  keyboard; bindings are matched before the grab, so they still fire and
  their keys reach nobody. The manager is wrapped because smithay 0.7.0
  sends `unavailable` to the input method already bound: a second one
  gets an inert object that hears `unavailable`, the first keeps
  working. Candidate popups are `PopupKind::InputMethod` in the
  `PopupManager`, drawn with their parent's popups; the frame puts each
  under the text cursor rectangle and keeps it inside the parent's
  bounds (a window's usable area, a layer surface's output): moved left
  at the right edge, flipped above the cursor at the bottom, and sets
  that offset on the popup so the hit test agrees. While locked the
  keyboard grab is dropped before every key and on every focus refresh,
  text-input focus is cleared (so the input method is never activated
  on the lock surface) and virtual keyboard keys and modifiers are
  dropped; after unlock an input method grabs again on its next
  `activate`. A virtual keyboard's keymap goes only to clients: the
  seat's xkb state, and with it the layout IPC event, stays the real
  keyboard's.
- **Idle and power.** Every key, motion, button and scroll is activity
  for `ext_idle_notify_v1` (timeouts are the idle daemon's, on Smithay's
  calloop timers). An idle inhibitor counts only while its surface's
  window was in some output's last frame (or its layer surface is
  mapped). `Action::PowerOutputs(bool)` → `Effect::OutputPower`: off
  clears each output (udev: DRM `clear`, pacing paused) and renders
  nothing, the outputs stay in `wm`; any input turns them on again and
  is delivered. `zwlr_output_power_management_v1` drives the same
  per-output switch.
- **Display scale.** `Action::ScaleOutput` → `Effect::ScaleOutput`, which
  only queues the change: `handle_all` applies it once the effects of the
  event are done, because `change_output` feeds `wm` a new event whose
  configures the older ones must not overwrite. `OutputEntry.spec` is the
  output as its backend describes it; `resolved` puts the session scale,
  else the configured one, and the configured position over it. Session
  scales are kept by connector name, so an unplugged display gets its
  scale back; `Reset` removes the entry. The mode never changes: no
  modeset, and output captures keep their size. udev then runs `arrange`,
  so displays without a configured position move along; a configured one
  that overlaps another now gets a `warn!`. The cursor stays on the same
  pixel of the display it is on, also when that display moves. An `info!`
  line names the output and the new scale.
- **Pointer constraints.** `zwp_relative_pointer_v1` gets libinput's
  accelerated and raw deltas on every relative motion. A constraint
  activates when its surface has both pointer and keyboard focus (and the
  cursor is inside its region) and deactivates when either leaves.
  Locked: no absolute motion, the cursor stays; a cursor hint moves the
  cursor without motion events, so it is in place on unlock. Confined:
  motion is clamped into the region cut to the surface (the whole surface
  without one) with the same `clamp` as outputs.
- **Screencopy** (`zwlr_screencopy_manager_v1` v3). A frame offers shm
  `Xrgb8888`/`Argb8888` and, with a GPU, `linux_dmabuf` `Xrgb8888` at
  the output's pixel size or the region × scale; `copy` captures the
  output's next frame, `copy_with_damage` the next damaged one (damage
  reported as the whole region). winit and udev render the frame's
  element list again offscreen (udev on the primary GPU), read it back
  into shm or blit it into the dmabuf; headless fills shm with the
  background. The shm write is the compositor's one `unsafe` block:
  Smithay hands out a client pool only as a raw pointer. Wrong size or
  format, a locked session, an output off or gone → `failed`.
  `ready` follows the GPU: the blit into a dmabuf is only queued, so the
  capture finishes an empty frame on the dmabuf for Smithay's
  `SyncPoint` (an EGL fence after `glFlush`, else `glFinish`). A reached
  point sends `ready` at once; an exportable fence gets a oneshot calloop
  source and `ready` when its fd is readable; otherwise the capture waits
  on it in place. shm read-backs are already done. A frame destroyed
  while its fence waits drops the source; a lock or the output's removal
  fails it like a copy still waiting for a frame.
- **Image copy capture** (`ext_image_copy_capture_v1` with
  `ext_output_image_capture_source_manager_v1` and
  `ext_foreign_toplevel_image_capture_source_manager_v1`, all version 1,
  open to every client). What `xdg-desktop-portal-wlr` uses when it is
  there; with `wlr-screencopy` alone its 0.8.4 stops after one frame and
  offers no windows. Buffer check, capture and GPU fence are
  screencopy's (`capture.rs`). Constraints go out with the session: the
  source's pixel size, shm `Xrgb8888`/`Argb8888` and, with a GPU, the
  primary render node and `Xrgb8888` with the modifiers the renderer both
  draws into and imports.
  - A session's `changed` flag is set at creation and by every change of
    its source and cleared by a capture. A capture with it set is served
    at once, any other at the next change, so the last change before the
    source goes idle always arrives. Each frame reports the whole buffer
    as damaged. An output changes when a frame of it had damage; a window
    when its surface tree or a popup commits and, with `paint_cursors`,
    when the cursor on it moves or changes.
  - `update_image_copy` runs each loop turn before frames render: a
    source with a new size gets new constraints, then its waiting frame
    `failed(buffer_constraints)`; a source that is gone (output removed,
    window unmapped) gets `stopped`, its frame `failed(stopped)`.
  - Locked, output off or VT in the background: frames wait and hear
    nothing (the portal ends a share on `failed(unknown)`); every session
    counts as changed afterwards. A picture made before the lock still
    gets its `ready`.
  - A window is drawn alone by `Backend::capture_window` at the end of
    the loop turn: surface tree and popups cut to its geometry × the
    scale of its workspace's output (a closed scratchpad keeps the last
    one), over the background colour, without border, corners or dimming
    and whatever covers it. While a session captures it, a hidden window
    is not told `suspended` and gets frame callbacks after each capture
    and while one waits (the output may have owed it one when it hid),
    or its client would stop drawing: it draws at the capture's rate.
    Both end with its last session.
  - Cursor sessions are accepted and their capture session is `stopped`
    at once. A frame outlives its destroyed session, as the protocol
    asks.
- **Window list** (`ext_foreign_toplevel_list_v1`, Smithay's state). A
  window is listed from its first buffer until it unmaps, with its title
  and app id. Every client sees it, as IPC already shows them to every
  local program.
- **Environment.** Children get `XDG_CURRENT_DESKTOP=locus` and
  `XDG_SESSION_TYPE=wayland`. On udev, Locus runs
  `dbus-update-activation-environment --systemd WAYLAND_DISPLAY
  XDG_CURRENT_DESKTOP XDG_SESSION_TYPE LOCUS_SOCKET` (plus `DISPLAY` when
  the session has an X display) once at startup so
  D-Bus-activated portals (`xdg-desktop-portal-wlr`) find the session; in
  a systemd user session this also changes the activation environment
  of the user's other sessions (one desktop per user is assumed).
  `dist/locus-portals.conf` routes Screenshot and ScreenCast to `wlr`.
- **Pointer** (`pointer.rs`). Backends only convert events to
  `PointerInput { Motion, Relative, Normalized, Button, Axis }`; the
  cursor lives in global logical space. Relative motion (libinput) starts
  at the focused output's centre and goes through the pure `clamp`: a
  target on some output is taken as is, else it is clamped into the
  output the cursor is on, so the cursor crosses only where outputs
  touch and slides along edges otherwise; `Normalized` (absolute
  devices) maps onto the outputs' bounding box, then clamps. A cursor
  left off every output by an unplug or resize goes to the focused
  output's centre. Moving it schedules frames only on the outputs it
  left and entered. Hit order mirrors the draw order top-down: `overlay` layers, a
  fullscreen window and the scene items above it, `top` layers, the other
  scene items top-down (tiles clipped to the usable area, a fullscreen
  window to the output; popups first), then `bottom` and `background`. Smithay's default grab
  is the implicit grab: while a button is down the pressed surface keeps
  the pointer. When anything drawn changes, the surface under a still
  cursor is re-checked so `leave`/`enter` follow unmaps and scrolls.
  Click-to-focus: a press on a window without the keyboard runs
  `Action::FocusWindow` through `handle` first, then the press is
  delivered (at the pre-scroll position when the track moves, as in
  niri). A click on an on-demand layer surface gives it the keyboard
  (see Layer shell); while locked a click picks the output whose lock
  surface gets the keys. Focus follows mouse (`input.focus_follows_mouse`,
  sway's `yes`): pointer motion that puts the cursor on another window
  than the one under its previous position (both hit in the current
  scene) runs `Action::FocusWindow` through `handle`. Not while a grab
  is active or the session is locked, not for layer surfaces (an
  `on_demand` one keeps the keyboard until a click), and not when a
  window comes under a still cursor (map, scroll, animation): focusing a
  column scrolls the track, and following that would loop.
  Wheel bindings: an axis event from `AxisSource::Wheel` or `WheelTilt`
  whose direction is bound with the keyboard's held modifiers adds its
  `v120` to a per-axis `WheelSteps` count and runs the action once per
  120 (high-resolution wheels send fractions); a new direction or
  modifier set starts the count over. Bound axes are left out of the
  frame sent to the client, and an empty frame is not sent. Unbound
  axes, touchpad scroll and anything while locked reach the client.
  Lifted fingers: libinput ends a touchpad scroll with value 0 on each
  axis it moved; that becomes `wl_pointer.axis_stop`. Without it Firefox
  takes every later scroll for the first gesture, tied to the area where
  it began, and no app starts momentum scrolling.
- **Cursor.** `SeatHandler::cursor_image` (`wl_pointer.set_cursor`, and
  `wp_cursor_shape_v1` mapped by Smithay to `CursorIcon` names; Smithay
  ignores stale serials) stores the status and redraws the output under
  the cursor; pointer motion onto no client surface resets it to
  `default`. The cursor is not a `locus-render` layer: `frame.rs` adds it
  to the frame of the output it is on, and `elements.rs` draws it on top
  (`Kind::Cursor`, so `DrmCompositor` uses the cursor plane) at scale 1
  whatever the output's, so `XCURSOR_SIZE` is physical pixels: a client
  surface with its hotspot at the cursor (it gets frame callbacks; its commits
  redraw), or a theme image from `cursor.rs` (`XCURSOR_THEME`/
  `XCURSOR_SIZE`, default `default`/24, nearest nominal size, multi-frame cursors animated by their delays;
  unknown names → `default`, no `default` → a built-in arrow). Hidden →
  nothing. Idle hiding (`input.cursor.hide_after_ms` > 0, as sway's
  `hide_cursor`): pointer input of any kind stamps `pointer_idle`; a
  calloop timer (and `tick()`) runs `hide_check`, which, once the timeout
  passed and no grab is active, stops drawing the cursor (also in
  screencopy) and sends a focus-less motion so the client gets `leave`.
  The position is kept; `pointer_refresh` leaves the focus empty. The
  next pointer input draws it again and re-enters the surface under it
  before handling the event, so a click lands as usual; keyboard input
  does not show it. winit hides the host cursor. Children inherit the user's
  `XCURSOR_*` from the environment; nothing is set.
- **Client supervisors.** One `ClientSupervisor` each for the bar, the
  wallpaper, the polkit agent and the Secret Service, set by
  `HeadlessSpec.bar`, `.wallpaper`, `.polkit` and `.secrets`:
  `ClientSpec { Disabled, Auto, Command }` (headless default
  `Disabled`; winit, udev and the `locus` binary `Auto`: `LOCUS_BAR` /
  `LOCUS_WALLPAPER` / `LOCUS_POLKIT` / `LOCUS_SECRETS`, else the binary
  of that name beside the executable, else on `PATH`). The bar runs when
  the config enables it, the wallpaper when the config names an image,
  the polkit agent unless the config turns it off ([polkit](polkit.md)),
  the Secret Service unless `secrets.mode` is `off`
  ([secrets](secrets.md)). Each is spawned through `spawn.rs` with stdin
  piped, gets its hand-off (`BarHandoff`, `WallpaperHandoff`,
  `PolkitHandoff`, `SecretsHandoff`) as one JSON object and stdin
  closed; the wallpaper starts first, then the bar, the agent and the
  Secret Service, all before autostart. A fifth, `HeadlessSpec.greeter`
  (`LOCUS_GREETER_BIN`, `GreeterHandoff`), runs only for a
  `ValidConfig::for_greeter` config, where the other four are off and
  the activation environment is not exported. A sixth, `HeadlessSpec.lock`
  (`LOCUS_LOCK`, `LockHandoff`), is started by `Action::Lock`
  (`Effect::Lock`) unless it runs or the session is locked already, never
  in greeter mode ([lock screen](lock.md)).
- **Autostart wait.** `Compositor::autostart` only asks while a wait is
  open; the event loop runs the autostart commands and start presets,
  in the same order, when it closes. Only `locus-secrets` opens one: its
  stdout is a pipe read by a calloop source, and the wait closes on its
  `ready` line, on its stdout closing (it gave way, failed or exited),
  or after 1 s by the compositor clock (`secrets_not_ready`, checked by
  a timer and the tick). A failed spawn or `Disabled` opens none.
  Frames, input and IPC keep running meanwhile. Once per session:
  autostart has run before any restart. The time waited is logged at
  debug level.
- **Supervision.** The 1 s tick notices an exit;
  restarts wait 1 s doubling to 30 s, reset after 60 s alive; exit code
  3 or a failed spawn stops that client's supervision. Times come from
  the compositor clock. The lock screen is restarted only while the
  session is locked and no other locker holds it, then whatever its exit
  code and also after a failed spawn. The compositor ends with the greeter: exit 0
  stops it; exit 3, a failed spawn or three exits in a row within 10 s of
  their start make `Compositor::new` or `run` return
  `CompositorError::Greeter` ([login screen](greeter.md#supervision)).
- **Windows.** A toplevel is announced (`WindowPending`) on its initial
  commit, before any buffer, with props from `xdg_toplevel` (`app_id`,
  `title`, `parent` resolved to a known `WindowId`, min/max size where
  both dimensions are set); the first configure carries the size it will
  get. It is announced on that commit even if a configure already went
  out before it; if the commit also carries a buffer it maps there too.
  `set_fullscreen` / `unset_fullscreen` become `WindowFullscreen` (the
  `output` argument is ignored: the window goes fullscreen where it is);
  one made before the initial commit is kept on the entry and sent with
  `WindowPending` in one batch (`LocusState::handle_all`), so the first
  configure already carries the output size and the `fullscreen` state.
  A request `wm` does not act on still gets a configure.
  `Configure { fullscreen }` sets or clears `xdg_toplevel` `fullscreen`.
  Outputs report their whole rect as `bounds`. `set_maximized` is
  ignored (Locus has no maximized state): the window tiles, and no
  configure is sent before its initial commit. It enters the output `wm` predicts for it (else the focused one)
  and gets that output's preferred scale, so its first buffer is drawn
  sharp. It maps (`WindowMapped`, with the props it has then) on its
  first buffer commit: layout, focus and content change in one frame, and
  no placeholder is drawn. An xdg-activation request before the first
  buffer is kept on the entry and sent right after `WindowMapped`.
  It unmaps on destroy or a null-buffer commit; a later initial commit
  announces it again under a fresh id (ids are never reused). Title, app id
  and parent changes and committed min/max changes send
  `WindowPropsChanged`; each new committed geometry size sends
  `WindowSizeChanged`. Popups are tracked by Smithay's `PopupManager`,
  constrained to the usable area of the output their root window is
  drawn on, and never reach `wm`.
- **Effects.** `Configure` sets the pending size (`0×0` = client
  chooses) and `suspended` when not visible; tiles always carry the four
  `tiled_*` states and `activated` follows `SetKeyboardFocus`. Each touched
  window gets one configure at the end of the batch. `RequestClose` sends
  `close`; `Spawn` runs the command with `WAYLAND_DISPLAY` set to Locus's
  socket, `LOCUS_SOCKET` to the IPC socket, a fresh activation token in
  `XDG_ACTIVATION_TOKEN`/`DESKTOP_STARTUP_ID` (each removed when there is
  none; the compositor never calls `set_var`), `DISPLAY` set to the
  session's X display or removed, and without the host's
  `WAYLAND_SOCKET`, so a client that cannot use this session
  fails instead of opening on the host; `Redraw` marks an output
  dirty; `OutputPower` switches every output's display; `ScaleOutput`
  is queued (Display scale); `Exit` stops the loop and leaves children running. `Broadcast`
  becomes a `locus_ipc::Event`, encoded once and queued on every
  connection subscribed to its topic, in effect order. `StartAnimation` goes to the
  compositor's `AnimationSet<WindowId>` (retargeting a running one). A
  window leaving every scene keeps its animation only if it started in
  the same batch (a hidden scratchpad, a tile panned off): it is a ghost
  until the animation ends. A tile leaving without one (workspace switch,
  window sent away) cuts its output's ghosts; other animations of windows
  in no scene are dropped.
- **Keys.** A press whose chord matches a binding becomes
  `Event::Action` and is intercepted, and so is that key's release.
  Holding it repeats the action at the xkb repeat delay/rate, except
  `Spawn`, `Close`, `Lock`, `Quit`, `ToggleScratchpad`, `RunPreset`, the
  keyboard layout switches and `ScaleOutput`. Clients repeat the
  keys they receive from `wl_keyboard.repeat_info`.
- **Frames.** `Redraw`, commits and an animating previous frame call
  `schedule_frame(output)`: headless marks the output dirty, winit asks
  the host for a redraw and renders on `WinitEvent::Redraw`, so an
  animation runs at the host's pace instead of spinning the loop. udev
  paces by vblank (`Pacing`): an idle output renders at the end of the
  turn; while a flip is pending a request is remembered and the frame
  renders after `DrmEvent::VBlank` (`frame_ready(id)`); a frame without
  damage queues nothing and the output stays idle. A rendered frame's
  `wp_presentation` feedback and frame callbacks (`present.rs`) are
  presented at once by headless and winit (flags none, refresh from the
  mode; headless tells damage by comparing what it recorded and each
  surface's commit counter), held by udev until the flip's vblank
  (timestamp and sequence from the DRM event, `VSYNC | HW_CLOCK |
  HW_COMPLETION`; without a usable timestamp, now and no `HW_CLOCK`) and
  dropped, callbacks kept for the next frame, on pause or power off; a
  frame without damage discards its feedback and sends its callbacks
  right away. `wp_fifo_v1` and `wp_commit_timing_v1` are always on, in
  Smithay's managed mode (blockers on the commit). A frame takes the
  FIFO barriers of the surfaces it draws (subsurfaces and popups
  included) with their feedback and signals them where it presents or
  discards that feedback; a dropped frame gives them back. It also takes
  the barriers of surfaces its output's previous frame drew and this one
  does not, and an output powered off or removed signals those of its
  last frame. A commit that sets a barrier on a surface its output's
  latest frame drew schedules a frame there; on any other surface
  (hidden workspace, closed scratchpad, output off, never shown) it arms
  a timer of the refresh of the output that last drew it, or 1 s without
  one, that signals the barrier unless the surface is shown by then. So
  a FIFO client keeps its pace while hidden and gets no frame callbacks.
  Commit timers clear at a presentation up to the next one (vblank time
  plus one refresh on udev, the frame's time on headless and winit) and,
  for an idle output or a hidden surface, at the target itself: a
  pre-commit hook arms a timer when a commit carries a target. udev sends every drawn surface per-output dmabuf feedback
  after each frame: a scan-out tranche (renderer ∩ primary and overlay
  plane formats) when its element went to or failed for a plane, the
  render feedback otherwise. Each frame is `locus-render`'s plan of the
  scene at one `now`: windows at their animated frame, ghosts at their
  last stack position, the background as the clear colour. Popups are
  drawn above their window, unclipped, placed from the window geometry
  origin as Smithay's hit test places them (`Frame::window_popups`). Frame callbacks and
  `wl_surface.enter` go to the windows drawn, only after a successful
  render; an output whose frame still moves schedules the next one, so
  an idle session renders nothing. Finished animations are pruned by
  time after each pass.
- **IPC.** `HeadlessSpec::ipc` is `IpcSpec::None` (default), `Auto` or a
  path; winit and the `locus` binary use `Auto`, which places the socket
  after the Wayland one (`$XDG_RUNTIME_DIR/locus/<wayland name>.sock`), so
  nested sessions do not collide. Startup creates the directory `0700`,
  refuses an existing one that is not ours or is open to group/others,
  replaces a stale socket file (connect refused), refuses a live one
  (code `ipc`), and removes the file on drop. The listener and every
  connection are calloop `Generic` sources over duplicated descriptors
  of non-blocking `std` sockets, so the sockets live in `IpcServer` and a
  callback names only a connection id; sources are removed at the end of
  the turn, outside dispatch. Requests are read up to 64 KiB per wakeup
  and answered in order: queries from `wm.snapshot()`, `action` through
  `handle(Event::Action)` exactly like a binding, answered `ok` after its
  effects (`no_output` when no output is connected, except `spawn`,
  `lock`, `power_outputs` and `quit`; `locked` while the session is
  locked, except `power_outputs`; `internal` when the lock screen cannot
  be started). Output is queued and written at the end of the turn; a full
  socket registers a `WRITE` source until drained. A connection with more
  than 4 MiB unwritten is dropped with a `warn!`; a line over 1 MiB gets
  `request_too_large` and the connection closes after the reply. A client
  that half-closes still gets its replies; a subscribed one stays until
  a write fails.


- **One thread, one state, no locks.** calloop owns `LocusState`, and every
  callback gets `&mut LocusState`. No `Arc<Mutex<_>>` anywhere in the
  compositor. Work that must leave the thread (spawned children, background
  watchers) reports back through `calloop::channel`.
- **No async runtime in the compositor.** No tokio. IPC sockets, timers,
  signals and child reaping are all calloop sources.
- **Translation boundary:** Smithay types stop at `handlers/` and
  `windows.rs`. Handlers convert to `wm::Event`, call `state.wm.handle`,
  and hand the effects to `effects.rs`. No handler implements placement
  logic.
- **Backend features:** `winit` and `udev` are Cargo features;
  `locus-compositor` defaults to `winit` only (cheap tests), the `locus`
  binary to both. `xwayland` is a feature that launches
  `xwayland-satellite`, following the Niri precedent, rather than embedding
  X11 window management. Satellite presents X11 windows as ordinary
  `xdg_toplevel`s, so `wm` and `rules` treat them like any toplevel. They
  stay identifiable (satellite is one client Locus spawned) if a rule ever
  needs a `from_xwayland` flag; until then there is no X11-specific role.
- **XWayland** (step 15). Locus owns the X display: at startup it takes
  the first free `:N` (`O_EXCL` lock `/tmp/.X{N}-lock` with its pid, a
  dead or unreadable owner's lock replaced once; abstract
  `@/tmp/.X11-unix/XN` and path `/tmp/.X11-unix/XN` bound; any failure
  moves to `N+1`, up to `:32`), so `DISPLAY` is known before any child
  exists and survives satellite restarts. Both listeners are level
  `Generic` sources; the first readable one is noted in the callback and
  handled after dispatch: the sources go and `xwayland-satellite :N
  -listenfd A -listenfd B` is spawned (session environment without
  `DISPLAY`), accepting the waiting client itself. The listeners'
  `FD_CLOEXEC` is cleared only around that `spawn()`, which is safe only
  while this is the one thread that spawns: a spawning thread added later
  must replace the toggle. The 1 s tick reaps satellite; an exit re-adds
  the sources, three exits within 5 s of their spawn in a row close the
  listeners (X clients fail fast) and keep the lock and `DISPLAY`. Startup
  runs `--test-listenfd-support` (1 s timeout) first. Config
  `xwayland.enabled = false`, no binary (`LOCUS_XWAYLAND_SATELLITE`, else
  `PATH`), an old one or no free display: no `DISPLAY`, never an error.
  Drop removes the socket file and the lock. X11 windows are the mapped
  windows of the client whose credentials carry satellite's pid, counted
  for `debug state`.
- **Client misbehaviour is never a crash.** Protocol violations post a
  protocol error to that client. A panic inside a single client's handling
  is a bug, caught in debug builds by `debug_assert!`s, never by
  `catch_unwind`. A client that stops reading is disconnected when its
  socket buffer fills; others are unaffected.
- **No blocking write to a peer on the loop thread.** Wayland clients are
  written by Smithay without blocking, IPC connections through their
  queues, and the bar's hand-off through a non-blocking pipe from a
  `Generic` write source that closes stdin when done (`EPIPE` from a bar
  that exits first ends it). A stopped bar with a hand-off larger than the
  pipe buffer leaves the loop running. The event log is a regular file.
- **Event log** (step 16). `LOCUS_RECORD=<path>` (read by `locus::run`,
  file `0600`, truncated, a warning that it holds window titles) makes
  `Compositor::recording` start a `locus_wm::log::Recorder` before the
  first output is added. `LocusState::handle` reads the clock once and
  gives `wm` that instant, so the log holds exactly what `wm` saw. A
  write error is logged once and stops the recording, never the session;
  `run` writes the final checkpoint on a clean exit. A log from winit and
  one from udev differ for the "same" session (bar zones, tick timing).
- **Panic hook.** `locus::run` installs a hook that logs the panic with
  its location (and a backtrace when `RUST_BACKTRACE` asks) through
  `tracing`, so it reaches the journal, then runs the default hook. The
  event log needs no flush. `panic = "unwind"` stays: under udev, `Drop`
  restores the VT; `abort` would leave a dead console.
- **Frame statistics.** Every rendered frame pushes its time, damaged area over output area (headless
  from its layer diff, winit from the damage tracker; udev does not
  report it) and layer count into its output's ring (600, allocated
  once). `frame_stats` answers with p50/p95/p99/max per output. Times:
  `cpu_us` is the wall time from frame start to submission (GPU time not
  included), `build_us` the plan plus the element build (`Rendered`
  carries the backend's share; headless builds none), `render_us` the
  rest (GL calls, submission), `busy_us` the loop thread's own CPU time
  over the frame (`CLOCK_THREAD_CPUTIME_ID`; Mesa's threads are not in
  it). `cpu_us` far over `busy_us` means waiting: for a CPU, the driver
  or the kernel. Each series is ranked on its own, so percentiles of the
  parts do not add up to those of `cpu_us`. Budget: `build_us` under
  1 ms p99 at 20 windows; [actuals](testing.md#budgets).
- **Client debug tools** (change 042). `state` lists every entry of
  `Windows`, not only the mapped ones: status from the entry's id and
  `has_buffer` (`wm` sees a window as pending exactly until the commit
  that sets `has_buffer`), `buffer` from the renderer surface state, pid
  from the client's credentials. `XdgShellHandler` logs the requests it
  does not act on at `debug`; `toplevel_commit` warns once per entry
  (`warned_unannounced`) when a toplevel without an id commits a buffer.
  The log filter is behind `LogControl`: `locus::run` hands over its
  `reload` handle with `Compositor::set_log_control`; without one the
  compositor only stores the string.
- **Hit-testing where things are drawn.** A window mid-animation is hit at
  its animated rect, as the planner draws it, and an ending animation
  refreshes the pointer focus.
