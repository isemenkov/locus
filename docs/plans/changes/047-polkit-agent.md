# Change 047 Implementation Plan — Polkit agent

Change request: replace `lxqt-policykit-agent`, which the template
autostarts today (`config-template/src/main.rs`), with a polkit
authentication agent of Locus's own. When something asks polkit for
authorization (`pkexec`, `systemctl`, a package manager), the agent
dims every output with a full-screen dark overlay above all windows and
shows a centred card: who asks and why, and a password field drawn
like a terminal password prompt. A lock icon sits in the field, typed
characters are not shown, and the icon gives a short pulse on each key.
It is a separate first-party client, `locus-polkit`, which the
compositor supervises the same way it supervises the bar and the
wallpaper. Listed in [roadmap.md](../../roadmap.md#change-requests).
Builds on [compositor.md](../../architecture/compositor.md) (client
supervisors, layer-shell focus), [bar.md](../../architecture/bar.md)
(drawing stack, D-Bus thread), [config.md](../../architecture/config.md)
and [workspace.md](../../architecture/workspace.md).

## Scope recap

- New crate `crates/locus-polkit` (binary and library), supervised by
  the compositor as a third first-party client (`LOCUS_POLKIT`, the
  binary next to `locus`, else on `PATH`), with a hand-off on stdin.
- Registers as the polkit authentication agent for the login session
  on the system bus and serves
  `org.freedesktop.PolicyKit1.AuthenticationAgent`
  (`BeginAuthentication`, `CancelAuthentication`).
- Talks to PAM through polkit's helper: the socket-activated
  `/run/polkit/agent-helper.socket` (polkit 126 and later, the host's
  polkit 128 has a non-setuid helper), else the setuid
  `polkit-agent-helper-1` binary on older systems.
- The UI:
  - One `zwlr_layer_shell_v1` surface per output on the `overlay`
    layer, anchored to all edges, exclusive zone `-1`, filled with a
    translucent dark colour.
  - The surface on the focused output takes the keyboard
    (`exclusive`) and draws the card: an icon, the polkit message, a
    details line (the action id and the `polkit.subject-pid` command
    line), the identity, and the password field with the lock icon.
  - Under the field: the active keyboard layout's short name (so `ua`
    shows when typing a password in the wrong layout), a Caps Lock
    warning, and the PAM error or failure text.
- Keys:
  - Characters append to the secret and the lock icon pulses; nothing
    else shows that a character was typed.
  - Backspace deletes and also pulses. Ctrl+U clears the field.
  - Enter submits. Esc cancels.
  - Tab (and Shift+Tab) cycles the identity when polkit offers more
    than one. The current user is preselected when offered.
- Results:
  - A failure shakes the field, clears it, shows "Authentication
    failed" and starts a new helper session.
  - Retries continue until the user cancels or polkit cancels.
- Requests that arrive while one is shown queue in order.
  `CancelAuthentication` removes a queued request or closes the shown
  one.
- Config: `ConfigBuilder::polkit(Polkit)`, with `enabled`, the font,
  the overlay's opacity and the card's colours; defaults are given.
- Template and user config: the `lxqt-policykit-agent` autostart line
  is removed.

Out of scope:

- Mouse buttons on the card (Cancel / Authenticate). Keyboard only;
  clicks on the overlay do nothing.
- Fingerprint and other PAM conversations beyond passwords: the
  maintainer has no device. `PAM_TEXT_INFO` / `PAM_ERROR_MSG` lines are
  still shown as text, and `PAM_PROMPT_ECHO_ON` is answered from the
  same no-echo field (prompt text shown).
