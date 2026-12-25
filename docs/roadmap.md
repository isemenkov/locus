# Locus — Roadmap

Where Locus stands and how it got there. Steps 0–16 built it, pure core
first (morphly's "core end to end before anything else"), so the
compositor shell was written against a core that was already tested;
every step is done, manual checklists included, and
`v0.1.0` is tagged. Work since then runs as numbered change requests.
Each step and change has a plan under [plans/](plans/); how plans are
written and what every change must update is in [process.md](process.md).
The design itself is in [architecture/](architecture/README.md).

## Steps

### Step 0 — Scaffolding (done)
Cargo workspace root (`resolver = "3"`, `[workspace.package]`,
`[workspace.dependencies]`, `[workspace.lints]`), `rust-toolchain.toml`,
`deny.toml` (license allowlist, advisories, duplicates), empty member crates
wired per the dependency DAG, `xtask` (lint, deny, snapshot review), CI
skeleton (fmt, clippy, nextest, deny).

### Step 1 — Core (done)
`locus-core`: ID newtypes over `NonZero*`, `euclid` geometry with
`Logical`/`Physical` units + `Scale`, `WindowProps`/`WindowRole`,
`LayoutKind`, `ColumnWidth`, `ScratchpadName`, `Action` vocabulary,
`StateChange`, `Clock` trait + fake clock for tests.

### Step 2 — Layout (done)
`locus-layout`: `WorkspaceView` → `Arrangement` via enum-dispatched
`arrange` for Scroll (columns, gaps, hard-stop clamping, minimal scroll to
focused column), Stack (top window full area, rest hidden tiles), Grid
(`ceil(sqrt(n))` columns). `place_overlay`, `place_scratchpad`. `proptest`
invariants + `insta` ASCII-strip snapshots.

### Step 3 — Rules (done)
`locus-rules`: `Matcher`/`Pattern`/`RuleEffects`/`RuleExample`,
`RuleSet::compile` (regex + globset, loud errors naming the rule, rule
without positive example rejected, examples verified at compile),
required-app-id prefilter index, declaration-order `resolve`.

### Step 4 — Animation (done)
`locus-anim`: `Animation`, `Easing` enum (`Linear`, `EaseOutCubic`,
`CubicBezier`), retarget-from-current-rect, `AnimationConfig` with
disabled = duration 0, keyed `AnimationSet`. Tests driven by fake `Clock`,
`proptest` invariants, `insta` curve table.

### Step 5 — WM core: track + workspaces (done)
`locus-wm`: `State`, `Event`, `Effect`, `handle`. Single output, workspaces
with per-workspace layout/scroll/order/focus memory, track ops (focus
next/prev no-wrap, move column, resize/set width, close slides neighbours),
layout switch keeping order and focus, rule-driven placement on map.
Scenario tests + debug-build invariant check after every `handle`.

### Step 6 — WM core: overlays, scratchpads, outputs (done)
Dialog detection → overlay set via `place_overlay`; scratchpad lifecycle
(pending spawn, claim on map, toggle, global vs per-output, urgent);
multi-output pools, `FocusOutput`/`SendToOutput`, output hotplug
(migration to primary, nothing closed); `StateSnapshot` serialization.
Animation requests emitted as effects.

### Step 7 — Config (done)
`locus-config`: schema types (`serde::Deserialize` from day one), plain
builder API, `validate()` → `ValidConfig` (duplicate bindings, undefined
scratchpads, rule examples), `xkeysym` keys + `bitflags` modifiers.
`locus::default_config()`, `config-template/` crate with
`config_is_valid` test.

### Step 8 — Compositor bring-up (winit) (done)
`locus-compositor` with `winit` feature: calloop loop, `LocusState`,
`windows.rs` id map, `compositor`/`xdg_shell`/`seat`/`output` handlers →
`wm::Event`, `bindings.rs` keymap, `input.rs` keyboard → `Action`,
`effects.rs` executor (configure, focus, spawn, close). Plain solid rects
first, then real client surfaces. `locus` composition root + `run(config)`.
Integration tests with in-process `wayland-client` test clients.

### Step 9 — Render (done)
Borders take space in `wm` (`WmConfig::border_width`, `Scene` items with
frame + content). `locus-render`: pure `Planner` (layers: surfaces or
solids, borders, scrim below the lowest dialog, ghosts of windows sliding
out) and, behind `gles`, `RenderCache` with the embedded border and
rounded-clip shaders (named failures, code `shader`), `Border`,
`RoundedClip`, solids with stable ids so `OutputDamageTracker` redraws
only what changed. `frame.rs` feeds the compositor's `AnimationSet`;
winit renders on redraw requests while anything moves. See
[09-render.md](plans/steps/09-render.md) for status.

### Step 10 — IPC + locusctl (done)
`locus-ipc`: `Request`/`Event`/`Envelope`/`IpcError` + `ErrorCode`,
newline-JSON `Codec`, client, `insta` schema snapshots, codec round-trip
proptest. `ipc_server.rs` calloop source at
`$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock` (`0700`), subscriptions fed
from `Effect::Broadcast`. `locusctl` (`clap`): `action`, `subscribe`,
`debug state`. See
[10-ipc.md](plans/steps/10-ipc.md) for status.

### Step 11 — Bar engine + navigator widgets (done)
`locus-bar` process: hand-off JSON on stdin, layer-shell transport per
output, engine (layout groups, `tiny-skia` decorations, `cosmic-text` font
stacks), `locus_ipc` provider, workspaces widget with minimap +
scratchpad zone, layout and title widgets, click → `Action` over IPC.
Compositor: `zwlr_layer_shell_v1` with exclusive zones shrinking the wm
area, layer items in the plan, backend-independent `pointer.rs`
(click-to-focus, implicit grab), `bar_supervisor.rs` spawn/restart with
backoff. `Action::FocusWindow`. PNG paint snapshots. See
[11-bar-engine.md](plans/steps/11-bar-engine.md) for status.

### Step 12 — Bar system widgets (done)
Providers as calloop sources: sysfs (battery), PipeWire (volume), `zbus`
on dedicated thread (SNI tray, MPRIS, NetworkManager), script
(line-per-update stdout). Widgets: clock, battery, volume, network, tray,
mpris, `custom_script`, `ipc_text`. IPC `set_bar_text`/`bar_texts`,
`locusctl bar-text`. See
[12-bar-widgets.md](plans/steps/12-bar-widgets.md) for status.

### Step 13 — udev backend (done)
`udev` feature: DRM/KMS, libseat session, libinput (feeding step 11's
`PointerInput`), cursor rendering and client cursor images, pointer
motion across outputs, output hotplug into `OutputAdded/Removed/Changed`,
multi-GPU basics, per-connector output config and libinput settings,
`linux_dmabuf` (moved from step 14: Mesa GL clients need it). See
[13-udev.md](plans/steps/13-udev.md).

### Step 14 — Daily-driver protocols (done)
Layer-shell keyboard interactivity and popups for third-party clients
(and for the bar: tray context menus over `com.canonical.dbusmenu`), `data_device`, `xdg_decoration`,
`xdg_activation` (→ urgent), `fractional_scale`, `viewporter`,
`presentation`, per-surface dmabuf scanout feedback, `session_lock`, `idle_inhibit`, screencopy +
portal support; also `primary_selection`, data control, `idle_notify`, output power,
`relative_pointer`/`pointer_constraints` (moved from step 13). See
[14-protocols.md](plans/steps/14-protocols.md). For step 15
Locus now advertises what `xwayland-satellite` uses from its host:
`wp_viewporter`, `zwp_linux_dmabuf_v1`, `zwp_primary_selection_v1`,
`zwp_relative_pointer_v1`, `zwp_pointer_constraints_v1`,
`xdg_activation_v1`, `wp_fractional_scale_v1`, `zxdg_output_manager_v1`;
running satellite on hardware (step 14 phase I) confirmed the list.

### Step 15 — XWayland (done)
`xwayland` feature launching `xwayland-satellite` as a supervised child,
`DISPLAY` exported to spawned processes. No X11 code in Locus: satellite
presents X11 windows as ordinary `xdg_toplevel`s, so they go through the
normal rules and dialog detection. Verify satellite's required protocols
against step 14. Risks to check with real X11 apps: parent and size hints
reaching Locus (dialog detection depends on them), X11↔Wayland
drag-and-drop limits, blurry or mis-sized X11 apps under fractional scale,
popup/menu/tray placement.
Locus owns the X display (lock + sockets) and starts satellite on the
first X client. See
[15-xwayland.md](plans/steps/15-xwayland.md) for
status.

### Step 16 — Hardening (done, `v0.1.0` tagged)
Recorded event-log replay as regression suite, performance pass (frame
time, damage coverage, rule prefilter under large rule sets), crash
isolation checks (bar kill/restart, misbehaving clients), packaging
(session file, `.desktop` entry), release of tagged `locus` for the
template crate's git dependency. Implemented: `LOCUS_RECORD` event logs
with `cargo xtask replay` and a replay suite of recorded seed logs,
`divan` benches and a title-regex prefilter, frame statistics
(`locusctl debug frames`) and damage tests, the crash-isolation suite
with a non-blocking bar hand-off, the session entry, `locus-session` and
`cargo xtask install`, `CHANGELOG.md`, `cargo xtask release-check` and the
tag workflow. `v0.1.0` tagged 2026-10-11 (with change 001). The combined manual run of steps 9–15's checklists and a display manager
starting the session, meant for before the tag, passed 2026-10-31. See [16-hardening.md](plans/steps/16-hardening.md).

## Change requests

Every change request gets a plan in [plans/changes/](plans/changes/)
before code is written ([process](process.md#change-requests)). The row
is added with status `planned` and updated when the change lands.

| # | Change | Plan | Status |
| --- | --- | --- | --- |
| 001 | First-party wallpaper tool: `locus-wallpaper` client with per-workspace images | [001-wallpaper](plans/changes/001-wallpaper.md) | released in `v0.1.0` |
| 002 | Documentation reorganization: `docs/` by kind, architecture split per section, root README, one process doc | [002-docs-reorg](plans/changes/002-docs-reorg.md) | done |
| 003 | Release test passes between releases: `this_checkout_names_one_tag` checks the template against the last released version | [003-release-test-between-releases](plans/changes/003-release-test-between-releases.md) | done |
| 004 | Keyboard LEDs follow Num/Caps/Scroll Lock on udev; `keyboard.numlock` turns Num Lock on at start | [004-keyboard-leds](plans/changes/004-keyboard-leds.md) | done |
| 005 | New windows join the layout on their first buffer: configured at their future size on the initial commit, no border-colour placeholder | [005-map-on-first-buffer](plans/changes/005-map-on-first-buffer.md) | done |
| 006 | Every change bumps the version and gets a changelog section; features and breaking changes are tagged automatically by CI | [006-version-per-change](plans/changes/006-version-per-change.md) | done; first `make release` `v0.5.13` (CI tagging removed in 019) |
| 007 | Native bar widgets replacing the template's scripts: `net_speed`, `bluetooth`, `microphone`, `temperature`, `cpu`, `memory`, `date` | [007-native-bar-widgets](plans/changes/007-native-bar-widgets.md) | done |
| 008 | Powerline decorations shape both ends from their neighbours: same-way segments nest (`>===>`), screen-edge ends are flat | [008-powerline-joints](plans/changes/008-powerline-joints.md) | done |
| 009 | Pending scratchpads close on the event that drops their last pending claimant once the timeout has passed, not on the next tick | [009-pad-expiry-on-every-event](plans/changes/009-pad-expiry-on-every-event.md) | done |
| 010 | Widget options move into the bar's widget lists, one set per instance; `bar.widgets` and `date` removed | [010-per-instance-widget-options](plans/changes/010-per-instance-widget-options.md) | done |
| 011 | Bar icon size (`icon_size` for glyph icons), `layout` widget icon form, `keyboard_layout` widget with layout switching actions and IPC event | [011-bar-icons-and-keyboard-layout](plans/changes/011-bar-icons-and-keyboard-layout.md) | done |
| 012 | Icons drawn as their own pieces (`{icon}`, workspace icons, tray) so `icon_size` reaches every icon; `hide_<state>` options on bluetooth, battery, network, volume, microphone, mpris | [012-bar-icon-pieces-and-hide-options](plans/changes/012-bar-icon-pieces-and-hide-options.md) | done |
| 013 | Labels no longer cut to `…` by float round-off (network icon shown as `..`); `icon_gap` between icons and text; template padding 8 | [013-bar-fit-and-icon-gap](plans/changes/013-bar-fit-and-icon-gap.md) | done |
| 014 | Template bar icons from Material Design, by level where widgets support it; muted volume and microphone and disconnected network keep the widget foreground; `icons_muted` for volume and microphone | [014-template-icons-and-muted-colour](plans/changes/014-template-icons-and-muted-colour.md) | done |
| 015 | Mutation testing with `cargo-mutants` on the pure crates: `cargo xtask mutants`, run locally over a diff or in full, split in shards | [015-mutation-testing](plans/changes/015-mutation-testing.md) | done (`0.5.6`) |
| 016 | Weekly dependency check: `make deps-check` reports newer crates, toolchain, tools and actions, and advisories; session-start rule when the last check is 7+ days old | [016-dependency-check](plans/changes/016-dependency-check.md) | done |
| 017 | Dependency upgrade from the first check: zbus 6 with the D-Bus thread on its runtime (drops unmaintained `zvariant`, `zbus_names`), resvg 0.49, compatible crate updates, Rust 1.99.1, nextest, binstall, `actions/checkout` v7 | [017-dependency-upgrade](plans/changes/017-dependency-upgrade.md) | done |
| 018 | Faster, smaller dev builds: dependencies without debug info, template check on the shared target dir, stale artifacts swept on a toolchain change, `make clean-target` | [018-faster-builds](plans/changes/018-faster-builds.md) | done |
| 019 | Local CI and releases only: GitHub workflows removed, `make release` checks, tags, pushes and drafts the GitHub release; mutation testing plan made local | [019-local-ci](plans/changes/019-local-ci.md) | done |
| 020 | Tests for the missed mutants of the first mutation run in `locus-anim`, `locus-config`, `locus-core`; Bézier solver split into Newton and bisection halves, each tested | [020-mutants-anim-config-core](plans/changes/020-mutants-anim-config-core.md) | done |
| 021 | Tags on request with written tag-due rules (breaking, security, wire format, template); `make ci` warns on a due tag instead of requiring one per feature | [021-tags-by-decision](plans/changes/021-tags-by-decision.md) | done |
| 022 | Profiling and optimization: `cargo xtask profile` and `make profile` (perf flamegraphs), headless frame bench, measured baseline, release profile with LTO, fixes for measured hotspots | [022-profiling](plans/changes/022-profiling.md) | implemented, real-session measurement pending |
| 023 | Tests for the missed mutants of the 2026-10-31 full mutation run in `locus-ipc`, `locus-layout`, `locus-rules`, `locus-wm`: stale error replies, grid spacing, rule errors, the wm invariant checker, event log replay and diff, scratchpad animations | [023-mutants-ipc-layout-rules-wm](plans/changes/023-mutants-ipc-layout-rules-wm.md) | done |
| 024 | Bounded, faster mutation runs: `make mutants` capped at 80% of host memory without swap, parallel workers sized to cores and memory, nextest per-test time limit, measured proptest and opt-level options; `cargo xtask mutants` refuses to run without a limit and reports processes the limit killed | [024-mutants-memory-limit](plans/changes/024-mutants-memory-limit.md) | done |
| 025 | `custom_script` children die with the bar and are killed with their own children (process group); bar session tests wait for the bar, so nextest reports no leak | [025-bar-session-test-leak](plans/changes/025-bar-session-test-leak.md) | done |
| 026 | No D-Bus test or bar exit hangs: find the step behind the rare `locus-bar::dbus` tray test hang, bound every D-Bus test wait, a bounded D-Bus thread stop on bar exit, a method timeout on the bar's bus calls, a run-wide nextest limit; tray items read one task each, registrations read once, the watcher served before it is claimed | [026-dbus-test-hang](plans/changes/026-dbus-test-hang.md) | done |
| 027 | Tests for the missed mutants of the second 2026-10-31 full mutation run: event log diff minimal-edit cases, equivalent `Ascending` and backtrack mutants removed; check run status for 020 and 023 | [027-mutants-rules-wm-diff](plans/changes/027-mutants-rules-wm-diff.md) | done |
| 028 | Icon size per widget state (`icon_size_<state>`) and per layout / keyboard layout icon (`icon_sizes`); template volume icon 16 with muted kept at 18, muted volume and microphone show only the icon | [028-icon-size-per-state](plans/changes/028-icon-size-per-state.md) | done |
| 029 | Workspaces widget: `item_padding`, `underline_width`, per-state text colour, background and bottom line for workspaces (`occupied`, `empty`, `active`, `urgent`) and scratchpads (`closed`, `pending`, `open`, `urgent`), `hover` look for both with bar hover tracking | [029-workspace-item-style](plans/changes/029-workspace-item-style.md) | done |
| 030 | Workspaces widget: the Scroll-layout minimap sits above the active item's bottom line instead of overlapping it; viewport outline on whole pixels | [030-minimap-above-underline](plans/changes/030-minimap-above-underline.md) | done |
| 031 | Bar widgets: `style.padding` per widget instead of the bar's; template workspaces widget at 0 | [031-widget-padding](plans/changes/031-widget-padding.md) | done |
| 032 | Workspaces widget: `minimap_style` with minimap background and column colours, strip size and a gap between the active label and the minimap | [032-minimap-look](plans/changes/032-minimap-look.md) | done |
| 033 | `WorkspaceRef::Last`: switch to the previously active workspace (`SUPER+Tab`); layout cycling moves to `SUPER+e` in the template | [033-workspace-back-and-forth](plans/changes/033-workspace-back-and-forth.md) | done |
| 034 | `make stress` / `cargo xtask stress`: Locus, its bar, wallpaper, flooding clients and `stress-ng` in one CPU- and memory-limited container, headless (unattended report: frame times, IPC round trips, liveness, restarts, OOM kills, throttling) or nested by hand | [034-stress-run](plans/changes/034-stress-run.md) | planned |
| 035 | `input.cursor.hide_after_ms`: the cursor hides after that long without pointer input (pointer focus cleared, as sway's `hide_cursor`) and returns on the next pointer input; off by default | [035-hide-idle-cursor](plans/changes/035-hide-idle-cursor.md) | done |
| 036 | Wheel bindings (`.bind_wheel(SUPER, Wheel::Down, ..)`, one action per detent) and `input.focus_follows_mouse` (sway's `yes`); template binds `SUPER+wheel` to focus next/prev and turns it on | [036-wheel-bindings-focus-follows-mouse](plans/changes/036-wheel-bindings-focus-follows-mouse.md) | done |
| 037 | Input methods behind `input.input_method` (off by default): text-input v3, input-method v2 and virtual keyboard v1; candidate popups kept on the output; no input method or virtual keyboard input while locked | [037-input-method](plans/changes/037-input-method.md) | done |
| 038 | `fifo-v1` and `commit-timing-v1` for Vulkan FIFO presentation: barriers and commit timers released with the frame callbacks, hidden surfaces cleared on their last output's refresh so occluded clients do not stall | [038-fifo-commit-timing](plans/changes/038-fifo-commit-timing.md) | done |
| 039 | Workspaces widget: the active workspace's minimap (Scroll layout) is drawn without its bottom line | [039-minimap-without-underline](plans/changes/039-minimap-without-underline.md) | done |
| 040 | Window popups drawn at the window geometry origin (where they take the pointer) and constrained to the output's usable area, so menus of windows with client-side shadows (Firefox) work and stay out of the bar | [040-window-popup-offset](plans/changes/040-window-popup-offset.md) | done |
| 041 | Windows that ask for fullscreen or maximize before their first commit (Flameshot's capture overlay) are announced and mapped as tiles instead of dropped silently | [041-early-fullscreen-request](plans/changes/041-early-fullscreen-request.md) | done |
| 042 | Client debug tools: `locusctl debug state` lists every toplevel with its map status and pid, ignored window requests log at debug level, `locusctl debug log [FILTER]` changes the log filter at runtime | [042-client-debug-tools](plans/changes/042-client-debug-tools.md) | implemented, real-session measurement pending |
| 043 | Closing a window right after it opened returns the focus to the window it took the focus from, not to its neighbour at the end of the track | [043-return-focus-on-close](plans/changes/043-return-focus-on-close.md) | done |
| 044 | Windows that ask for fullscreen (Flameshot's capture overlay, video players) cover their whole output, above the bar, until they leave it, close or lose focus | [044-client-fullscreen](plans/changes/044-client-fullscreen.md) | done |
| 045 | Rule effect `above_scratchpad`: a matching focused window (Flameshot) is drawn above an open scratchpad and takes the keyboard | [045-above-scratchpad-rule](plans/changes/045-above-scratchpad-rule.md) | done |
| 046 | Scratchpad icon and label: `Scratchpad::icon` / `label` replace the name's first letter in the bar; the scratchpad terminal gets an icon | [046-scratchpad-icon](plans/changes/046-scratchpad-icon.md) | done |
| 047 | Polkit agent: `locus-polkit`, a supervised first-party client with a full-screen no-echo password prompt, replaces `lxqt-policykit-agent` | [047-polkit-agent](plans/changes/047-polkit-agent.md) | done |
| 048 | `async-executor` 1.14.0 was yanked (`cargo deny` fails): move the workspace to 1.14.1 | [048-async-executor-yanked](plans/changes/048-async-executor-yanked.md) | done |
| 049 | Screen sharing through the portal shows black: dmabuf screencopy sends `ready` before the GPU finished the blit; wait on its fence | [049-screencopy-dmabuf-sync](plans/changes/049-screencopy-dmabuf-sync.md) | done; live updates through portal 0.8.4 needed 064 |
| 050 | Dependency refresh: 49 compatible lock updates, `jiff` 1.0, `resvg` 0.50, Rust 1.100, newer dev image tools | [050-dependency-refresh](plans/changes/050-dependency-refresh.md) | done |
| 051 | Rule effect `slot`: windows with a slot keep their order in the track whatever order they open in | [051-rule-slot](plans/changes/051-rule-slot.md) | done |
| 052 | App presets: a named set of apps with workspace and order, opened one at a time at start or with `run-preset`; each claims the first matching window it opens, re-opened only once that window closes | [052-presets](plans/changes/052-presets.md) | implemented, live check pending |
| 053 | Preset apps on hidden workspaces: pending windows are never suspended, a pending window holds a waiting app for at most one more timeout, an app that gave up still claims its window for 60 s | [053-preset-hidden-launch](plans/changes/053-preset-hidden-launch.md) | implemented, live check pending |
| 054 | MIT license only: the workspace, license file and installed license are MIT; earlier versions stay `MIT OR Apache-2.0` | [054-mit-license](plans/changes/054-mit-license.md) | done |
| 055 | Cloud CI on Ubicloud runners; manual mutation and profiling runs on Hetzner servers created per run; mutation run due every 14 days when a pure crate changed | [055-cloud-ci](plans/changes/055-cloud-ci.md) | implemented, cloud checks pending |
| 056 | Mutation runs go on until done, capped by cost per run (`max-cost`, EUR net) instead of one hour; the job summary shows the run's cost | [056-mutants-budget](plans/changes/056-mutants-budget.md) | implemented |
| 057 | Tests for the 12 mutants the 2026-11-30 run missed in `locus-config`, `locus-core` and `locus-wm` | [057-missed-mutants](plans/changes/057-missed-mutants.md) | implemented |
| 058 | Arrange each workspace once per wm event, no per-event title clones, linear compositor leave pass; from the 2026-11-30 profile run | [058-settle-once](plans/changes/058-settle-once.md) | implemented, profile run pending |
| 059 | Profiling run's default `max-price` rises from 0.10 to 0.15 EUR/h net, above the cheapest 4-dedicated-vCPU type | [059-profile-price-cap](plans/changes/059-profile-price-cap.md) | implemented, cloud check pending |
| 060 | Mutation runs start a Hetzner server only for a commit whose `CI` succeeded (waiting for a running one); `CI` fails when a pure-crate test takes over half its mutants time limit | [060-mutants-baseline-gate](plans/changes/060-mutants-baseline-gate.md) | implemented, waiting and refusing not seen in the cloud yet |
| 061 | Locus's own Secret Service, `locus-secrets`: encrypted keyrings for libsecret apps, unlock prompt on the polkit card (UI moved to a shared `locus-prompt` crate), on by default unless another keyring is running or activatable | [061-secret-service](plans/changes/061-secret-service.md) | implemented, hand check pending |
| 062 | `serde_json` 1.0.154 is vulnerable (RUSTSEC-2026-0649, -0650) and `pin-project-lite` 0.2.18 yanked (`cargo deny` fails): move both to fixed releases | [062-serde-json-advisories](plans/changes/062-serde-json-advisories.md) | done |
| 063 | GTK3 apps (Gramdy, Tauri) blink and both sides spin: Locus answers every KDE decoration `request_mode(Client)` with `Server` and GTK3 asks again forever; answer with the mode asked | [063-kde-decoration-echo](plans/changes/063-kde-decoration-echo.md) | implemented, hand check pending |
| 064 | Screen sharing through the portal stops after one frame (`xdg-desktop-portal-wlr` 0.8.4 stalls on `wlr-screencopy`) and cannot share single windows: add `ext-image-copy-capture-v1` with output and window sources | [064-image-copy-capture](plans/changes/064-image-copy-capture.md) | implemented, hand check pending |
| 065 | Apps cannot read stored secrets from `locus-secrets` (Gramdy: "expected Struct, found Path"): `Item.GetSecret` replies with four arguments instead of one `(oayays)` struct | [065-getsecret-reply-signature](plans/changes/065-getsecret-reply-signature.md) | implemented, hand check pending |
| 066 | Frame statistics split into build, render and real CPU time (a live session misses the 1 ms budget and the cause is not visible); profile runs compare with the last profiled commit; from the 2026-12-11 profile run | [066-frame-time-split](plans/changes/066-frame-time-split.md) | phases A and B implemented, measurements pending |
| 067 | The 2 mutants the full run of 2026-12-11 missed, both equivalent: exclude a capacity hint, drop a range check that never fails and assert it in the debug invariants | [067-mutants-2026-12-11](plans/changes/067-mutants-2026-12-11.md) | implemented, mutants diff run pending |
| 068 | Locus does not start on Arch after `libdisplay-info` 0.4.0 (soname 4): the dev container builds 0.4.0; a CI check keeps the compositor to the `di_info_*` functions the 0.3 bindings still match | [068-libdisplay-info-0-4](plans/changes/068-libdisplay-info-0-4.md) | done (0.7.6, tag due) |
| 069 | Login screen at boot: `locus-greeter`, a greetd client on the polkit password card, run by the installed `locus` in a restricted greeter mode; falls back to greetd's text login when it fails | [069-greeter](plans/changes/069-greeter.md) | implemented (0.7.9), hand check pending |
| 070 | `serde` 1.0.229 was yanked (`cargo deny` fails): move `serde`, `serde_core` and `serde_derive` to 1.0.230 | [070-serde-yanked](plans/changes/070-serde-yanked.md) | done (0.7.7) |
| 071 | Dependency refresh: 77 compatible lock updates (`zbus` 6.8), `smithay` 0.7.1, `resvg` 0.51, `libdisplay-info` 0.4 bindings (its CI symbol check goes away), Rust 1.101, newer tools | [071-dependency-refresh](plans/changes/071-dependency-refresh.md) | phases A to D done (0.7.8, tag due); E waits for the Rust 1.101 image |
| 072 | Lock screen: `locus-lock`, clock, password field and a small logo as `gtklock` shows them, started by `Action::Lock` and `locusctl lock`, password checked by PAM; locking completes with displays off | [072-lock-screen](plans/changes/072-lock-screen.md) | implemented (0.8.0, tag due), hand check pending |
| 073 | `make arch-package`: an Arch Linux package of the release build, installed and removed by pacman, with versioned library dependencies | [073-arch-package](plans/changes/073-arch-package.md) | implemented (0.8.1), hand check pending |
| 074 | Live display scale: `Action::ScaleOutput` and `locusctl action scale-output` set, step or reset the scale of a display in the running session | [074-live-display-scale](plans/changes/074-live-display-scale.md) | implemented (0.9.0, tag due), hand check pending |
| 075 | Login screen on by default: the Arch package depends on greetd and enables `locus-greeter.service` on the first install, unless another display manager is enabled | [075-login-screen-by-default](plans/changes/075-login-screen-by-default.md) | implemented (0.9.1), hand check pending |
| 076 | Fix the crash of the login screen, lock screen, prompts and wallpaper at display sizes whose image is not a multiple of 64 bytes, such as 1920x1080 at scale 1.4 | [076-odd-buffer-sizes](plans/changes/076-odd-buffer-sizes.md) | implemented (0.9.2, tag due), hand check pending |
| 077 | Cursor at scale 1: `XCURSOR_SIZE` physical pixels on every display, whatever its scale, for theme cursors and cursors drawn by apps | [077-cursor-scale-one](plans/changes/077-cursor-scale-one.md) | implemented (0.10.0, tag due), hand check pending |
| 078 | Animated backdrop on the login and lock screens: a maze that grows and is solved around the card and the clock; `F2` hides it, the config sets each screen's starting mode | [078-animated-backdrop](plans/changes/078-animated-backdrop.md) | implemented (0.11.0, tag due), hand check pending |
| 079 | Touchpad scrolling works only some of the time: Locus drops the event that ends a touchpad scroll; send `wl_pointer.axis_stop` | [079-touchpad-scroll-stop](plans/changes/079-touchpad-scroll-stop.md) | implemented (0.11.1), tests and hand check pending |

## Dependency notes
Steps 1-7 are pure crates: build and test without GPU, seat or Wayland
session, each standing alone before the next per the DAG. Steps 2, 3 and 4
only need step 1 and can run in parallel; step 5 needs all three. Step 10's
`locus-ipc` schema crate only depends on `locus-core`, so it can start after
step 1; its server half needs step 8. Step 11's engine and widget painting
can be built against fake provider data once step 7 fixes the bar config
schema; the live transport needs steps 8 and 10. Steps 13-15 need step 9's
render path. Deferred items (runtime config reload, `wgpu`, sticky windows,
overview, drag-and-drop) stay in
[architecture/deferred.md](architecture/deferred.md), not here.
