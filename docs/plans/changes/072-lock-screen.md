# Change 072 Implementation Plan — Lock screen

Change request: Locus's own lock screen in place of `gtklock`, with the
same content, a clock and a password field in the middle of the screen,
and a small Locus logo above them. A new client, `locus-lock`, locks the
session over `ext-session-lock-v1` and checks the password with PAM. A new
action, `Action::Lock`, starts it. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[polkit.md](../../architecture/polkit.md) (the shared prompt),
[greeter.md](../../architecture/greeter.md) (logo, login state machine)
and [compositor.md](../../architecture/compositor.md) (session lock,
client supervisors).

## Scope recap

What the maintainer runs today: `gtklock` 5.0.1 on Super+/, with no config
file, so its built-in look. Read from the layout and CSS inside the
binary:

| | Output with the keyboard | Other outputs |
| --- | --- | --- |
| Clock `%R` (`06:59`) | 32 pt | 96 pt |
| Date `%a, %b %d` (`Fri, Dec 25`) | 12 pt | 28 px |
| Password | "Password:" and a 380 px field, an Unlock button | none |
| Background | one plain colour | the same |

In scope:

- New crate `crates/locus-lock` (binary and library).
- The same screen, drawn by `locus-prompt`, with the logo on top:

  ```
            [ logo, 320 px wide ]
                   06:59
                Fri, Dec 25
      [ Password: (padlock)          ]
        us               Caps Lock is on
           Authentication failed
  ```

- `Action::Lock`, `locusctl action lock`, and `locusctl lock`, which
  returns once the screen is locked (for `before-sleep`).
- Two fixes in the compositor's session lock that a locker depends on
  (Phase A).

Out of scope, in the deferral table: an idle timer, logind's lock and
sleep signals, wallpaper behind the clock, config options, unlocking the
keyring with the password.

## Sources of truth

- `ext-session-lock-v1`; `crates/locus-compositor/src/handlers/session_lock.rs`.
- `smithay-client-toolkit` 0.21.1 `session_lock`: `unlock()` does nothing
  before the compositor sent `locked`.
- `pam_start(3)`, `pam_conv(3)`, `pam_authenticate(3)`, `pam_setcred(3)`,
  `pam_start_confdir(3)`, `pam_faillock(8)`.
- `gtklock` 5.0.1 as installed: its layout, CSS and `/etc/pam.d/gtklock`
  (`auth include login`). Behaviour and look only, no code copied (GPL).