- Blur behind the overlay (renderer work).
- Keeping screencopy clients from capturing the overlay.
- A shared drawing crate with the bar (`locus-widgets` direction in
  [system-gui-review.md](../../research/system-gui-review.md#direction)).
- Translations: the polkit message comes localized from polkit; the
  agent's own few strings are English.

## Sources of truth

- polkit D-Bus API: `org.freedesktop.PolicyKit1.Authority`
  (`RegisterAuthenticationAgentWithOptions`,
  `UnregisterAuthenticationAgent`) and
  `org.freedesktop.PolicyKit1.AuthenticationAgent`; the
  `polkit-1` docs (`/usr/share/dbus-1/interfaces/` on the host if
  present, else the polkit source's `data/*.xml`).
- polkit source, tag 128: `src/polkitagent/polkitagentsession.c` (how
  `libpolkit-agent-1` connects to the helper socket or spawns the
  helper, and the exact lines it writes: user name, cookie),
  `src/polkitagent/polkitagenthelper-pam.c` (helper line protocol:
  `PAM_PROMPT_ECHO_OFF`, `PAM_PROMPT_ECHO_ON`, `PAM_ERROR_MSG`,
  `PAM_TEXT_INFO`, `SUCCESS`, `FAILURE`), and
  `data/polkit-agent-helper.socket` / `@.service`.
- `lxqt-policykit` (identity choice, retry flow): only behaviour, no
  code copied.
- logind `org.freedesktop.login1.Manager.GetSessionByPID` and the
  session's `Id` property for the agent's `unix-session` subject.
- `crates/locus-compositor/src/client_supervisor.rs` (supervision,
  hand-off), `focus.rs` (exclusive overlay keyboard focus).
- `crates/locus-bar/src/transport/layer_shell.rs` (SCTK layer surfaces,
  scale, frame callbacks), `src/engine/text.rs` (cosmic-text use),
  `src/providers/dbus/` (zbus on its own thread).
- `crates/locus-wallpaper` (a minimal first-party client: hand-off
  reading, exit codes, crate layout).

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Process | Separate binary `locus-polkit` (maintainer's choice B) | The password lives only in a small process; a bar crash does not take the agent down |
| Lifetime | Supervised by the compositor (`ClientSpec`, `POLKIT` client), not autostart | Restarted on crash with back-off, gets the hand-off, stops cleanly with the session |
| Workspace edges | `locus-polkit` → core, config, ipc (added to `xtask/src/deps.rs`) | Same as the bar and the wallpaper: hand-off types from config, focused output from IPC |
| Drawing | Own small painter in the crate: `tiny-skia` for the overlay, card, field, padlock path; `cosmic-text` for text | Small enough to write; pulling `text.rs` / `decor.rs` out of the bar is the `locus-widgets` work, deferred |
| Lock icon | Drawn as a `tiny-skia` path (shackle and body), not a font glyph | No dependency on an icon font being installed |
| Key handling | SCTK's `xkbcommon` feature (keysym → UTF-8, repeat, modifiers, layout name) | Password text needs real keymap translation; the bar's raw keycodes cannot type. `xkbcommon 0.8` is already in the lockfile through Smithay, so no new crate is downloaded; the feature is recorded in `workspace.md` |
| Secret storage | `Secret(Vec<u8>)` with a fixed capacity (1024 bytes, longer input ignored) so it never reallocates; on drop and after each send the bytes are overwritten with zeros, then `std::hint::black_box` | Without `zeroize` (a new dependency) or `unsafe` (denied); no realloc means no stray copies |
| Helper transport | Connect to `/run/polkit/agent-helper.socket`; if it is missing, spawn `/usr/lib/polkit-1/polkit-agent-helper-1 <user>` (path from build-time default, overridable by `LOCUS_POLKIT_HELPER`) | The host's helper is not setuid; older systems only have the setuid binary |
| User and group names | `getent passwd <uid>` / `getent group <gid>` subprocesses | Goes through NSS (LDAP, homed) without `unsafe` libc calls or a new crate |
| Identity choice | The current uid first when offered, else the first `unix-user`; a `unix-group` expands to its members | Same as lxqt and GNOME |
| D-Bus | `zbus` (already a workspace dependency) on the system bus, on its own thread; UI on calloop; channels as in the bar | Same split as the bar's D-Bus thread |
| Subject | `unix-session` with the logind session id of the agent's PID, else `XDG_SESSION_ID`; neither found: error and exit `3` | Polkit routes requests by session |
| Another agent registered | Registration fails with polkit's "already exists" error: log it once and exit `3` (no restart) | Running lxqt's agent beside it must not loop restarts |
| Output for the card | The IPC state's `focused_output`, read once per request; unknown → first output | Card where the user looks; overlay dims all outputs |
| Surfaces | Created when a request is shown, destroyed when the queue empties | Nothing on screen or holding the keyboard between requests |
| Pulse | 160 ms scale-and-brighten of the lock icon on each edit, same for every key | Shows the key arrived without showing length |
| Failure | 300 ms horizontal shake of the field, text "Authentication failed", new helper session | Clear retry without a dialog |
| Config | `Polkit { enabled: true, font: None (bar font), dim: 0.6, background, text, accent, error: Option<Color> }` via `ConfigBuilder::polkit`; `PolkitHandoff` in `locus-config` | Themeable like the bar; unset colours fall back to the appearance colours |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` unchanged | No IPC or event log change |
| Version | minor `0.5.32` → `0.6.0` (untagged) | New pub config fields (`Polkit`, `ConfigBuilder::polkit`) and a changed default: the template no longer starts lxqt's agent and Locus now registers its own. **Breaking:** entry |
| Tag | due after landing: breaking entry, and the template no longer matches tag v0.5.28's behaviour | Tag rules; tag only when the maintainer asks |

## Files created / modified

- `crates/locus-polkit/` (new): `Cargo.toml`, `src/main.rs`,
  `src/lib.rs`, `src/error.rs`, `src/handoff.rs`, `src/secret.rs`,
  `src/identity.rs`, `src/helper.rs` (line protocol + transport),
  `src/agent.rs` (D-Bus service, registration, queue),
  `src/session.rs` (request state machine), `src/ui/` (`surface.rs`,
  `paint.rs`, `text.rs`, `keys.rs`, `anim.rs`), `tests/`
- `Cargo.toml` (member, version, SCTK `xkbcommon` feature on the
  workspace dependency or per crate), `Cargo.lock`
- `xtask/src/deps.rs` (edges), `deny.toml` if needed
- `crates/locus-config/src/polkit.rs`, `src/builder.rs`, `src/lib.rs`,
  tests
- `crates/locus-compositor/src/client_supervisor.rs`, `src/lib.rs`
  (third supervisor), `crates/locus/src/lib.rs` (`ClientSpec` for it),
  tests
- `docker/dev/Dockerfile` only if `libxkbcommon` headers or a test
  `dbus-daemon` are missing (they are present for the compositor and
  the bar's tests)
- `config-template/src/main.rs`, `~/.config/locus/src/main.rs`
  (drop `lxqt-policykit-agent`; user config built on request)
- `docs/architecture/polkit.md` (new), `README.md` (contents table),
  `workspace.md` (DAG, edges, xkbcommon feature), `compositor.md`
  (supervisors), `config.md`, `testing.md`, `docs/roadmap.md`,
  `CHANGELOG.md`, `Makefile` / `xtask` stage step if binaries are
  listed there

## Phase A — Crate skeleton and supervision

Crate with `main` reading the `PolkitHandoff` from stdin (as the
wallpaper does), protocol check, exit `3` on mismatch.
`PolkitHandoff` and `Polkit` options in `locus-config` with the builder
method. The compositor's third `ClientSupervisor` (`POLKIT`,
`LOCUS_POLKIT`), started after the bar when `enabled`. Edges in
`xtask/src/deps.rs`; staging/install includes the binary.

## Phase B — Helper protocol and secrets

`secret.rs`; `helper.rs`: a pure line parser (`HelperLine` enum) and
writer, plus the transport (socket first, spawned helper fallback)
behind a trait so tests use a fake. `identity.rs`: identities from the
`a(sa{sv})` list, `getent` lookups, preselection.

## Phase C — Agent on D-Bus

`agent.rs`: system bus connection, logind session lookup,
`RegisterAuthenticationAgentWithOptions` (`fallback: false`), the
`AuthenticationAgent` object. `BeginAuthentication` queues a request
and answers when its session ends: return on `SUCCESS`, error
`org.freedesktop.PolicyKit1.Error.Cancelled` on cancel.
`CancelAuthentication` by cookie. `session.rs`: the pure state machine
(queue, shown request, identity, prompt, retries, result), driven by
events from D-Bus, the helper and keys, emitting effects.

## Phase D — Overlay UI

`ui/surface.rs`: layer surfaces per output while a request is shown,
`exclusive` keyboard on the card's output, scale and fractional scale
like the bar. `ui/keys.rs`: xkb key events to `session` events.
`ui/paint.rs`: overlay fill, card, icon (`icon_name` from polkit through
`freedesktop-icons`-free fallback: drawn padlock only, see risks),
message, details, identity line, field with lock icon, layout and Caps
Lock line, error line. `ui/anim.rs`: pulse and shake through frame
callbacks.

## Phase E — Configs and docs

Template and user config drop lxqt's agent. `polkit.md`, other
architecture files, changelog, version, roadmap row, status.

## Tests

- `helper` parser: every line kind, unknown lines, missing newline;
  proptest that arbitrary input never panics.
- `secret`: content is zeros after `clear` and after send; capacity
  never grows; input past the cap is ignored.
- `identity`: current user preselected; group expansion; empty list
  is an error.
- `session` state machine tables: begin → prompt → success; failure →
  retry with cleared field; cancel by Esc; `CancelAuthentication` of the
  shown and of a queued request; two queued requests in order; Tab
  cycling identities.
- Helper end to end against a fake helper on a socketpair (script of
  lines in, answers out).
- D-Bus: a private `dbus-daemon` with a fake `Authority` and fake
  logind; the agent registers with the right subject and path;
  `BeginAuthentication` with a fake helper returns on success and errors
  on cancel; "already exists" makes the agent exit `3`.
- Wayland: headless compositor (`test-support`) with two outputs: on a
  request one overlay surface per output on the `overlay` layer,
  keyboard focus on the focused output's surface, surfaces gone after
  the result; compositor key bindings not run while it holds the
  keyboard.
- Paint snapshots at scale 1 and 2: card idle, after a failure, with
  Caps Lock and layout `ua`.
- Compositor: supervisor starts `locus-polkit` only when enabled; config
  builder and handoff serde defaults.
- By hand on a TTY (`make stage`, install, new session): `pkexec true`,
  `systemctl restart` of a system unit, wrong password then right one,
  Esc, two requests at once, layout switched to `ua`, two monitors,
  over a fullscreen window, no lxqt agent running.

## Definition of done

- Phases A–E landed; `make ci` green; template builds against the
  workspace (`cargo xtask template` only if asked).
- `Cargo.toml` at `0.6.0`; `CHANGELOG.md` `## [0.6.0] - <date>
  (untagged)`:
  - Added: `locus-polkit`, Locus's own polkit agent, with a full-screen
    prompt; `ConfigBuilder::polkit`.
  - Changed: **Breaking:** Locus registers its own polkit agent by
    default; the template no longer starts `lxqt-policykit-agent`. Turn
    it off with `Polkit::enabled(false)` to keep another agent.
- Roadmap row 047 `done`; status filled; manual TTY check passed; tag
  due noted in the report.

## Open risks to watch during implementation

- **Helper socket protocol.** The lines written to
  `/run/polkit/agent-helper.socket` (user name, cookie, and whether the
  service learns the caller from `SO_PEERCRED`) must match polkit 128's
  `polkitagentsession.c` exactly; read it before writing `helper.rs`.
- **Key bindings during the prompt.** `focus.rs` gives the exclusive
  overlay layer the keyboard, but compositor bindings may still run
  first; a binding must not move focus or switch workspace under the
  prompt. If they do, the fix is a compositor change in this plan
  (bindings suppressed while an exclusive overlay layer holds focus,
  VT switch kept) and a deviation.
- **Overlay above fullscreen.** Check the render order puts `overlay`
  layer surfaces above a fullscreen window (change 044).
- **Session id under a TTY login.** `GetSessionByPID` for a process the
  compositor spawned must return the login session; if not, use the
  compositor's `XDG_SESSION_ID` from the environment.
- **Icon.** The polkit `icon_name` needs an icon theme lookup; to keep
  `freedesktop-icons` / `resvg` out of this crate, the first version
  draws only the padlock. Recorded as deferred if so.
- **xkbcommon feature.** Enabling SCTK's `xkbcommon` must not change
  the bar's build (feature unification is per build; check the bar's
  binary size and `cargo deny`).
- **Fake prompts.** A full-screen client can draw the same card; the
  details line is the defence. Note it in `polkit.md`, nothing more in
  this change.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Compositor bindings change only if needed (risk) | Needed: `input.rs` ran bindings before an exclusive overlay got keys. While a layer of namespace `locus-polkit` is the exclusive keyboard focus, bound keys reach the prompt; `Next/PrevKeyboardLayout` and VT switches still run (`focus.rs` `polkit_prompt`) | Maintainer's choice: scoped to the prompt so fuzzel (`layer=overlay`) keeps its bindings; the layout must stay switchable while typing a password |
| Layout name from SCTK's xkbcommon | From the compositor over IPC (`keyboard` topic and `state` reply), the short names the bar shows; xkbcommon only types | Same names as the bar's layout widget, no keymap parsing in the client |
| `RegisterAuthenticationAgentWithOptions` (`fallback: false`) | `RegisterAuthenticationAgent` | The same registration (no fallback); the documented method of polkit 128's interface XML |
| Helper transport behind a trait | One `Helper` type; `Helper::over_stream` takes any connected socket, so tests drive it with a fake helper on `UnixStream::pair` or a socket path | Socket and pipe differ only in setup; a trait added nothing |
| Pulse and shake through frame callbacks | The loop wakes every 16 ms while an animation runs | Two short animations; no per-surface callback bookkeeping |
| — | Added: only the bus owner of `org.freedesktop.PolicyKit1` may call the agent (`NotAuthorized` otherwise) | Another process on the system bus must not open a fake prompt through the real agent |
| — | Added: polkit changing bus owner exits `1` (`polkit_authority_gone`) so the supervisor restarts and re-registers | A restarted polkit forgets registered agents |
| — | Added: `LOCUS_POLKIT_HELPER_SOCKET` beside `LOCUS_POLKIT_HELPER` | The end-to-end test's fake helper socket |
| `Polkit { … }` config struct | `PolkitConfig` (data) and `Polkit` (builder input, colours as `&str` recorded with their call site), validation code `polkit` (`dim` in `0..=1`, a set font stack non-empty), `PolkitHandoff` with fallbacks resolved and `corner_radius` | Same split as `WallpaperConfig` / `Wallpaper` |
| No session: error and exit `3` | As planned; also logged as `polkit_no_session` | — |
| Keys during a check | Ignored until the helper answers (Esc still cancels) | The secret is cleared on failure anyway |
| Paint snapshots | With the bar's fixture font (`locus-bar/tests/fonts`) | No second copy of the font |
| — | `config-template/README.md` gets a polkit section; `docker/dev/locus-session` unchanged (no system bus in the container: the agent exits `1` and is retried with back-off) | Docs for template users; the dev session is unaffected otherwise |

## Status

done: live-checked by the maintainer in daily use, no bugs found
(2026-11-27).

implemented, live check pending: `make ci` green; manual TTY check
(`make stage`, install, new session) not yet done. User config
(`~/.config/locus`) edited, not built. Tag due: a **Breaking:** entry
and a template change the last tag (v0.5.28) cannot serve.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Mouse buttons on the card | Keyboard first | Follow-up change |
| Fingerprint and other non-password PAM flows | No device to test | Follow-up change when needed |
| Blur behind the overlay | Renderer work | `render.md` effects |
| Hide overlay from screencopy | Needs a per-surface capture policy | Compositor security work |
| Shared drawing with the bar | `locus-widgets` not built yet | System GUI phase 1 |
| Action icon from the icon theme | Keeps `freedesktop-icons` / `resvg` out of the crate; the padlock is drawn instead | Follow-up change |
