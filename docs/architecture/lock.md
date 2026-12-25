# Lock screen

`locus-lock` is Locus's lock screen, a client of `ext-session-lock-v1`:
the clock on every output, a password field on the focused one, a small
logo above both. PAM checks the password. It replaces `gtklock`, whose
content it copies; any other locker still works. Added in change 072
([plan](../plans/changes/072-lock-screen.md)).

```
crates/locus-lock/src/
  main.rs     hand-off from stdin or --config FILE, --check, exit codes
  lib.rs      harden, read_handoff (protocol check), the check's command, run
  error.rs    LockError: codes and exit codes
  pam.rs      the libpam functions a check needs; the crate's only unsafe code
  check.rs    the check process, its messages, and the parent's handle to it
  unlock.rs   pure state machine: replies, keys and the lock → requests and effects
  clock.rs    the time and date as text
  ui.rs       the Controller the shared overlay runs: unlock → Card, clock, logo
```

## Processes

```
compositor ── locus-lock ── locus-lock --check ── libpam
              draws, types    asks PAM; no Wayland
```

PAM modules are foreign C code that may block or crash, so they run in a
process of their own. It can be killed and started again while the screen
stays up.

- `Action::Lock` (`locusctl action lock`, a key binding) starts
  `locus-lock`: `LOCUS_LOCK`, else the binary beside the executable, else
  on `PATH`. It is the compositor's sixth first-party client and the only
  one started on demand ([compositor](compositor.md), client
  supervisors). It gets a `LockHandoff { locus, protocol, style }`,
  `style` the polkit settings' `PromptStyle`.
- `locus-lock` starts the check first: `/proc/self/exe --check`, or the
  program `LOCUS_LOCK_CHECK` names (the tests' stand-in). The check loads
  its PAM rules and says it is ready; only then is the session locked. A
  check that ends before that ends `locus-lock` without a lock
  (`lock_no_check`): a lock nobody can open is worse than none.
- `locusctl lock` returns once every output shows the lock, at once when
  it is locked already, and fails after 5 s ([ipc](ipc.md)).

| `locus-lock` ends | The compositor |
| --- | --- |
| before it locked, any exit code | logs it, starts nothing |
| after the unlock | done |
| while the session is locked, exit `3` or a failed start included | starts it again after 1 s doubling to 30 s, until unlocked |

In between the session stays locked on the plain background. The way out
when it never opens is another VT.

Exit codes: `0` after an unlock or when the compositor goes away, `3` for
another IPC protocol (`lock_incompatible`), `1` for the rest.

## The check

- Messages are a kind byte, a 32-bit little-endian length and at most
  64 KiB. The screen sends `Start` and `Answer`; the check says `Ready`
  once, then for each `Start` prompts, infos and errors and one of
  `Accepted`, `Denied` and `Failed`.
- The service is `locus-lock` when `/etc/pam.d/locus-lock` exists, else
  `login`. A service without a file would get the rules of `other`, which
  refuse everybody.
- The user is the one the process runs as (`getuid`, `getent passwd`).
- `pam_authenticate`, then `pam_setcred(PAM_REFRESH_CRED)`, whose result
  is only logged. No account check: an expired password must not keep its
  user out of a running session.
- The pipes are moved off stdin and stdout before PAM runs, so a module
  that prints or reads cannot disturb them.
- When the screen goes away in the middle of an attempt the check exits
  at once. Answering PAM with a failure instead would count as a wrong
  password in `pam_faillock`, which blocks an account after three.

## State machine

`unlock.rs` is pure.

- An attempt starts as soon as the check is ready. Enter before the
  prompt answers it when it comes. A refused password shakes and clears
  the field and starts the next attempt; the line below shows PAM's own
  error, else "Authentication failed".
- Enter on an empty field does nothing, for `pam_faillock`'s sake.
- An attempt that fails before anything was answered waits for Enter, so
  broken rules do not loop. A user PAM accepts without a question
  unlocks on Enter, not by itself.
- An accepted password waits for the compositor's `locked`: an unlock
  before it does nothing.
- A check that ends is started again after 1 s. While it was idle nothing
  shows and the typed text stays; during a check an error says so.
  Replies of an older process are ignored.
- PAM may take long (a network, a fingerprint reader). After 10 s a note
  offers Esc, which kills the check and starts a new one.

## Screen

Drawn by [`locus-prompt`](polkit.md) in `Role::SessionLock`.

- The lock is asked for when the check is ready and the compositor's IPC
  state arrived, which names the focused output, but after 500 ms anyway.
- The field stays on that output; when it is unplugged it moves to the
  next. Keys work whichever lock surface the compositor gives the
  keyboard, so a click on another monitor changes nothing.
- `PromptStyle`'s background, made opaque, with no card box. The logo is
  320 logical pixels wide and left out where it does not fit. Clock and
  date are 43 and 16 px above the field, 128 and 28 px elsewhere.
- The line for errors and notes is always kept free, so nothing moves when
  one appears. The field shows a padlock, never how much was typed.
- The clock is checked every second and drawn when its text changes, so
  it is right within a second after a suspend. A key press or an
  animation redraws only the output with the field.

## Security notes

- Nothing but an accepted password unlocks: a crash of either process
  leaves the compositor holding the lock.
- The typed password lives in `Secret` ([polkit](polkit.md#secret)),
  crosses the pipe from a zeroizing buffer and is given to PAM in C
  memory that PAM frees. An answer PAM never gets is wiped first. Both
  processes are non-dumpable.
- `pam.rs`: a panic does not cross the callback, and the message count
  and every pointer are checked before use.
- Processes of the same user are not kept out: they can already kill the
  compositor or read its environment.

## Deferred

An idle timer, logind's lock and sleep signals, wallpaper, options for
the clock, logo and colours, and unlocking the keyring with the password:
see the plan's status table.
