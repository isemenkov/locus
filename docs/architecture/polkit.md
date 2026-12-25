# Polkit agent

`locus-polkit` is Locus's polkit authentication agent: when something
asks polkit for an administrator's password (`pkexec`, `systemctl`, a
package manager), every output dims and a card on the focused output asks
for it. It replaces the `lxqt-policykit-agent` the template used to
autostart. Added in change 047
([plan](../plans/changes/047-polkit-agent.md)).

```
crates/locus-polkit/src/
  main.rs        hand-off from stdin or --config FILE, exit codes
  lib.rs         read_handoff / parse_handoff (protocol check), run
  error.rs       PolkitError: codes and exit codes
  agent.rs       D-Bus thread: session lookup, registration, the AuthenticationAgent object
  identity.rs    unix-user / unix-group identities → users (getent), current user first
  session.rs     pure state machine: queue, shown request, attempts, keys → effects
  helper.rs      helper line protocol (parse, g_strcompress), socket / spawned helper transport
  ui.rs          the Controller the shared overlay runs: request → Card, keys → session

crates/locus-prompt/src/   (shared with locus-secrets, locus-greeter and locus-lock)
  card.rs        Card and Field: title, message, details, identity, fields, notes; LockView: clock, logo
  secret.rs      the typed password: fixed buffer, wiped
  ipc.rs         focused output, keyboard layout and session lock over Locus IPC
  ui/mod.rs      Controller trait, Overlay, Settings, run
  backdrop/      the maze behind the login and lock screens: grid, growth, search, phases
  ui/surface.rs  layer or session lock surfaces (Role), calloop loop, effects, keyboard, maze pacing
  ui/scene.rs    one surface's kept picture: base colour, maze, content; what each change touched
  ui/buffers.rs  the two shm buffers of a surface
  ui/damage.rs   pixel rectangles, and where a buffer is behind the picture
  ui/paint.rs    overlay and card, lock screen (tiny-skia), padlock path
  ui/text.rs     cosmic-text shaping and drawing
  ui/keys.rs     key events → prompt keys
  ui/anim.rs     pulse and shake curves
```

The card, the keys and the drawing live in `locus-prompt`, shared with
the Secret Service ([secrets](secrets.md)). A prompt process implements
`Controller` (the shown request's id, its `Card`, what a key or a
session lock does) and runs `locus_prompt::run` with its role, layer namespace
and theme. The lock screen's role locks the session instead of putting up
layers ([lock screen](lock.md)). The polkit agent's card is built from the request: polkit's
message as the title, the action id and command line as details, "Authenticate
as <user>" as the identity line, one field with the PAM prompt. Its
paint snapshots moved with the code unchanged, byte for byte.

## Process and lifetime

- A separate binary, so the password lives only in a small process and a
  bar crash cannot take the agent down. The compositor supervises it as
  its third first-party client ([compositor](compositor.md), client
  supervisors): `LOCUS_POLKIT`, else `locus-polkit` beside the
  executable, else on `PATH`; started after the bar when
  `polkit.enabled` (the default), with a `PolkitHandoff` on stdin.
- Exit codes: `0` when the compositor goes away; `1` on errors, restarted
  with the supervisor's back-off; `3`, not restarted, for another IPC
  protocol (`polkit_incompatible`), another agent already registered for
  the session (`polkit_agent_exists`, logged once, so running lxqt's
  agent beside it does not loop) and no login session
  (`polkit_no_session`). polkit changing owner on the bus
  (`polkit_authority_gone`, exit 1) restarts the agent to register again.

## D-Bus

- `zbus` on a thread of its own under `zbus::block_on`, as the bar's D-Bus
  thread; events reach the UI loop over a calloop channel. The system
  bus is `DBUS_SYSTEM_BUS_ADDRESS`, else
  `unix:path=/run/dbus/system_bus_socket`.
- Subject: `unix-session` with logind's session of the agent's PID
  (`GetSessionByPID`, then the session's `Id`), else `XDG_SESSION_ID`.
  The compositor's children stay in the login session's scope, so the
  lookup finds the TTY login.
- `RegisterAuthenticationAgent(subject, locale, "/org/locus/PolkitAgent")`;
  locale from `LC_ALL`, `LC_MESSAGES`, `LANG`, else `C`. An error whose
  text says "already exists" is `AgentExists`. Unregistered on a clean
  stop.
- `org.freedesktop.PolicyKit1.AuthenticationAgent`: both methods accept
  only the current owner of `org.freedesktop.PolicyKit1` as the caller
  (`NotAuthorized` otherwise). `BeginAuthentication` resolves the
  identities, hands the request over and answers when it ends: nothing on
  success, `org.freedesktop.PolicyKit1.Error.Cancelled` when cancelled,
  `…Error.Failed` when no offered identity has a known user.
  `CancelAuthentication` forwards the cookie.

## Identities

`unix-user` uids and `unix-group` members (listed members, by name) become
users through `getent passwd` / `getent group` subprocesses, so NSS
sources (LDAP, homed) work without libc calls. Each user once, in order,
the current uid moved first. Tab and Shift+Tab cycle them; each switch
restarts the helper for the new user.

## Helper

polkit's PAM helper checks the password ([polkit 128 source]:
`polkitagentsession.c`, `polkitagenthelper-pam.c`):

- With `/run/polkit/agent-helper.socket` (polkit 126 and later; non-setuid,
  socket-activated) the agent connects and writes the user name and the
  cookie, a line each; polkit learns the caller through `SO_PEERPIDFD`.
  A refused connection falls back to the spawned helper.
- Else `/usr/lib/polkit-1/polkit-agent-helper-1 <user>` (setuid) is
  spawned with the cookie on stdin.
