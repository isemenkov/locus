# Changelog

All notable changes to Locus are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). A config crate
pins one release through its `tag`; the client programs (`locus-bar`,
`locus-wallpaper`, `locus-polkit`, `locus-secrets`, `locus-greeter` and
`locus-lock`) must come from the same one. Every change has its own version; versions marked
`(untagged)` have no tag and are reached only through a branch or commit.

## [0.11.1] - 2026-12-25 (untagged)

### Fixed

- Touchpad scrolling worked only some of the time in Firefox: apps were
  never told that the fingers had lifted. They now are, so apps with
  momentum scrolling also keep rolling after a flick.

## [0.11.0] - 2026-12-25

IPC protocol version 1; event log format version 1.

### Added

- A moving background on the login screen and the lock screen: a maze
  that grows, is solved and starts again around the text. `F2` hides it
  and shows it again.
- `.backdrop(Backdrop::new().login(..).lock(..).toggle(..))` sets the mode
  each screen starts in, `BackdropMode::Animated` or
  `BackdropMode::Hidden`, and the key.

### Changed

- **Breaking:** `Config` has a new public field, `backdrop`, and both
  screens are animated by default. `BackdropMode::Hidden` brings the
  plain background back.
- The password screens redraw only what changed instead of the whole
  display.

### Fixed

- The padlock could stay slightly enlarged after the last key press.

## [0.10.0] - 2026-12-25 (untagged)

### Changed

- **Breaking:** the cursor no longer grows with the scale of a display.
  `XCURSOR_SIZE` (default 24) is its size in physical pixels everywhere;
  set a bigger one for a bigger cursor. Cursors drawn by apps follow.

## [0.9.2] - 2026-12-25 (untagged)

### Fixed

- The login screen, the lock screen, the password prompts and the
  wallpaper crashed on displays of some sizes, such as 1920x1080 at scale
  1.4. The lock screen then left the session locked with no password
  field.

## [0.9.1] - 2026-12-25 (untagged)

### Changed

- The Arch package depends on greetd and turns the Locus login screen on
  for the next boot when it is first installed, unless another display
  manager is enabled. Upgrades leave it as it is, removing the package
  turns it off. `systemctl disable locus-greeter` goes back to the console
  login.

## [0.9.0] - 2026-12-25 (untagged)

### Added

- `Action::ScaleOutput` and `locusctl action scale-output` set, step or
  reset the scale of a display in the running session, without a rebuild
  or a new login. The scale lasts until the session ends, also when the
  display is unplugged and plugged in again.

### Changed

- **Breaking:** the new `Action` variant breaks an exhaustive `match` on
  `Action`.

### Fixed

- A display that is switched off is no longer redrawn when its place or
  size changes.

## [0.8.1] - 2026-12-25 (untagged)

### Added

- `make arch-package` builds an Arch Linux package of Locus, so pacman
  installs, upgrades and removes it. pacman refuses a library upgrade the
  package was not built for, instead of leaving a Locus that does not
  start.

## [0.8.0] - 2026-12-25 (untagged)

### Added

- A lock screen, `locus-lock`: the clock on every display, a password
  field on the focused one and a small logo, in the colours of the polkit
  prompt. PAM checks the password with the rules of `login`, or of
  `/etc/pam.d/locus-lock` if you write one. If it crashes, the session
  stays locked and it is started again.
- `Action::Lock` and `locusctl action lock` start it. `locusctl lock`
  also waits until every display shows it, for `swayidle`'s
  `before-sleep`. `LOCUS_LOCK` names another binary.
- `locus_ipc::Client::event_within` waits for an event with a time limit.

### Changed

- **Breaking:** `Action` has a new variant, `Lock`; an exhaustive `match`
  on it needs an arm.
- **Breaking:** the `lock_changed` event with `locked: true` is sent once
  every display shows the lock, no longer when a locker asks for it.
  `locked` in the `state` reply still turns true at once.
- The `next_keyboard_layout` and `prev_keyboard_layout` bindings work
  while the session is locked, so a password can be typed in the other
  layout.
- `locus-lock` needs libpam to build and run.

### Fixed

- Locking with a display turned off, or with one turned off or unplugged
  in the middle of it, never completed: the locker was not told that the
  session is locked.

## [0.7.9] - 2026-12-25 (untagged)

### Added