- `crates/locus-greeter`, `crates/locus-polkit`, `client_supervisor.rs`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| How it starts | `Action::Lock`; the compositor runs `locus-lock` as its sixth first-party client, on demand | It gets the look over the usual hand-off, and is restarted if it crashes while the session is locked. With `Action::Spawn` a crash leaves a blank locked screen until someone starts a locker from a console |
| When the session locks | When `locus-lock` asks for it, after it read the hand-off and its PAM process is ready. If that fails it exits without locking, and the compositor logs an error | A lock nobody can open is worse than a failed one. `locusctl lock` reports the failure |
| Supervision | Exit while unlocked: done, no restart. Exit while still locked, code `3` included: restart with the usual back-off until unlocked. Lock while it runs or while locked: nothing | The session stays locked in between, on the plain background |
| Password check | libpam in a child process, `locus-lock --check`, over pipes. The drawing process has no PAM code | PAM modules are foreign C code that may block or crash. The child can be killed and started again while the screen stays up; `swaylock` and `gtklock` also use a separate process |
| PAM binding | Own module, `pam.rs`, for the five functions needed; the only `unsafe` in the crate | `pam-client2` is MPL-2.0 and runs bindgen; `nonstick` is a 0.1 release with four crates behind it. libpam's ABI is stable. libpam itself is a new system library, recorded in `workspace.md` |
| PAM service | `locus-lock` when `/etc/pam.d/locus-lock` exists, else `login` | `gtklock`'s file only includes `login`, so the rules stay the same and nothing has to be written to `/etc`. A service without a file falls to `other`, which refuses everybody |
| Attempts | One starts with the lock, so the prompt is there before typing. A refused one shakes, clears and starts the next. Enter on an empty field is ignored. PAM messages show as notes. An account PAM accepts without asking unlocks on Enter | Same rules as the login screen, except the empty field: `pam_faillock` blocks an account after three failures, and a stray Enter must not count |
| User | The one the process runs as (`getuid`, `getent passwd`) | Nobody else can unlock |
| Look | Colours and font from the polkit settings' `PromptStyle`: its background opaque over the whole output, no card box. Clock 43 and date 16 logical px on the password output, 128 and 28 on the others | gtklock's sizes in pixels, in the user's own colours; no new config fields |
| Field | The field of the login and polkit cards, 380 px wide: prompt and padlock inside, nothing that shows how many characters were typed. No Unlock button, no button that reveals the password | One field everywhere in Locus. It differs from gtklock, which shows a dot per character |
| Logo | `assets/locus_logo.png`, 320 px wide (about 100 high) on every output, half the login screen's; left out on an output too low for it | "Not big". Its fine lines soften at this size, so the snapshot is checked by eye; the size is one constant |
| Which output has the field | The focused one when locking; if it is unplugged, the next. Keys work whichever lock surface holds the keyboard | A click on another monitor moves the keyboard surface, but not the field |
| Clock | `jiff`, system time zone; checked each second, drawn when the text changes | Right within a second after a suspend. `jiff` is already a dependency |
| Layout switch while locked | `NextKeyboardLayout` and `PrevKeyboardLayout` bindings run while locked | Today none do, so a password that needs the other layout cannot be typed if the layout is switched by a binding. The polkit prompt already allows them |
| `lock_changed` over IPC | `locked: true` is sent once every output shows the locked frame, not when the lock is asked for; `state.locked` still turns true at once | `locusctl lock` must not return while the desktop is still on screen, or the machine sleeps with it |
| Greeter mode | `Action::Lock` does nothing; `for_greeter` already drops its binding | Nobody is logged in |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` stay | Kept until 1.0.0 |
| Template | `config-template/` keeps `gtklock` until the next tag | It is pinned to v0.6.3, which has no `Action::Lock` |
| Version | minor, `0.7.9` → `0.8.0` (untagged) | Breaking: a new `Action` variant breaks an exhaustive `match`, and `lock_changed` moves. A tag is due (it already was); it waits for the maintainer |

## Files created / modified

- `crates/locus-lock/` (new): `Cargo.toml`, `src/main.rs`, `src/lib.rs`,
  `src/error.rs`, `src/pam.rs` (FFI), `src/check.rs` (child process and
  pipe messages), `src/unlock.rs` (pure state machine), `src/clock.rs`,
  `src/ui.rs`, `tests/`
- `crates/locus-prompt/`: `src/ui/surface.rs` (lock surfaces beside layer
  surfaces), `src/ui/paint.rs`, `src/card.rs` (the lock view), tests
- `crates/locus-core/src/action.rs`, `crates/locus-wm/src/{state,effect}.rs`:
  `Action::Lock`, `Effect::Lock`; tests
- `crates/locus-config/src/lock.rs` (new: `LockHandoff`), `src/lib.rs`
- `crates/locus-compositor/src/`: `client_supervisor.rs`,
  `handlers/session_lock.rs`, `input.rs`, `ipc_server.rs`, `lib.rs`,
  `state.rs`; tests
- `crates/locusctl/src/`: `action lock`, `lock`
- `Cargo.toml`, `Cargo.lock`, `xtask/src/{deps,install,main}.rs`
- `docker/dev/Dockerfile`: `libpam0g-dev`
- `docs/architecture/lock.md` (new), its `README.md`, `compositor.md`,
  `polkit.md`, `greeter.md`, `ipc.md`, `config.md`, `workspace.md`,
  `scope.md`, `testing.md`; `docs/roadmap.md`, `README.md`, `CHANGELOG.md`

## Phase A — Compositor

- Fix: `confirm_lock` waits for every output, but a powered-off one never
  renders, so locking with the displays off never completes. Count only
  powered outputs, and check again when one turns off. An output turned on
  later draws the lock from its first frame.
- `lock_changed` moves to the confirmation; layout bindings while locked.
- `Action::Lock`, `Effect::Lock`, `LockHandoff` and the on-demand
  supervisor (`LOCUS_LOCK` names another binary).
- `locusctl action lock`. `locusctl lock` subscribes to `lock`, sends the
  action and waits for `locked: true`; it exits 0 when already locked and
  1 after 5 s.

## Phase B — Password check

`pam.rs`, `check.rs`, `unlock.rs`, with no Wayland. The password lives in
`Secret`, crosses the pipe from a zeroizing buffer, and is handed to PAM in
memory PAM frees. Both processes are non-dumpable. The child ends when its
pipe closes.

## Phase C — Screen

Lock surfaces in `locus-prompt`, the lock view, clock, logo. A password
accepted before `locked` arrived is kept until then, since unlocking
earlier does nothing.

## Phase D — Install and docs

`install`, `lock.md`, and README sections: bind `Action::Lock`, `swayidle`
with `locusctl lock`, what to do when the lock does not open.

## Tests

- Session lock: locks with one output off, all off, and one turned off
  while locking; `lock_changed` comes after the last output's frame; layout
  bindings run while locked and no others do.
- Supervisor on the test clock: exit before locking, exit after unlock,
  crash and exit `3` while locked, a second Lock, a missing binary. The
  other five clients behave as before.
- `unlock` tables: success; wrong then right; empty Enter; `info` and
  `error` messages; two questions; the child dying while idle and while
  checking; success before `locked`.
- `check`: messages round-trip; proptest that arbitrary bytes never panic.
- `pam` against the real libpam with a private service directory
  (`pam_start_confdir`): `pam_permit`, `pam_deny`, a missing service.
- `clock`: midnight, a time zone with DST, text changes only by the minute.
- `paint` snapshots: password output at scale 1 and 2, another output, an
  output too low for the logo, error and Caps Lock. Existing snapshots stay
  byte for byte.
- End to end: headless compositor, real `locus-lock`, a stand-in for the
  check process. Lock, wrong password, right password, unlocked; kill the
  locker while locked and unlock with the restarted one.
- By hand, by the maintainer, with a root console open on another VT:
  unlock, a wrong password, the other layout, two monitors, unplugging one,
  suspend and resume, displays off, `faillock` after a wrong password.

Test binaries that do not depend on each other run in parallel.

## Definition of done

- Phases A–D landed; tests and clippy of the touched crates pass in the
  dev container, rebuilt with `libpam0g-dev`; the full check is left to CI.
- `Cargo.toml` at `0.8.0`; `CHANGELOG.md` has its `(untagged)` section:
  Added (the lock screen, `Action::Lock`, `locusctl lock`), Changed
  (**Breaking:** the variant and the `lock_changed` timing), Fixed (locking
  with displays off).
- `lock.md` covers the security model; the roadmap row and Status are
  filled. The row is `done` after the hand check.
- The maintainer's config (`~/.config/locus`, a path dependency on this
  checkout) binds Super+/ to `Action::Lock`, if they agree; that is a
  separate edit outside this repository.

## Open risks to watch during implementation

- **Lockout.** The first real lock is done with a root console open on
  another VT. `gtklock` stays installed until the hand check passed.
- **`pam_faillock`.** Attempts that are started and dropped must not count
  as failures. Check with `faillock` after locking and unlocking a few
  times, and after killing the locker.
- **`unsafe` in `pam.rs`.** Replies must be allocated with C's allocator,
  since libpam frees them; a panic must not cross the callback. Reviewed on
  its own, before Phase C.
- **`login` rules.** On Arch they include `pam_nologin`, which refuses
  users while `/run/nologin` exists (a shutdown in progress). `gtklock`
  behaves the same today.
- **Memory with several 4K outputs.** Only the output with the field is
  redrawn for a key press or an animation.
- **An upgrade while locked.** A restarted `locus-lock` may be newer than
  the running compositor. The protocol check decides; a refusal is retried,
  and a console is the way out.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| `confirm_lock` checked again when an output turns off | Also when one is unplugged | Same hang, same fix |
| IPC `action` answers `locked` while locked | `lock` is accepted until the lock is confirmed, and answers `internal` when the lock screen cannot be started | `locusctl lock` can tell "already locked" from "about to be" without a race, and reports a missing binary at once |
| `locusctl lock` over the existing `Client` | New `Client::event_within` | The client could only wait without a limit |
| A child that hangs can be killed | Esc does it, offered after 10 s of checking | The plan named no way to ask for it; earlier it would drop an attempt by accident |
| The child ends when its pipe closes | It exits at once, also inside PAM's callback, and gets `SIGKILL` when the screen's process dies | Returning an error from the callback would count in `pam_faillock` |
| Five libpam functions | Six: `pam_start_confdir` for the tests as well | A private service directory |
| The lock is asked for when the check is ready | And when the IPC state arrived, or after 500 ms | Else the field could start on an output that is not focused |
| A stand-in for the check process in tests | `LOCUS_LOCK_CHECK` names it, in release builds too | As `LOCUS_LOCK` and the other clients' variables; whoever sets the compositor's environment already runs as the user |

## Status

Implemented in 0.8.0 (untagged). Tests and clippy of the touched crates
pass in the dev container; the full check is left to CI. Not checked yet:
everything in the by-hand list under Tests, `pam_faillock` included, and
the maintainer's own config still binds `gtklock`. The roadmap row is
`done` after that.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Idle timer | `swayidle` does it, now with `locusctl lock` | Own change |
| logind `Lock` and `PrepareForSleep` signals | Needs D-Bus and a sleep inhibitor; `swayidle` covers both | With the idle timer |
| Wallpaper behind the clock | gtklock shows none | Follow-up, with `locus-wallpaper`'s decoder |
| Clock format, logo and colour options | The polkit colours and gtklock's formats do; config fields are breaking | Follow-up, `LockConfig` |
| Template binds `Action::Lock` | Its tag has no such action | The next tagged version |
| Unlocking the keyring with the password | Needs a PAM module | The deferred item of change 061 |