- `LOCUS_POLKIT_HELPER_SOCKET` and `LOCUS_POLKIT_HELPER` replace the two
  paths (tests).
- The helper writes `PAM_PROMPT_ECHO_OFF <text>`, `PAM_PROMPT_ECHO_ON`,
  `PAM_ERROR_MSG`, `PAM_TEXT_INFO`, then `SUCCESS` or `FAILURE`, escaped
  with `g_strescape` (octal for non-ASCII bytes); the agent undoes it like
  `g_strcompress` and answers each prompt with one line. Any other line
  ends the attempt as a failure. Lines past 64 KiB are cut.
- A reader thread per attempt sends lines tagged with the attempt number;
  lines of an older attempt are ignored. Dropping the attempt's `Helper`
  shuts the socket down or kills the child, which ends the reader.

[polkit 128 source]: https://github.com/polkit-org/polkit/tree/128/src/polkitagent

## Session state machine

`session.rs` is pure: events (`Begin`, `Cancel`, helper lines, helper
closed or not started, keys) in, effects (`StartHelper`, `StopHelper`,
`Respond`, `Finish`, `Pulse`, `Shake`) out.

- Requests queue in order; one is shown. `CancelAuthentication` ends the
  shown one or removes a queued one.
- Each attempt starts a helper. Enter answers the prompt; pressed before
  the prompt arrives, the answer goes when it does. Keys other than Esc
  are ignored while the answer is checked.
- `FAILURE` after an answer: the field shakes and clears, the error line
  shows the PAM error of that attempt or "Authentication failed", and a
  new attempt starts. A helper that ends before any answer (or cannot be
  started) leaves the error shown until Enter starts again. Retries go on
  until Esc or polkit cancels.
- `SUCCESS` finishes the request authorized; the next queued one shows.
- `PAM_PROMPT_ECHO_ON` is answered from the same no-echo field with its
  prompt text shown; `PAM_TEXT_INFO` shows as the info line.

## Secret

`Secret` is a fixed 1024-byte boxed buffer: it never reallocates, so no
copy of the password is left behind; input past it is ignored. Removing
characters, clearing and dropping overwrite the bytes with zeros
(`std::hint::black_box` keeps the writes). Submitting moves the buffer
into the `Respond` effect; it is written to the helper and dropped
(wiped) right after. No `zeroize` crate and no `unsafe`.

## UI

- While a request is shown: one `zwlr_layer_shell_v1` surface per
  output on the `overlay` layer, namespace `locus-polkit`, anchored to
  every edge, exclusive zone `-1`, filled with black at `polkit.dim`
  opacity. Clicks land on the overlay and do nothing. Surfaces are
  destroyed when the queue empties.
- The card goes on the IPC state's focused output, read when the request
  is shown, else on the first output. Its surface takes the keyboard
  `exclusive`; the others `none`. The compositor draws `overlay` layers
  above a fullscreen window.
- Card, top-down: a padlock, polkit's message (wrapped), the action id
  and the command line (polkit's `command_line` detail from `pkexec`,
  else `/proc/<polkit.subject-pid>/cmdline`), "Authenticate as <user>"
  (with the Tab hint when there are more), the password field, the
  keyboard layout's short name (IPC `keyboard` topic, the names the bar
  shows) with "Caps Lock is on" on the right, the error or info line, and
  the key hints.
- The field shows the PAM prompt and a padlock, never the characters or
  their number. Each edit (character, Backspace, Ctrl+U) pulses the
  padlock for 160 ms (scale and brighten); a failed attempt shakes the
  field for 300 ms. While either runs the loop wakes every 16 ms.
- Keys: characters append (control characters dropped), Backspace,
  Ctrl+U clears, Enter submits, Esc cancels, Tab / Shift+Tab cycle
  users. Combinations with Alt or Super do nothing. Typing uses SCTK's
  `xkbcommon` keyboard (keysyms, UTF-8, repeat, Caps Lock state).
- Drawing: `tiny-skia` for the overlay, card, field and padlock path
  (no icon font needed); `cosmic-text` for text, the font stack from
  `polkit.font`, else the bar's. Buffers in physical pixels with
  `wp_fractional_scale_v1` and `wp_viewporter`, else integer scale.
- Each surface keeps its picture and two buffers that take turns. A
  change repaints the bounds of the old and the new content, and only
  that is copied and damaged; a buffer first catches up on what changed
  while the other was shown. While the compositor holds both, the change
  waits for a release.
- The login and lock screens run a maze behind the content
  ([lock screen](lock.md#backdrop)); `Settings::backdrop` is `None` here
  and for the keyring card.
- Theme from the hand-off, fallbacks resolved by the compositor: card
  `appearance.background`, text the bar's foreground, accent the active
  border, error the urgent border, corners from `appearance.corner_radius`.

## Compositor side

While the prompt holds the keyboard (an exclusive layer of namespace
`locus-polkit`, or `locus-secrets` for the keyring card, is the
keyboard focus), key bindings are passed to it
instead of run, except `NextKeyboardLayout` / `PrevKeyboardLayout`; the
VT switch keys still switch. Nothing moves focus or workspace under the
prompt. Other exclusive layers (launchers) keep their bindings. Another
client naming its layer `locus-polkit` only gives up its own bindings.

## Security notes

- A full-screen client can draw the same card. The details line (action
  id and command line) is the defence; nothing more in this change.
- Clients of `wlr-screencopy` and of `ext-image-copy-capture` on an
  output can capture the overlay (deferred). Window captures never
  contain it.
- Only polkit's bus owner can start or cancel a request.

## Deferred

Mouse buttons on the card, fingerprint and other non-password PAM
conversations, the action's themed icon (only the padlock is drawn), blur
behind the overlay, hiding the overlay from screencopy, and a drawing
crate shared with the bar: see the plan's status table.
