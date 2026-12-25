# Change 069 Implementation Plan — Login screen

Change request: a login screen at boot instead of the text console login.
[greetd](https://git.sr.ht/~kennylevinsen/greetd) owns the VT, PAM and
the session start; Locus draws the screen. greetd starts the installed
`locus` in a restricted greeter mode, whose only client is a new
`locus-greeter`. It shows the password card of the polkit agent, passes
the answers to greetd and, once greetd accepts them, starts
`locus-session` as the user. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[polkit.md](../../architecture/polkit.md) (card, attempts, secret
buffer), [compositor.md](../../architecture/compositor.md) (client
supervisors), [config.md](../../architecture/config.md) and
[workspace.md](../../architecture/workspace.md).

## Scope recap

- New crate `crates/locus-greeter` (binary and library): a greetd client
  with a pure state machine, drawn by `locus-prompt`.
- Greeter mode of `locus::run`, chosen by `LOCUS_GREETER=1`: the config's
  look, keyboard, input and outputs, and nothing that starts a program.
- `dist/locus-greeter-session`: the launcher greetd runs. When greeter
  mode fails it falls back to `agreety`, greetd's text login.
- `dist/greetd.toml`: a sample greetd config. `install` puts it under
  `share/locus/`; nothing writes to `/etc`.
- The Locus logo (`assets/locus_logo.png`, supplied by the maintainer)
  above the card on the login screen, in place of the card's padlock icon.
- The card: the host name as title, "Log in as <user>", one no-echo field
  with the PAM prompt, layout and Caps Lock notes, PAM messages and
  errors. Tab picks another user when there are several.

Out of scope, each in the deferral table: a lock screen, a session
picker, power buttons, typing a user name, remembering the last user,
wallpaper and clock, unlocking the keyring with the login password.

## Sources of truth

- `greetd-ipc(7)`, `greetd(5)`, `greetd(1)` (2026-03-27).
- greetd `master`, read 2026-12-25: `greetd/src/context.rs`,
  `session/worker.rs`, `server.rs`. Behaviour only, no code copied (GPL):
  - a failed login keeps its session "being configured", and
    `create_session` is refused until `cancel_session`;
  - `start_session` sends the greeter `SIGTERM` if it still runs after
    5 s; the session starts when the greeter process ends;
  - a greeter that ends without a session makes greetd exit with an
    error;
  - the command words are joined with spaces and run by `/bin/sh -c`
    after `/etc/profile` and `~/.profile`;
  - the supplied environment is set before PAM opens the session, so
    `pam_systemd` sees `XDG_SESSION_TYPE`.
- Arch `greetd` 0.10.3-2: user `greeter` with no home directory, PAM
  service `greetd`, `agreety` as a dependency.
- `crates/locus-polkit` (`session.rs`, `helper.rs`, `ui.rs`) and
  `crates/locus-compositor/src/client_supervisor.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Login daemon | greetd, an optional runtime dependency | PAM, VT handling and the session start need root. greetd is small and packaged; Locus stays without a privileged process |
| Compositor for the greeter | Locus itself in greeter mode | No second compositor to install. `make stage` installs the user's config build as `locus`, so the login screen gets the same outputs, scale, layouts and colours |
| How the mode is chosen | `LOCUS_GREETER=1`, read by `locus::run` | Config crates call `locus::run(config())` and parse no arguments; same pattern as `LOCUS_BACKEND` |
| What the mode keeps | `ValidConfig::for_greeter()` in `locus-config`: appearance, keyboard, input, outputs, and only the bindings that switch the keyboard layout. Autostart, presets at start, scratchpads, rules, wheel bindings, bar, wallpaper, polkit agent, Secret Service and XWayland are off | Before login no key may start a program. An allow-list, so a later config field stays out until someone adds it. VT switching stays, as the way to a text console |
| Hand-off | `GreeterHandoff` in `locus-config`: version, protocol and the `PromptStyle` the polkit card uses | One look, no new config fields, so no breaking change |
| Greeter's end | After `start_session` succeeds it sends IPC `action quit` and exits `0` | The compositor leaves at once and greetd starts the session. The 1 s tick that sees the exit is the fallback |
| Greeter failures | Exit `3` (wrong protocol, no `GREETD_SOCK`, no users) or three exits within 10 s of their start end the compositor with an error; other exits restart it as today | A login screen that cannot work must reach the `agreety` fallback, not a blank screen |
| greetd protocol | Own code: a 32-bit native-endian length and JSON through `serde_json` | Four requests and three replies; no new dependency (`greetd_ipc` would be one) |
| Blocking calls | A thread owns the socket; replies reach the calloop loop over a channel, tagged with their attempt | PAM waits about 2 s after a wrong password; the card must keep drawing. Same shape as the polkit helper |
| Password in memory | The `Secret` buffer; the request is encoded into one `Zeroizing<Vec<u8>>` sized for the worst-case escaping, so it never reallocates. The process is non-dumpable | Same care as `locus-secrets`. `zeroize` is already a workspace dependency |
| Attempts | `cancel_session` first on connect, then `create_session` for the shown user, so the prompt is there before typing. A failure shakes, clears, cancels and creates again; Tab cancels and creates for the next user | greetd refuses a second session until the first is cancelled; a restarted greeter also clears the one its predecessor left |
| PAM messages | `secret` and `visible` both take the no-echo field; `info` and `error` show as notes and are answered empty | Same as the polkit agent. A visible answer (a one-time code) works, it is only not shown |
| Users | `getent passwd`, uid within `UID_MIN..=UID_MAX` of `/etc/login.defs`, without `nologin` or `false` as shell; lowest uid first | Goes through NSS, no new dependency. With one account there is nothing to pick |
| Session command | `locus-session` beside the greeter's executable, else by name, with `XDG_SESSION_TYPE=wayland`, `XDG_SESSION_DESKTOP=locus`, `XDG_CURRENT_DESKTOP=locus`. A path with characters outside `[A-Za-z0-9/._-]` is refused | `locus-session` already picks the user's config build. The words pass through a shell |
| Logo | `Card` gets an optional logo. It is drawn centred above the card with its transparent margin cropped, 640 logical pixels wide, less when the output is narrower; it is left out when the output is too low for logo and card. Only the greeter sets it, so the polkit and keyring cards keep their padlock and their snapshots | The login screen is where a brand mark belongs. At the card's inner width (412) the fine lines would blur |
| Logo file | Built into `locus-greeter` with `include_bytes!`, decoded once by `tiny-skia` (its `png-format` feature is on) and scaled once per output scale | No file to find at run time and no new dependency. The binary grows by 1.3 MiB |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` unchanged | `action quit` exists |
| Version | patch (untagged), one step from the version at landing: `0.7.8` → `0.7.9` after changes 070 and 071 | New feature, backwards compatible: no config field, binding or default changes. No tag due from this change; the one from 068 stands |

## Files created / modified

- `crates/locus-greeter/` (new): `Cargo.toml`, `src/main.rs`,
  `src/lib.rs` (hand-off, `run`), `src/error.rs`, `src/greetd.rs`
  (messages, framing, socket thread), `src/login.rs` (pure state machine),
  `src/users.rs`, `src/ui.rs` (the `Controller`), `tests/`
- `crates/locus-config/src/greeter.rs` (new: `GreeterHandoff`),
  `src/validate.rs` (`for_greeter`), `src/lib.rs`, tests
- `crates/locus-compositor/src/client_supervisor.rs`, `src/lib.rs`,
  `src/state.rs`, `src/error.rs`: a fifth supervisor, its end-of-session
  rule, no activation environment export in greeter mode; tests
- `assets/locus_logo.png` (the maintainer's file, unchanged)
- `crates/locus-prompt/src/ipc.rs`, `src/ui/surface.rs`: send `quit`;
  `src/card.rs`, `src/ui/paint.rs`: the logo; paint tests
- `crates/locus/src/lib.rs`, `src/backend.rs`: `LOCUS_GREETER`
- `dist/locus-greeter-session`, `dist/greetd.toml` (new)
- `Cargo.toml`, `Cargo.lock`, `xtask/src/deps.rs`, `xtask/src/install.rs`
  (binary, launcher, sample, shellcheck), `xtask/src/main.rs`
- `docs/architecture/greeter.md` (new), its `README.md`, `compositor.md`,
  `config.md`, `workspace.md`, `testing.md`, `scope.md`,
  `docs/roadmap.md`, `README.md`, `config-template/README.md`,
  `CHANGELOG.md`

## Phase A — greetd client and login state machine

`greetd.rs`, `login.rs` and `users.rs`, with no Wayland. Events: reply,
connection closed, key. Effects: request, pulse, shake, finished.

## Phase B — Greeter mode

`for_greeter`, `GreeterHandoff`, `LOCUS_GREETER` and the fifth
supervisor: exit `0` stops the compositor, exit `3` or three quick exits
stop it with an error.

## Phase C — The card

The logo in `locus-prompt`'s card. `ui.rs` maps the state machine to a
`Card`; `quit` over IPC after
`start_session`; `main.rs` with the exit codes.

## Phase D — Install and docs

The launcher (journal tag `locus-greeter`, `agreety --cmd locus-session`
when Locus fails), the sample config, `install`, `greeter.md`, and a
README section: install greetd, try it on a spare VT, enable it, go back
to the console login.

## Tests

- `greetd`: every message encodes and decodes as in `greetd-ipc(7)`;
  split and joined frames; an oversized length is an error; proptest that
  arbitrary bytes never panic; the encode buffer never grows, for a
  full-length password of characters that need escaping.
- `login` tables: success; wrong then right password; `info` and `error`
  messages; two questions in a row; Enter before the prompt; Tab during a
  check; a late reply of a cancelled attempt; a `start_session` error;
  greetd closing the socket.
- `users`: uid range, shells, order, missing `login.defs`, no users.
- `for_greeter`: a config that sets everything keeps only the allow-list;
  every binding left switches the layout.
- Supervisor on the test clock: exit `0`, exit `3`, three quick exits, a
  late crash that restarts. The four existing clients behave as before.
- End to end: headless compositor in greeter mode, the real
  `locus-greeter` and a fake greetd socket. Type a wrong password, then
  the right one; check the request sequence, the session command and
  environment, and that the compositor exits `0`.
- `paint` snapshots of the card with the logo at scale 1 and 2 and on an
  output too low for it; the existing polkit and keyring snapshots stay
  byte for byte.
- `install` tree test with the new files; `shellcheck` on the launcher.
- By hand, by the maintainer, before enabling the service: greetd with
  the sample config on a spare VT, from a root console. Log in, wrong
  password, layout switch, log out back to the login screen, Ctrl+Alt+F3
  to a console, two monitors, and `agreety` when `locus-greeter` is
  missing.

Test binaries that do not depend on each other run in parallel.

## Definition of done

- Phases A–D landed; tests and clippy of the touched crates pass in the
  dev container; the full check is left to CI.
- `Cargo.toml` at the next patch version; `CHANGELOG.md` has its
  `(untagged)` section with Added: the login screen for greetd (`locus-greeter`,
  `locus-greeter-session`, `LOCUS_GREETER`, the sample config).
- `greeter.md` covers the security model; the roadmap row and Status are
  filled. The row is `done` after the hand check.

## Open risks to watch during implementation

- **Lockout.** A broken login screen must not lock the machine. The
  fallback to `agreety`, consoles on the other VTs, and trying it on a
  spare VT before enabling the service cover it; the README says so in
  that order.
- **Environment from `~/.bash_profile`.** greetd reads `~/.profile`, not
  `~/.bash_profile`. Variables set there for a console login are missing
  in the session until they move. The README names it.
- **The `greeter` user has no home.** Shader and font caches cannot be
  written to `/`. Check that Mesa and the font lookup only warn; else the
  launcher points `XDG_CACHE_HOME` into `XDG_RUNTIME_DIR`. Fonts under a
  user's home are not visible, so the card may use a fallback font.
- **Logo colours.** The logo is green; the card's accent comes from the
  user's config and may clash. Its soft glow must be blended with
  premultiplied alpha, or its edges turn hard. Check on the hand run.
- **DRM hand-over.** The session's Locus takes the GPU right after the
  greeter's lets go. Check for a black screen or a failed DRM master on
  the hand run.
- **Stale installs.** The login screen runs the installed `locus`, the
  session the user's build. They may differ in version; `locus-greeter`
  comes from the same install as `locus`, so its protocol check holds.
- **PAM limits.** Creating a session per shown user must not count as a
  failed login with `pam_faillock`. Check with `faillock` after tabbing
  through users and cancelling.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| The greeter's binary found like the other clients' (unstated variable) | `LOCUS_GREETER_BIN` | The pattern would give `LOCUS_GREETER`, which is the mode switch: its `1` would be taken as a path |
| Exit `3` or three quick exits end the compositor with an error | A missing or unspawnable `locus-greeter` does too, already in `Compositor::new` | Otherwise it is a blank screen instead of `agreety` |
| Failures cancel and create again | Only after the user answered something; before that the error stays until Enter | A PAM setup that fails at once would loop |
| Not covered | An account PAM accepts without any message logs in on Enter | It would otherwise log in by itself at every boot and logout, and Tab could not reach the other users |
| Logo left out on a low output | The padlock is back in that case | The card keeps an icon |
| Scaling through `tiny-skia` | Own area average in `locus-prompt/src/logo.rs` | `tiny-skia`'s filters look at a few neighbours and drop thin lines at a third of the size |
| The launcher runs `locus` | In the background, with a trap | greetd's `SIGTERM` goes to the launcher and must reach `locus` |

## Status

implemented (0.7.9, untagged), hand check pending.

- Phases A to D landed. In the dev container: the tests of
  `locus-config`, `locus-prompt`, `locus-greeter`, `locus-compositor`,
  `locus`, `locus-polkit`, `locus-secrets` and `xtask`, clippy of the
  touched crates, `shellcheck` on the launcher and the dependency DAG
  check pass. The polkit and keyring card snapshots are unchanged.
- The launcher was run with stand-ins for `locus` and `agreety`: exit 0,
  1, 3, a missing `locus` and `SIGTERM`.
- Not checked, for the hand run: greetd itself, the DRM hand-over, Mesa's
  and fontconfig's caches without a home directory, `faillock` after
  tabbing and cancelling, the logo beside the user's colours.
- The full check is left to CI. `locus-config` got a module, so a
  mutation diff run is due; it waits for approval.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Lock screen | Not asked for; `gtklock` and `swaylock` work | Own change, reusing the card on `ext-session-lock` |
| Session picker | Locus is the session; others start from a console | Follow-up: read `wayland-sessions/` |
| Shut down and restart from the card | The power button works through logind | Follow-up: logind D-Bus and a key hint |
| Typing a user name | Needs a field that shows its text; accounts are listed | Follow-up in `locus-prompt` |
| Remembering the last user | Needs a state file; no gain with one account | With the session picker |
| Wallpaper and clock | Images in a private home are unreadable before login | Follow-up |
| Unlocking the keyring at login | Needs a PAM module | The deferred item of change 061 |
