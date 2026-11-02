# Change 037 Implementation Plan — Input methods

Change request: input methods (fcitx5 and others) work under Locus, so
clients that use `zwp_text_input_v3` (GTK, Qt, `winit` apps such as the
Glyph editor) get compose and CJK input with a candidate popup. Listed
in [roadmap.md](../../roadmap.md#change-requests). Builds on
[compositor.md](../../architecture/compositor.md) (protocols, focus,
popups, session lock) and [config.md](../../architecture/config.md)
(input).

## Scope recap

- Three globals, created only when `input.input_method` is `true`:
  - `zwp_text_input_manager_v3`: text fields in clients.
  - `zwp_input_method_manager_v2`: the input method client (one per
    seat; a second gets `unavailable`).
  - `zwp_virtual_keyboard_manager_v1`: how the input method sends back
    keys it does not consume. Without it, an input method that grabs
    the keyboard swallows every key.
- Text-input focus follows keyboard focus (smithay does this when the
  seat's keyboard focus changes). Windows, layer surfaces and popups
  all qualify.
- Input method popups (candidate list) are tracked in the existing
  `PopupManager` and drawn with their parent's popups, above the
  parent. They stay inside the parent's output: moved left or flipped
  above the text cursor when they would go off the edge.
- Compositor bindings keep working while an input method holds the
  keyboard grab: the keyboard filter runs before the grab.
- Session lock: while locked (any phase other than `Unlocked`), the
  input method's keyboard grab is released and virtual keyboard input
  is dropped, so no input method sees the password and no client types
  into the lock screen. After unlock the input method grabs again on
  its next `activate`.
- Template: `input_method: false` with a comment; the maintainer
  config sets `true` and autostarts `fcitx5 -d` (config-only, not
  built).

Out of scope: `zwp_input_panel_v1` / on-screen keyboards, text-input
v1/v2 (old GTK and Qt protocols), the IME in XWayland clients
(`xwayland-satellite` has no XIM bridge), per-client access filters,
an IPC event for the input method state, a bar widget.

## Sources of truth

- `text-input-unstable-v3.xml`, `input-method-unstable-v2.xml`
  (wayland-protocols-misc), `virtual-keyboard-unstable-v1.xml`.
- smithay 0.7.0: `wayland::text_input`, `wayland::input_method`
  (`InputMethodHandler`, `PopupSurface`, the keyboard grab in
  `input_method_keyboard_grab.rs`), `wayland::virtual_keyboard`,
  `desktop::PopupKind::InputMethod`; anvil's `InputMethodHandler`.
- sway `sway/input/text_input.c` (popup constraint to the output,
  focus handling) and niri `src/handlers/mod.rs` (smithay-based
  wiring).
- `crates/locus-compositor/src/{state,focus,frame,input}.rs`,
  `handlers/{mod,session_lock,xdg_shell}.rs`, `tests/popups.rs`,
  `tests/session_lock.rs`, `crates/locus-config/src/input.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Protocol set | text-input v3 + input-method v2 + virtual keyboard v1 | The smallest set fcitx5 needs; smithay ships all three |
| Default | Off: `input.input_method: false` | The input method global lets one client read what is typed into every text field, and the virtual keyboard lets a client type into the focused window. Opt-in keeps that off for users who do not need it |
| Access | Any client when on (`|_| true`), as the existing data-control and screencopy globals | One trust model across the compositor; per-client filters are a separate change |
| Popup placement | smithay's position from the text cursor rectangle, then clamped to the parent's output: shift left at the right edge, flip above the cursor at the bottom | Candidate lists are tall; smithay does not constrain them |
| `parent_geometry` | The parent's window geometry (windows) or layer geometry, in the coordinates `PopupManager` uses | What anvil and niri return |
| Lock | Release the grab and drop virtual keyboard keys while not `Unlocked` | smithay's grab sends every key to the input method, the lock surface included |
| Bindings | Unchanged order: filter, then grab | Already how `KeyboardHandle::input` works; a test pins it |
| Dependencies | None new: smithay already has the modules; test clients use `wayland-protocols` `unstable` and `wayland-protocols-misc`, already dev-dependencies | No `deny.toml` change |
| Wire formats | No IPC or event log bump; the default config snapshot gains `input.input_method` | Config only |
| Version | patch, `0.5.23` (untagged) | New backwards-compatible feature, off by default, as 035 |
| Tag | Not made due by this change: no **Breaking:** entry, no wire format change, and the template line is a comment, so a fresh config still builds on the last tag | Rules 1-4 |

## Files created / modified

- `crates/locus-config/src/input.rs` (+ tests)
- `crates/locus-compositor/src/state.rs` (globals behind the flag)
- `crates/locus-compositor/src/handlers/{mod,input_method}.rs`
  (`InputMethodHandler`, delegates for the three managers)
- `crates/locus-compositor/src/focus.rs` (grab release on lock)
- `crates/locus-compositor/src/handlers/session_lock.rs` (drop virtual
  keyboard input while locked)
- `crates/locus-compositor/src/frame.rs` (popup clamp, if not already
  covered by the window popup path)
- `crates/locus-compositor/tests/input_method.rs`, `tests/common/mod.rs`
  (text-input, input-method and virtual-keyboard test clients)
- `config-template/src/main.rs` (commented option)
- `docs/architecture/{compositor,config}.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Cargo.toml` (version)

## Phase A — Config

`InputConfig.input_method: bool`, serde default `false`, doc comment
stating what it exposes. Default config snapshot updated.

## Phase B — Globals and focus

`TextInputManagerState`, `InputMethodManagerState` and
`VirtualKeyboardManagerState` created in `LocusState::new` when the
flag is on; `delegate_text_input_manager!`,
`delegate_input_method_manager!`, `delegate_virtual_keyboard_manager!`.
Check that text-input enter/leave follow every focus path in
`focus.rs` (window, layer, popup grab, lock surface) through smithay's
`KeyboardFocus` hook; add explicit calls where a path bypasses it.

## Phase C — Popups

`InputMethodHandler`: `new_popup` tracks `PopupKind::InputMethod`;
`dismiss_popup` removes it; `popup_repositioned` schedules a frame for
the output; `parent_geometry` as decided. Clamp to the parent's output
on reposition. Popups of layer surfaces (a launcher text field) take
the `shell_popups` path.

## Phase D — Lock

On entering any locked phase: if the keyboard grab is the input
method's, unset it. While locked, virtual keyboard key events are
ignored. Unlock restores nothing explicitly; the input method grabs
again when activated.

## Phase E — Docs

`compositor.md` protocol list, a paragraph on input methods (flag,
trust, popups, lock), `config.md` input line, changelog, version,
roadmap row, status.

## Tests

- Flag off: none of the three globals is advertised.
- Flag on: a text-input client focused, an input-method client
  activated; `commit_string` from the input method reaches the client
  as `commit_string` + `done`.
- Focus change to another window: the first client gets `leave`, the
  input method `deactivate`; the second gets `enter`.
- Input method grabs the keyboard: a key reaches the input method, not
  the client; the input method forwards it through a virtual keyboard
  and the client receives it.
- A compositor binding fires while the grab is held and the key
  reaches neither client.
- Popup: positioned under the cursor rectangle; at the bottom-right of
  an output, shifted left and flipped above, inside the output.
- Lock: while locked, keys reach the lock surface, not the input
  method; virtual keyboard keys are dropped; after unlock and a new
  `activate`, the input method gets keys again.
- Second input method on the seat gets `unavailable`.
- Config: serde round trip, default `false`.
- Manual: fcitx5 with a Pinyin or Mozc engine in `foot`, GTK
  `gtk4-demo` entry, and a `winit` app; candidate popup placement on a
  scaled output.

## Definition of done

- Phases A–E landed; `make ci` green; manual fcitx5 check in `make
  nested` done and noted in status.
- `Cargo.toml` at `0.5.23`; `CHANGELOG.md` `## [0.5.23] - <date>
  (untagged)`, Added: input method support behind
  `input.input_method`.
- Roadmap row 037 `done`; status filled.

## Open risks to watch during implementation

- Change 036 is uncommitted in the tree at planning time; if another
  change lands first, this one moves to the next patch.
- Virtual keyboards carry their own keymap; smithay applies it to the
  focused client while it types. Check that the bar's
  `keyboard_layout` widget and the layout IPC event still report the
  real seat layout, not the input method's keymap.
- fcitx5 may release and re-grab the keyboard on every focus change;
  check that the grab never sticks to a destroyed input method object
  (smithay unsets it on destroy; a test covers destroy while grabbed).
- `make nested` (winit backend): the host compositor may own IME for
  the nested window; test fcitx5 inside the nested session only.
- smithay's text-input focus hook runs on `KeyboardHandle::set_focus`;
  focus paths that change surfaces without it (if any) would leave the
  input method on the old surface.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Version `0.5.23` | `0.5.27` | Changes that landed first took 0.5.22–0.5.26, as the open risk foresaw |
| `delegate_input_method_manager!` as smithay ships it | Manager and `zwp_input_method_v2` dispatch wrapped; `LocusState::input_method_client`; a second input method gets an inert object (requests ignored, objects it creates inert) that hears `unavailable` | smithay 0.7.0 `add_instance` sends `unavailable` to the input method already bound and ignores the new one, and destroying the ignored one unregisters the first: a second input method would break the working one. Maintainer chose the fix in Locus |
| `delegate_virtual_keyboard_manager!` | Own `Dispatch` for `zwp_virtual_keyboard_v1` that drops `key` and `modifiers` while locked, then forwards to smithay | smithay has no hook to drop them |
| Lock: release the grab on entering a locked phase | Released on every focus refresh and before every key while locked; text-input focus also cleared while locked | An input method can `grab_keyboard` again while locked; a lock client with a text field would otherwise activate the input method, which could type into it |
| Popup clamp on reposition | Placed in `frame.rs` at every frame (`input_popup_offset`), offset set on the popup for the hit test | smithay puts the popup on top of the cursor rectangle, not under it; placing at draw time also follows window moves and popup size changes |
| Popups stay inside the parent's output | A window's popups inside the usable area (output minus exclusive zones), a layer surface's inside the whole output | Same bounds as xdg popups (change 040) |
| `tests/common/mod.rs` gains the test clients | Dispatchers in `tests/input_method.rs` | Only that binary uses them |
| Tests list | Extra: a new input method binds once the old one is gone; a grab taken while locked does not hold; unit tests of `input_popup_offset` | Cover the wrapper and the lock path |

## Status

done in 0.5.27 (untagged); `make ci` green (1099 tests, `cargo deny`
ok). Template: commented
`input_method: true`; maintainer config sets it and autostarts
`fcitx5 -d` (not built). Open: the manual fcitx5 check in
`make nested` (fcitx5 is not installed on the host) and on a scaled
output.

Open risks checked: a virtual keyboard's keymap goes only to clients
(`send_keymap`), the seat's xkb state and the layout IPC event stay the
real keyboard's; a destroyed input method unsets its grab (tested);
every focus path goes through `refresh_focus` → `KeyboardHandle::set_focus`.
Found: smithay's grab `destroyed` unsets whatever keyboard grab is
installed, so an input method releasing its grab while a menu holds an
xdg popup grab drops the menu's keyboard grab; keys still reach the menu
(it keeps the keyboard focus), only grab bookkeeping is lost.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| On-screen keyboard (`zwp_input_panel_v1`) | Not requested | Own change |
| text-input v1/v2 | Current toolkits use v3 | Own change if an app needs it |
| IME for XWayland clients | `xwayland-satellite` has no XIM bridge | Upstream |
| Per-client access to the input method and virtual keyboard globals | Same trust model as data control today | A change restricting all sensitive globals together |
| Input method grab release dropping an xdg popup's keyboard grab | Keys still reach the menu; needs a wrapper for the grab's `destroyed` or an upstream fix | Upstream smithay, or own change if a menu misbehaves |