- A login screen for [greetd](https://git.sr.ht/~kennylevinsen/greetd):
  `locus-greeter` asks for the password on the card of the polkit agent,
  under the Locus logo, and starts `locus-session` once greetd accepts
  it. `locus-greeter-session` is the command for greetd's config; it falls
  back to greetd's text login when the login screen cannot run. A sample
  config is installed as `share/locus/greetd.toml`; nothing changes until
  you set greetd up.
- `LOCUS_GREETER=1` runs a config as the login screen: only its look,
  keyboard, input and outputs, and no key that starts a program.

## [0.7.8] - 2026-12-25 (untagged)

### Changed

- Dependencies refreshed: `smithay` 0.7.1, `zbus` 6.8, `jiff` 1.1,
  `resvg` 0.51, `libdisplay-info` 0.4 and the compatible updates of
  every other crate. `resvg` draws SVG filters with a new renderer, so
  tray icons with shadows may look slightly different.

### Removed

- The `cargo xtask ci` check of the libdisplay-info functions `locus`
  imports: the `libdisplay-info` crate now has bindings for the 0.4
  library.

### Fixed

- A client whose cursor buffer does not fit the hardware cursor plane no
  longer crashes the compositor (`smithay` 0.7.1).
- Locus builds from a clean target dir against libdisplay-info 0.4: the
  crate's 0.3 bindings refused that library version.

### Security

- A D-Bus peer can no longer overflow the stack with a string it sends,
  or cause a panic with a malformed handshake (`zbus` 6.6 and 6.7).

## [0.7.7] - 2026-12-25 (untagged)

### Changed

- `serde`, `serde_core` and `serde_derive` move from 1.0.229, which was
  yanked from crates.io, to 1.0.230. No behaviour changes.

## [0.7.6] - 2026-12-21 (untagged)

### Added

- `cargo xtask ci` fails when the `locus` binary imports a
  libdisplay-info function outside `di_info_*`: the `libdisplay-info`
  crate only has bindings for the 0.3 headers, and only those functions
  kept their ABI in 0.4.

### Fixed

- Locus starts again on hosts with libdisplay-info 0.4 (soname 4), such
  as Arch since 2026-12-21: the dev image builds libdisplay-info 0.4.0,
  so built binaries link `libdisplay-info.so.4` instead of the
  `libdisplay-info.so.3` those hosts no longer have. Binaries built
  before this version need soname 3.

## [0.7.5] - 2026-12-11 (untagged)

### Changed

- The window manager's debug invariants reject a previous workspace out
  of the pool's range; the range check in the `Last` workspace target,
  which never failed, is gone. One equivalent mutant is excluded with
  its reason. Both come from the 2026-12-11 mutation run. No behaviour
  changes.

## [0.7.4] - 2026-12-11 (untagged)

### Added

- `locusctl debug frames` (IPC `frame_stats`) splits the frame time:
  `build_us` (planning and element building), `render_us` (GL calls and
  submission) and `busy_us` (CPU time really used). `cpu_us` keeps its
  value, the wall time of the whole frame; far over `busy_us` it means
  the frame waited for a CPU, the driver or the kernel.

### Changed

- The `Profile` workflow compares with the last profiled commit by
  default, not with `master`, and refuses to compare that commit with
  itself unless it is named as the base.

## [0.7.3] - 2026-12-11 (untagged)

### Fixed

- Apps can read the secrets they stored in `locus-secrets`: the reply to
  `GetSecret` held four separate values instead of one struct, and
  clients that check it (Gramdy) refused it with "expected Struct, found
  Path". Stored secrets are intact.

## [0.7.2] - 2026-12-10 (untagged)

### Added

- Single windows can be shared through `xdg-desktop-portal-wlr`, next to
  monitors. A shared window is shown alone, whatever covers it, and keeps
  updating on a hidden workspace, scrolled away or in a closed
  scratchpad. The portal needs a menu program for the choice (`wmenu`,
  `wofi`, `rofi`, `bemenu`, `mew` or `fuzzel`).
- Wayland protocols `ext-image-copy-capture-v1`,
  `ext-image-capture-source-v1` (outputs and windows) and
  `ext-foreign-toplevel-list-v1`, for every client.

### Fixed

- Screen shares through `xdg-desktop-portal-wlr` 0.8.4 no longer stop
  after the first frame: the portal stalls on `wlr-screencopy` and now
  uses `ext-image-copy-capture-v1`.

## [0.7.1] - 2026-12-09 (untagged)

### Fixed

- GTK3 apps that ask for client-side decorations through the KDE
  decoration protocol (Tauri apps such as Gramdy) no longer blink or
  keep the CPU busy: Locus answered every such request with server-side
  decorations, and GTK3 asked again forever. Locus now answers with the
  mode the app asks for; the default stays server side.

## [0.7.0] - 2026-12-07 (untagged)

### Added

- `locus-secrets`, Locus's own Secret Service: apps that keep a login
  or token through libsecret (Chromium and Electron apps, `secret-tool`,
  Python `secretstorage`) work without a keyring daemon. Secrets live in
  encrypted keyrings under `~/.local/share/locus/keyrings/`; a locked
  keyring asks for its password on the polkit agent's card, naming the
  program that asks, and locking the screen locks the keyrings.
- `ConfigBuilder::secrets` with `Secrets`, `SecretsMode` (`Auto`,
  `Always`, `Off`) and `lock_on_session_lock`.
- IPC: the `lock` topic with the `lock_changed` event, and `locked` in
  `state`. Additive; IPC protocol version stays 1.
- `cargo xtask install` and `make stage` include `locus-secrets`.

### Changed

- **Breaking:** Locus serves `org.freedesktop.secrets` by default,
  unless another keyring is already running or D-Bus can start one
  (gnome-keyring, KWallet, oo7-daemon). KeePassXC users with its Secret
  Service integration set `SecretsMode::Off`. At session start,
  autostart waits up to 1 s for it.
- The polkit agent's prompt moves into a shared crate, `locus-prompt`,
  used by both cards; the polkit card looks and behaves the same.

## [0.6.14] - 2026-12-07 (untagged)

### Security

- `serde_json` moves from 1.0.154 to 1.0.157, which fixes
  RUSTSEC-2026-0650 (input nesting through `RawValue` could bypass the
  depth limit and overflow the stack, reachable from IPC client lines)
  and RUSTSEC-2026-0649 (`RawValue` deserialized from a `Map` skipped
  JSON validation).
- The yanked `pin-project-lite` 0.2.18 is replaced by 0.2.19.

## [0.6.13] - 2026-11-30 (untagged)

### Fixed

- A Hetzner mutation run creates its server only for a commit whose `CI`
  run succeeded, waiting up to 45 minutes for one still running; before,
  a commit whose tests fail or are too slow rented a server that stopped
  in cargo-mutants' baseline.
- `CI` fails when a test of a pure crate takes over half its time limit
  in the nextest `mutants` profile (`cargo xtask slow-tests`), so a
  slow test is caught before a mutation run's baseline trips on it.

## [0.6.12] - 2026-11-30 (untagged)

### Changed

- The window manager arranges each workspace and builds the drawn frame
  once per event instead of up to four times, and no longer copies every
  window title on each event; effects are unchanged.
- The compositor checks which windows left an output with a set lookup
  instead of a scan per window.

## [0.6.11] - 2026-11-30 (untagged)

### Fixed

- A Hetzner profiling run with default inputs starts again: its
  `max-price` default rises from 0.10 to 0.15 EUR per hour net, above
  the cheapest type with 4 dedicated vCPUs.

## [0.6.10] - 2026-11-30 (untagged)

### Changed

- Tests now cover the 12 mutants the 2026-11-30 mutation run missed in
  `locus-config`, `locus-core` and `locus-wm`; one equivalent mutant is
  excluded with its reason. No behaviour changes.

## [0.6.9] - 2026-11-30 (untagged)

### Changed

- A Hetzner mutation run goes on until it is done instead of stopping
  after one hour; the new `max-cost` input (default 0.80 EUR net) caps
  what one run may cost, and the job summary shows the run's cost.

## [0.6.8] - 2026-11-29 (untagged)

### Added

- Cloud CI: every push to `master` and every pull request runs
  `cargo xtask ci` in the dev image on an Ubicloud runner.
- Manual mutation runs (`changed`, `full` or `diff` scope) and
  profiling runs (base against head) on Hetzner Cloud servers created
  for the run and deleted after it, a weekly check that opens an issue
  when a mutation run is due, and a reaper for stray servers.
- `cargo xtask mutants --changed-since <rev|last>`, `mutants-due` and
  `mutants-summary`; `cargo xtask profile --all`, `--hot`, `--timings`
  and `profile compare` (differential flamegraphs, divan medians base
  against head, hot functions).

### Changed

- The `CI` workflow is the full check; `make ci` is optional locally.
- A mutation run is due every 14 days when a pure crate changed since
  the last run's commit, instead of weekly; `Last run:` records the
  commit beside the date.
- `cargo xtask deps-check` reports the pinned GitHub Actions again,
  and the `hcloud` CLI and Actions runner versions of the Hetzner
  launcher.
- `cargo xtask profile` keeps the collapsed stacks (`.folded`) beside
  each flamegraph.

## [0.6.7] - 2026-11-28 (untagged)

### Changed

- Locus is MIT-licensed from this version; the license file is
  `LICENSE`, installed as `share/licenses/locus/LICENSE`. Earlier
  versions stay `MIT OR Apache-2.0`.

## [0.6.6] - 2026-11-28 (untagged)

### Fixed

- A window opening on a hidden workspace is no longer told it is hidden
  before it first draws. Qt and Chromium apps (KeePassXC, Spotify)
  showed no window there until their workspace was opened.
- A preset app whose window has not drawn yet no longer holds back the
  apps after it forever: the next one opens after twice
  `preset_timeout` at most.
- A preset app slower than `preset_timeout` still lands where the preset
  says: its window is its own for a minute after the next app opened.

## [0.6.5] - 2026-11-27 (untagged)

### Added

- App presets: a named set of apps with workspace and order, opened one
  at a time at start or with `run-preset`; each takes the first matching
  window it opens and is opened again only once that window is closed.
  An app that shows no window within `preset_timeout` (10 s by default)
  is skipped with a warning and the next one opens.

## [0.6.4] - 2026-11-27 (untagged)

### Added

- Rule effect `slot`: windows with a slot keep their order in the track
  whatever order they open in. A window is placed before every window
  with a higher slot; windows without one still open at the end.

## [0.6.3] - 2026-11-24

IPC protocol version 1; event log format version 1.

### Changed

- Dependencies refreshed: `zbus` 6.5, `jiff` 1.0, `resvg` 0.50 and the
  compatible updates of every other crate. Building Locus now needs
  Rust 1.100 or newer.
- Tray icons drawn from SVG with `currentColor` take the icon's own
  colour instead of black.

## [0.6.2] - 2026-11-24 (untagged)

### Fixed

- Screen sharing through the portal (GPU buffers, e.g. Firefox and
  Google Meet) no longer shows a black picture: a capture into a dmabuf
  is reported ready only once the GPU has finished writing it.

## [0.6.1] - 2026-11-13

IPC protocol version 1; event log format version 1.

### Security

- `async-executor` 1.14.1 replaces the yanked 1.14.0, which could use
  freed memory when a waker fired while an executor was being dropped.

## [0.6.0] - 2026-11-13

IPC protocol version 1; event log format version 1.

### Added

- `locus-polkit`, Locus's own polkit authentication agent: when something
  asks for an administrator's password, every output dims and the
  focused one shows what asks and a password field that never shows the
  typed characters, only a padlock that pulses on each key. Wrong
  passwords shake the field and ask again; Esc cancels; Tab picks
  another user; the keyboard layout and Caps Lock show under the field.
  The compositor starts and restarts it like the bar.
- `ConfigBuilder::polkit(Polkit)` with `enabled`, `font`, `dim` and the
  card's colours.

### Changed

- **Breaking:** Locus registers its own polkit agent by default, and the
  config template no longer starts `lxqt-policykit-agent`. Turn it off
  with `.polkit(Polkit::new().enabled(false))` to keep another agent.
- While the polkit prompt holds the keyboard, key bindings other than
  the keyboard layout switches reach the prompt instead of running.

## [0.5.32] - 2026-11-03 (untagged)

### Added

- `Scratchpad::icon` and `Scratchpad::label`: the bar shows them instead
  of the scratchpad name's first letter, the icon in the icon font. The
  config template's scratchpad terminal has an icon.

## [0.5.31] - 2026-11-03 (untagged)

### Added

- Rule effect `above_scratchpad`: a matching window that has the focus is
  drawn above an open scratchpad and takes the keyboard from it (for
  Flameshot's capture overlay). Other windows, fullscreen ones included,
  stay under the scratchpad. The config template has a Flameshot rule
  using it.

## [0.5.30] - 2026-11-03 (untagged)

### Added

- Windows that ask for fullscreen (Flameshot's capture overlay, video
  players) cover their whole output, above the bar, until they leave
  fullscreen, close or lose focus. A window that asks before it first
  draws opens straight into fullscreen. `locusctl debug state` shows the
  fullscreen window of each workspace.

## [0.5.29] - 2026-11-03 (untagged)

### Fixed

- Closing a window right after it opened returns the focus to the window
  that was focused before it, not to its neighbour at the end of the
  track (an image viewer opened from a chat app returns to the chat).
  Sending it to another workspace does the same.

## [0.5.28] - 2026-11-02

IPC protocol version 1; event log format version 1.

### Added

- `wp_fifo_v1` and `wp_commit_timing_v1`, so Vulkan clients on Mesa
  (games, `wgpu` apps, `vkcube`) present in FIFO mode through the
  protocols instead of waiting on frame callbacks. A window on a hidden
  workspace, in a closed scratchpad or on an output that is off keeps
  presenting at its last output's refresh (once a second if it was never
  shown) instead of stalling until it is shown again. A commit with a
  target time applies no earlier than that time.

## [0.5.27] - 2026-11-02 (untagged)

### Added

- Input methods such as fcitx5, behind `input.input_method` (off by
  default): `zwp_text_input_v3`, `zwp_input_method_v2` and
  `zwp_virtual_keyboard_v1`, so GTK, Qt and `winit` apps get compose and
  CJK input. Candidate popups sit under the text cursor and stay on the
  output (moved left at the right edge, flipped above it at the bottom).
  Bindings still fire while the input method holds the keyboard. While
  the session is locked no input method hears keys and no virtual
  keyboard types. A second input method on the seat is told it is
  unavailable and the first keeps working.

## [0.5.26] - 2026-11-01 (untagged)

### Added

- `locusctl debug state` lists every toplevel with its map status
  (`unannounced`, `pending`, `mapped`), client pid, whether its initial
  configure was sent and whether it has a buffer.
- `locusctl debug log [FILTER]` prints the log filter and replaces it at
  runtime (same syntax as `RUST_LOG`), until Locus exits.
- Window requests Locus does not act on (fullscreen, maximize, minimize,
  window menu) log at debug level, and a toplevel that draws without
  being announced logs a warning once.

## [0.5.25] - 2026-11-01 (untagged)

### Fixed

- Windows that ask for fullscreen or maximize before they first draw
  (Flameshot's capture overlay) open as tiles instead of never showing.

## [0.5.24] - 2026-11-01 (untagged)

### Fixed

- Menus of windows with client-side shadows (Firefox, GTK) are drawn
  where they take the pointer, so hovering and clicking reach the item
  under the cursor; they flip and slide against the output's real edges.
- Window menus stay out of the bar's exclusive zone: they are kept in
  the output minus exclusive zones instead of sliding under the bar.
  Menus of layer surfaces may still use the whole output.

## [0.5.23] - 2026-11-01 (untagged)

### Fixed

- The bar's workspaces widget draws the active workspace's minimap
  (Scroll layout) without the bottom line under it; its `active` and
  `hover` `underline` no longer show there, the strip sits `bottom`
  above the bar's edge. Other items keep their line.

## [0.5.22] - 2026-11-01 (untagged)

### Added

- Wheel bindings: `.bind_wheel(SUPER, Wheel::Down, action)` runs the
  action once per mouse wheel step while the modifiers are held, and
  those steps do not reach the window; high-resolution wheels fire once
  per detent, touchpad scrolling never does. The built-in defaults and
  the template bind `SUPER+wheel` up and down to focus the previous and
  next window.
- `input.focus_follows_mouse`: moving the pointer onto another window
  focuses it, as sway's `focus_follows_mouse yes`; a window that comes
  under a still cursor is not focused. Off by default; the template
  turns it on.

## [0.5.21] - 2026-11-01 (untagged)

### Added

- `input.cursor.hide_after_ms`: the cursor hides after that long
  without pointer input, and the window under it gets a pointer leave,
  as sway's `hide_cursor`; the next pointer input shows it again. `0`,
  the default, never hides it. The template hides it after 5 s.

## [0.5.20] - 2026-11-01 (untagged)

### Added

- `WorkspaceRef::Last` (`locusctl action focus-workspace last`): the
  workspace that was active on the focused output before the current
  one, so one key switches back and forth; `SendToWorkspace` takes it
  too. The built-in defaults bind it to `SUPER+Tab`; the template moves
  layout cycling from `SUPER+Tab` to `SUPER+e`.

## [0.5.19] - 2026-11-01 (untagged)

### Added

- Workspaces widget `minimap_style`: the minimap's background, column,
  focused column and viewport outline colours, its thickness and
  distance from the bottom line, and `label_gap`, which lifts the
  active workspace's text clear of the minimap. Unset, the minimap
  looks as before.

## [0.5.18] - 2026-11-01 (untagged)

### Added

- Bar widgets `style.padding`: space left and right inside one widget,
  instead of the bar's `padding`. A workspaces widget without
  `item_padding` pads its items with it too, and the tray's default icon
  size follows the tray's own padding. The template's workspaces widget
  sets it to 0.

## [0.5.17] - 2026-11-01 (untagged)

### Fixed

- Workspaces widget: with the minimap on and a bottom line on the
  active workspace, the minimap sits above the line instead of running
  into it. The minimap's viewport outline is drawn on whole pixels, so
  it no longer blurs over two rows.

## [0.5.16] - 2026-11-01 (untagged)

### Added

- Workspaces widget `item_padding`: space left and right inside each
  workspace and scratchpad item. Unset, the bar's `padding` applies as
  before.
- Workspaces widget per-state looks: `workspace.occupied`, `.empty`,
  `.active`, `.urgent` and `scratchpad.closed`, `.pending`, `.open`,
  `.urgent` each take a text colour, a background and a bottom line
  (`underline_width`, default 2 px). Workspace states layer field by
  field (`active` over `occupied` or `empty`, `urgent` over both);
  unset, colours are as before.
- Hover look for workspace and scratchpad items (`workspace.hover`,
  `scratchpad.hover`): the bar now tracks the pointer and repaints when
  the item under it changes.

### Changed

- Template: workspace and scratchpad items have 12 px padding; the
  active workspace and an open scratchpad draw their text in the
  foreground colour on a gray background with a light bottom line.

## [0.5.15] - 2026-11-01 (untagged)

### Added

- Icon sizes per widget state: `icon_size_<state>` beside each
  `format_<state>` sizes the icons of that state's line (`volume` and
  `microphone` `icon_size_muted`, `battery` `icon_size_charging` and
  `icon_size_full`, `network` `icon_size_wifi`, `icon_size_ethernet`,
  `icon_size_other` and `icon_size_disconnected`, `bluetooth`
  `icon_size_none` and `icon_size_off`). Unset, the widget's
  `style.icon_size` applies as before.
- Icon sizes per layout (`layout` `icon_sizes.scroll`, `.stack`,
  `.grid`) and per keyboard layout (`keyboard_layout` `icon_sizes` by
  short name).

### Changed

- Template: the volume and microphone icons are 17 px, their muted
  icons stay 18 px, and muted volume and microphone show only their
  icon.

## [0.5.14] - 2026-10-31 (untagged)

### Changed

- Tests for the event log diff's minimal-edit cases that mutation
  testing found untested.

## [0.5.13] - 2026-10-31

IPC protocol version 1; event log format version 1.

### Fixed

- The bar's exit no longer waits forever for its D-Bus services; it
  waits at most 2 s.
- A tray item or player that never answers no longer stalls its widget:
  every D-Bus call the bar makes gives up after 25 s, and each tray item
  is read on its own, so a silent item holds up only itself.
- A tray item that registered just as the bar started serving the
  watcher could be lost.
- Every tray item registered with the bar's own watcher was read twice.
- The config template pinned `v0.5.1`, a tag that was never created, so
  a fresh config did not build. Versions 0.1.4 to 0.5.1 were never
  tagged and are now marked (untagged); the template pins `v0.5.13`.

### Changed

- `make test` ends a test that runs past 300 s instead of waiting for
  it; the D-Bus tests fail with the step that took over 10 s.

## [0.5.12] - 2026-10-31 (untagged)

### Fixed

- `custom_script` processes kept running after the bar exited; they are
  now killed when it does.
- Killing a `custom_script` run left the processes it had started
  running; each run now has its own process group and is killed with
  it.

## [0.5.11] - 2026-10-31 (untagged)

### Added

- `cargo xtask profile` and `make profile`: a perf flamegraph of any
  bench, recorded in the container or, when perf events are blocked
  there, on the host.
- `make stage PROFILING=1` keeps line tables and symbols in the staged
  binaries for recording a real session with `perf`.
- Frame bench: the headless compositor with 5, 20 and 50 clients
  committing every frame.

### Changed

- Release builds use thin LTO with one codegen unit: window manager
  event handling is 12 to 24% faster and binaries 20 to 30% smaller.
  Config crates made from the template build with the same profile.
- Window management handles events 25 to 49% faster: each event
  observes the model once instead of twice, and maps keyed by window
  ids or config strings use a fast deterministic hasher instead of
  SipHash.
- Frame planning no longer compares every window of the last frame
  with every window of the scene: twice as fast at 100 windows.
- Window rules resolve without allocating and with the faster hasher.

## [0.5.10] - 2026-10-31 (untagged)

### Changed

- Tests for the gaps mutation testing found in `locus-ipc`,
  `locus-layout`, `locus-rules` and `locus-wm`: error replies for
  another request, grid spacing at the 1 px limit, rule error lists,
  the wm invariant checker, event log replay and diff, scratchpad
  animations across outputs and dialog sizes on another output.

## [0.5.9] - 2026-10-31 (untagged)

### Changed

- Tests pin the Bézier solver's Newton and bisection halves separately,
  plus the gaps mutation testing found in `locus-anim`, `locus-config`
  and `locus-core`.

## [0.5.8] - 2026-10-31 (untagged)

### Changed

- Mutation runs go through `make mutants`, limited to 80% of the host's
  memory (`MUTANTS_MEM_PERCENT`) without swap. `cargo xtask mutants`
  refuses to run without a memory limit unless `--no-memory-limit` is
  given, and reports processes the limit killed. It sizes `--jobs` to
  the host's cores, memory and free disk, refuses to start when the
  workers' copies do not fit on disk with 2 GiB to spare, and stops a
  run when less than 1 GiB is left. Tests of a mutant run with a
  per-test time limit, so a hung test fails in seconds.

### Fixed

- `locus-ipc` tests no longer grow without bound or hang under a
  mutated `LineBuffer` or `Client`: the split-read test stops at more
  lines than were written, and the client tests' server gives up after
  3 s without a request.

## [0.5.7] - 2026-10-30 (untagged)

### Changed

- Versions are tagged on request. `make ci` no longer fails on an
  untagged version with new features or breaking changes; it prints
  `tag due: …` and passes when an untagged version since the last tag
  has a breaking change or a security fix, or the IPC protocol or event
  log format differs from the last tag's.

## [0.5.6] - 2026-10-30 (untagged)

### Added

- Mutation testing: `cargo xtask mutants` runs `cargo-mutants` (now in
  the dev image) over `locus-core`, `locus-layout`, `locus-rules`,
  `locus-anim`, `locus-wm`, `locus-ipc` and `locus-config`, locally over
  a diff (`--in-diff`) or in full, split with `--shard k/n`. Not part of
  `make ci`.

## [0.5.5] - 2026-10-30 (untagged)

### Changed

- `make release` releases a tagged version locally: it checks that
  `HEAD` is the pushed `master`, runs the new `cargo xtask dist`
  (release check, `make ci`'s checks, install tree, tarball, checksum
  and notes in `dist-bin/`), then creates and pushes the tag and drafts
  the GitHub release with `gh`.
- `cargo xtask deps-check` reads no GitHub workflows; it reports the
  toolchain, Dockerfile and crate pins.

### Removed

- The GitHub CI and release workflows: `make ci` in the dev container
  is the only check.
- `cargo xtask release-tag`.

## [0.5.4] - 2026-10-30 (untagged)

### Changed

- Dev builds: dependencies build without debug info and workspace
  crates with line tables only, set in `.cargo/config.toml`.
- `cargo xtask template` builds into the shared target dir instead of
  `target/template`, so it reuses the workspace's dependency artifacts.
- `cargo xtask lint`, `test` and `ci` empty the target dir when it
  holds artifacts of another Rust release.
- `make clean-target` empties the build output and keeps downloaded
  crates.

## [0.5.3] - 2026-10-30 (untagged)

### Changed

- `zbus` 6.2: the bar's D-Bus thread runs zbus's own runtime (zruntime)
  under `zbus::block_on` instead of `async-io` with hand-ticked
  connection executors; its timers use zruntime too, and `async-io` is
  no longer a dependency. The thread still starts no thread of its own.
- `resvg` 0.49 for tray SVG icons, and every compatible crate update.
- Rust 1.99.1, `cargo-nextest` 0.9.150, `cargo-binstall` v1.26.1,
  `actions/checkout` v7.

### Security

- The unmaintained `zvariant`, `zvariant_derive` and `zbus_names`
  (merged into `zbus` 6) are gone, so `cargo deny check` passes again.

## [0.5.2] - 2026-10-30 (untagged)

### Changed

- `make deps-check` (`cargo xtask deps-check`) reports newer versions
  of locked crates, `[workspace.dependencies]` entries, the Rust
  toolchain, dev image tools and GitHub Actions, and advisories from a
  fresh database. It changes nothing.
- The dev image pins `cargo-binstall` to v1.25.3 instead of the latest
  release.

## [0.5.1] - 2026-10-16 (untagged)

IPC protocol version 1; event log format version 1.

### Added

- `volume` and `microphone` `icons_muted`: `{icon}` values while muted,
  picked by level like `icons`; empty (the default) keeps `icons`.

### Changed

- Template: Material Design icons on the bar. Wifi, volume,
  temperature and battery pick their icon by level; battery charging,
  bluetooth connected, VPN, disconnected network and net speed get
  their own. `volume` drops its own `icon_size` of 24 and `microphone`
  its 16 for the bar's 18, so both widgets draw their on and off icons
  at one size; muted `volume` and `microphone` show
  `{icon} {percent}%` with off icons from `icons_muted`, laid out like
  the unmuted ones; `cpu` sets `icon_size` 20.

### Fixed

- Muted `volume` and `microphone` and a disconnected `network` draw in
  the widget's foreground instead of `bar.style.dim`, which in the
  template was near invisible on the widget's background.

## [0.5.0] - 2026-10-15 (untagged)

IPC protocol version 1; event log format version 1.

### Added

- `icon_gap` on `bar.style` (default 0) and per widget in `style`:
  logical pixels between an icon and the text next to it, on top of
  the format's own spacing. The template sets 3.

### Changed

- **Breaking:** `BarStyle` and `WidgetStyle` gain the `icon_gap` field;
  exhaustive struct literals need it or `..Default::default()`.
- Template: widget `padding` 4 → 8.

### Fixed

- Bar widgets given exactly their natural width are no longer cut to
  `…` by float round-off; a lone icon (the `network` widget's ethernet
  glyph) showed as `..`.

## [0.4.1] - 2026-10-15 (untagged)

### Changed

- Template: larger icons on the `layout`, `keyboard_layout`,
  `bluetooth`, `volume`, `microphone` and `temperature` widgets and a
  bar-wide `icon_size` of 18.
- Docs: research on interactive bar GUI (volume and calendar panels,
  OSD, notifications), with a review and proposed decisions in
  `docs/research/system-gui-review.md`; listed as deferred until a
  change plan takes each phase.

## [0.4.0] - 2026-10-14 (untagged)

IPC protocol version 1; event log format version 1.

### Added

- Bar hide options, all `false` by default: `bluetooth`
  `hide_disconnected` (powered, nothing connected) and `hide_off`,
  `battery` `hide_full` (full, or plugged in and not charging),
  `network` `hide_disconnected`, `volume` and `microphone` `hide_muted`,
  `mpris` `hide_paused` (paused or stopped). The template's `bluetooth`
  widget hides while nothing is connected or the adapter is off.

### Changed

- Every `{icon}` value and workspace icon is drawn at the icon size
  whatever its characters (`BAT`, `⏻`, flags), as its own run apart from
  the text. Nerd Font and emoji characters elsewhere still count as
  icons.
- Tray icons follow `icon_size` too: the tray's `style.icon_size`, else
  `bar.style.icon_size`, else the bar's height less padding as before.
  A config with `bar.style.icon_size` set gets tray icons that size.
- `LayoutIcons` defaults are Material Design glyphs: `scroll` U+F056C
  (view carousel), `stack` U+F17F1 (card multiple), `grid` U+F0570
  (view grid). The template draws bar icons at 16, its `layout` icon at 18, its
  `keyboard_layout` icon at 14 and its `volume` icon at 18.
- **Breaking:** `BatteryOptions`, `VolumeOptions`, `NetworkOptions`,
  `BluetoothOptions` and `MprisOptions` gain the hide fields. A config
  that lists every field of these structs no longer compiles; add the
  new fields or end the literal with `..Default::default()`.

## [0.3.0] - 2026-10-13 (untagged)

IPC protocol version 1; event log format version 1.

### Added

- Bar icon size: `BarStyle::icon_size` and `WidgetStyle::icon_size`
  (logical pixels) draw icons bigger or smaller than the text. Icons are
  Nerd Font and emoji characters, whether from `icons` or typed into a
  format; unset, they keep the text size.
- `layout` widget formats: `format` with `{name}` and `{icon}`, and
  `icons: LayoutIcons { scroll, stack, grid }`. The default `{name}`
  shows what it did before.
- `keyboard_layout` bar widget: the active keyboard layout as `{short}`
  (`us`), `{name}` (`English (US)`) or `{icon}` (its `icons` map by
  short name). A left click or the wheel switches layouts.
- `Action::NextKeyboardLayout` and `Action::PrevKeyboardLayout`, also
  as `locusctl action next-keyboard-layout` / `prev-keyboard-layout`.
- IPC: `keyboard_layout_changed` events on the new `keyboard` topic, and
  `keyboard` in the `state` reply (`locusctl debug state` shows it).

### Changed

- **Breaking:** `BarStyle` and `WidgetStyle` gain `icon_size`, and
  `LayoutOptions` gains `format` and `icons`. A config that lists every
  field of these structs no longer compiles; add the new fields or end
  the literal with `..Default::default()`.
- **Breaking:** `Action` gains `NextKeyboardLayout` and
  `PrevKeyboardLayout`; a config matching every `Action` needs the two
  arms.

## [0.2.0] - 2026-10-13 (untagged)

IPC protocol version 1; event log format version 1.

### Changed

- **Breaking:** bar widget options moved into the widget lists. Each
  entry of `left`, `center` and `right` carries its own options, so a
  kind can be listed more than once with different formats, styles,
  sensors, interfaces or time zones:

  ```rust
  right: vec![
      WidgetConfig::Cpu(CpuOptions {
          format: "CPU {usage}%".into(),
          ..Default::default()
      }),
      WidgetConfig::Clock(ClockOptions::date()),
      WidgetConfig::Clock(ClockOptions::default()),
  ],
  ```

  In JSON a bare kind (`"clock"`) still means that widget with default
  options. Validation errors name the entry (`right[3] (cpu)`). A bar
  lists at most one `tray` and one `mpris`.
- **Breaking:** the bar hand-off carries options per widget; `locus-bar`
  must come from the same release as the compositor.

### Removed

- **Breaking:** `BarConfig::widgets` and `WidgetOptions`; set options on
  the listed widgets instead.
- **Breaking:** the `date` widget; list a second `clock`, for example
  `WidgetConfig::Clock(ClockOptions::date())`.

## [0.1.6] - 2026-10-13 (untagged)

### Fixed

- A pending scratchpad whose window was closed or changed before drawing
  returns to closed right away once its timeout has passed, instead of
  on the next tick.

## [0.1.5] - 2026-10-13 (untagged)

### Fixed

- Powerline decorations shape both ends: segments pointing the same way
  nest into each other with no bar background around the tips, and the
  ends at the screen edge are flat.

## [0.1.4] - 2026-10-13 (untagged)

IPC protocol version 1; event log format version 1.

### Added

- Bar widgets that read their data directly, without scripts: `cpu`
  (`/proc/stat`), `memory` (`/proc/meminfo`, with swap), `temperature`
  (hwmon sensors picked by label or chip name), `net_speed` (bytes per
  second through the default-route or a set interface), `bluetooth`
  (`BlueZ` adapters and connected devices), `microphone` (the
  `PipeWire` default source; click mutes, the wheel changes the level)
  and `date` (a second clock with its own format). Each has its options
  under `bar.widgets.<kind>`; the polled ones take `interval_ms`.

### Changed

- The config template builds its whole bar from these widgets; it runs
  no shell scripts any more.

## [0.1.3] - 2026-10-13 (untagged)

### Fixed

- A new window no longer shows as a block in its border colour before its
  first frame: it joins the layout when it first draws, and its neighbours
  resize in that same frame. Its first configure already carries its final
  size, and it gets its output's scale before drawing, so the first frame
  is sharp.

### Changed

- Event logs record a `window_pending` event for each window's initial
  commit; the log format stays version 1 and older logs replay unchanged.

## [0.1.2] - 2026-10-13 (untagged)

### Changed

- Every change raises the version and gets its own section here, and
  `[Unreleased]` is gone. Features and breaking changes are tagged; CI
  pushes their tag and drafts the release once `master` is green. Other
  versions are marked `(untagged)`.
- `cargo xtask release-check` refuses a section marked `(untagged)`, and
  `cargo xtask ci` fails when a section with `### Added` or a
  **Breaking:** entry is marked `(untagged)`.
- New `cargo xtask release-tag` prints the tag the current version needs,
  if any.

## [0.1.1] - 2026-10-13 (untagged)

### Added

- `make help` (the default target) lists the targets.
- `make clean`: removes all build caches (the dev container's target and
  cargo registry volumes, and host `target/`, `stage/`, `dist-bin/`).
- `make stage`: release build in the dev container, laid out under
  `stage/` by `cargo xtask install --destdir stage`. When
  `$XDG_CONFIG_HOME/locus` (override with `CONFIG=`) holds a config
  crate, it is tested and built too and staged as `bin/locus`, so
  `sudo make install` installs your config as `locus`.
- `KeyboardConfig::numlock`: Num Lock is on when the compositor starts
  (default off).

### Removed

- `make deny`, `make snap`, `make docker-clean`: `make ci` runs
  `cargo deny`, `make shell` runs any `cargo xtask` command, and
  `make clean` drops the volumes.

### Changed

- `make install` no longer builds on the host: it copies what
  `make stage` built into `$(DESTDIR)$(PREFIX)`, so `sudo make install`
  needs neither cargo nor docker.
- Docs record the `v0.1.0` tag: release status in the implementation
  plans, and the template README no longer says the tag does not exist.
- Documentation reorganized: a root `README.md`; `docs/` split by kind
  into `architecture/` (one file per topic, replacing `ARCHITECTURE.md`),
  `plans/steps/`, `plans/changes/` and `research/`, with
  `docs/roadmap.md` (was `implementation-plan.md`), `docs/process.md`
  for the change and versioning rules, and an index in `docs/README.md`.
- Config template: nine workspaces, I to IX on `Super+1`..`Super+9`
  (the named IDE, Firefox, Social, Security and Spotify workspaces and
  their `Super+Alt` bindings are gone), 8 px window corner radius, and a
  ghostty scratchpad terminal on `Super+grave`.

### Fixed

- Num Lock, Caps Lock and Scroll Lock LEDs follow the lock state on
  the udev backend; they never lit before.
- `cargo xtask ci` passes between releases: the checkout test of
  `release-check` expects `config-template/` to name the last released
  tag while the version names the next one.

## [0.1.0] - 2026-10-11

The first release: a scrolling tiling Wayland compositor configured by a
Rust crate (`config-template/`). IPC protocol version 1; event log format
version 1.

### Added

- Window management (`locus-wm`): a deterministic state machine over a
  scrolling track per workspace with Stack and Grid layouts, per-workspace
  layout, scroll, order and focus; dialogs as overlays centred on their
  owner; named scratchpads, global or pinned to an output; one workspace
  pool per output with hotplug that never closes a window; rules matching
  app id, title and role, checked against their own examples at build time.
- Animation of track pans, resizes, reorders and scratchpad slides with
  linear, ease-out-cubic and cubic Bézier curves; disabled is duration zero.
- Configuration as a Rust builder validated into `ValidConfig`, every
  problem reported at once with the builder call it is about;
  `locus::default_config()` and the `config-template` crate.
- Compositor on Smithay with a nested `winit` backend, a `udev` backend
  (DRM/KMS, libseat, libinput, multi-GPU, per-connector output and input
  settings, hotplug) and a headless backend for tests.
- Rendering: borders that take space, rounded clips, a scrim under dialogs,
  damage tracking so only what changed is redrawn, cursor themes and client
  cursors.
- Protocols: xdg-shell with popups and grabs, layer-shell with keyboard
  interactivity and popups, data device, primary selection, ext and wlr
  data control, xdg-decoration and KDE server decoration, xdg-activation,
  fractional scale, viewporter, presentation time, linux-dmabuf with
  per-surface feedback, session lock, idle notify and inhibit, wlr output
  power, relative pointer, pointer constraints, cursor shape and wlr
  screencopy; `locus-portals.conf` for `xdg-desktop-portal-wlr`.
- X11 apps through `xwayland-satellite`, started on the first X client, with
  `DISPLAY` given to every spawned process.
- IPC over `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock`: state, workspace
  and window queries, actions, event subscriptions and bar texts as
  newline-delimited JSON; `locusctl` to use it from scripts.
- `locus-bar`, started and restarted by the compositor: workspaces with a
  track minimap, layout, title, clock, battery, volume (PipeWire), network,
  MPRIS, tray with context menus, `custom_script` and `ipc_text` widgets.
- `locus-wallpaper`, started and restarted by the compositor when the
  config names an image: one `background` layer surface per output showing
  its active workspace's image, else the default. JPEG, PNG and WebP;
  modes `Fill` (default), `Fit`, `Stretch`, `Center`, `Tile`; sharp at
  fractional scales. Config: `.wallpaper(path)`, `.workspace_wallpaper(n,
  path)` and their `_with(Wallpaper::new(path).mode(..).color(..))` forms;
  the template uses `.wallpaper(..)` rather than autostarting `swaybg`.
- Event logs: `LOCUS_RECORD=<path>` writes every window-management event
  of a session with checkpoints; `cargo xtask replay` replays one against
  `locus-wm` alone and `--redact` strips window titles for bug reports.
  Recorded logs in `crates/locus-wm/tests/logs/` are a regression suite.
- `locusctl debug frames`: frame CPU time, damaged share and layer count
  per output over the last 600 frames (IPC request `frame_stats`).
- A Wayland session entry (`locus.desktop`), the `locus-session` launcher
  and `cargo xtask install [--prefix] [--destdir]`.

### Fixed

- Rules matching window titles no longer run one regex per rule: a rule set
  with 1000 rules resolves in under 1 µs instead of 42 µs.
- A stopped bar can no longer freeze the session: its hand-off is written
  without blocking.
- Clicks during a slide reach the window where it is drawn, not where it
  is going.

### Known issues

- Not yet run on hardware for this release: the manual checklists of steps
  9 to 15 (nested clients, the bar's system widgets, udev on real GPUs,
  screen sharing, X11 apps under fractional scale) and starting the session
  from GDM or SDDM.
- `locusctl debug frames` reports no damage share on the udev backend.

[0.11.0]: https://github.com/isemenkov/locus/releases/tag/v0.11.0
[0.5.13]: https://github.com/isemenkov/locus/releases/tag/v0.5.13
[0.1.0]: https://github.com/isemenkov/locus/releases/tag/v0.1.0
