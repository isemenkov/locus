# Login screen

`locus-greeter` is Locus's login screen, a client of
[greetd](https://git.sr.ht/~kennylevinsen/greetd). greetd owns the VT,
PAM and the start of the session; Locus only draws the screen and passes
the answers on, so no part of Locus runs with privileges. Added in change
069 ([plan](../plans/changes/069-greeter.md)).

```
crates/locus-greeter/src/
  main.rs        hand-off from stdin or --config FILE, exit codes
  lib.rs         harden, read_handoff (protocol check), session command, run
  error.rs       GreeterError: codes and exit codes
  greetd.rs      greetd-ipc(7) messages, framing, the thread that owns the socket
  login.rs       pure state machine: attempts, prompts, keys → requests and effects
  users.rs       who can log in: getent passwd, /etc/login.defs
  ui.rs          the Controller the shared overlay runs: login → Card, logo

dist/locus-greeter-session   what greetd runs: greeter mode, then agreety when it fails
dist/greetd.toml             sample greetd config, installed as share/locus/greetd.toml
dist/arch/locus-greeter.service   the Arch package's unit: greetd with that config
dist/arch/locus.install      enables the unit on the first install
```

## Chain

```
greetd (root) ── locus-greeter-session (user greeter)
                   ├── locus, LOCUS_GREETER=1 ── locus-greeter ── GREETD_SOCK ── greetd
                   └── agreety, when locus fails
greetd ── locus-session (the user), once the greeter is gone
```

- `locus::run` reads `LOCUS_GREETER=1` and runs on
  `ValidConfig::for_greeter()` ([config](config.md)): appearance,
  keyboard, input, outputs, backdrop and only the `NextKeyboardLayout` /
  `PrevKeyboardLayout` bindings. The bar, wallpaper, polkit agent, Secret
  Service, XWayland, autostart, presets, scratchpads, rules and wheel
  bindings are off, and nothing is exported to the D-Bus activation
  environment. `for_greeter` names every config field, so a new one does
  not compile until someone decides about it.
- The installed `locus` is the user's config build (`make stage`), so the
  login screen has the user's outputs, scale, layouts and colours.
- The VT switch keys work, as the way to a text console.

## On by default

The Arch package turns the login screen on (change 075,
[plan](../plans/changes/075-login-screen-by-default.md)); `make install`
only copies files, and the README has the manual steps.

- `locus-greeter.service` is a copy of Arch's `greetd.service` with
  `--config /usr/share/locus/greetd.toml` and a conflict with
  `greetd.service`. `/etc/greetd/config.toml` belongs to the greetd
  package and is neither read nor changed. A later greetd may change its
  own unit; the copy follows by hand.
- `post_install` enables it, for the next boot: starting it would take
  VT 1 from the session pacman runs in. It does nothing but print the
  commands when `/etc/systemd/system/display-manager.service` exists. That
  link is the alias of both units and of other display managers, so
  systemd enables only one of them.
- There is no `post_upgrade`, so a login screen the user turned off stays
  off. `pre_remove` disables the unit and does not stop it.
- The service starts only with `graphical.target`; the install message
  says so when that is not the default target.

## Supervision

The greeter is the compositor's fifth first-party client
([compositor](compositor.md), client supervisors): `LOCUS_GREETER_BIN`,
else `locus-greeter` beside the executable, else on `PATH`. It is started
only for a `for_greeter` config, and the compositor ends with it:

| The greeter | The compositor |
| --- | --- |
| exits `0` (logged in) | stops, `locus` exits `0` |
| exits `3` | stops with error `greeter` |
| is missing or does not start | stops with error `greeter` |
| exits otherwise, third time in a row within 10 s of its start | stops with error `greeter` |
| exits otherwise | restarts it, with the usual back-off |

`locus` failing makes `locus-greeter-session` start `agreety`, so a broken
login screen ends in a text login, not in a blank screen.

Exit codes: `0` after a login or when the compositor goes away; `3` for
another IPC protocol (`greeter_incompatible`), no `GREETD_SOCK`
(`greeter_no_greetd`), nobody who can log in (`greeter_no_users`) and a
session launcher path a shell could misread (`greeter_session_path`); `1`
for the rest, greetd closing the connection (`greeter_greetd_gone`)
included.

## greetd

- Frames are a 32-bit native-endian length and JSON. Replies past 64 KiB
  are refused.
- greetd answers each request with one reply, in order. A thread owns the
  socket and blocks on it (PAM waits about 2 s after a wrong password);
  replies reach the calloop loop over a channel, tagged with the request's
  kind and login attempt. Replies of an older attempt are ignored.
- The thread notices a closed socket at the next request.
- `start_session` gets `locus-session` beside the greeter's executable,
  else by name, and `XDG_SESSION_TYPE=wayland`,
  `XDG_SESSION_DESKTOP=locus`, `XDG_CURRENT_DESKTOP=locus`, which are set
  before PAM opens the session. greetd joins the words and runs them with
  `/bin/sh -c`, so a path with characters outside `[A-Za-z0-9/._-]` is
  refused.
- After its success the greeter sends IPC `action quit`; the compositor
  leaves, and greetd starts the session once its greeter process ended.

## Login state machine

`login.rs` is pure: replies and keys in, requests and effects out.

- An attempt is `cancel_session`, then `create_session` for the shown
  user. The cancel clears what a failed login or a greeter that died left
  behind; greetd refuses a second session until then.
- `secret` and `visible` messages both take the no-echo field; `info` and
  `error` show as notes and are answered empty. Several questions in a
  row work.
- Enter before the prompt answers it when it comes. A refused answer
  shakes and clears the field and starts a new attempt; the error line
  shows PAM's own error, else "Authentication failed".
- An attempt that fails before the user answered anything waits for Enter,
  so a broken PAM setup does not loop.
- An account PAM accepts without a word (no password) logs in on Enter,
  not by itself: else the first such account would log in at every boot
  and logout.
- Tab and Shift+Tab pick another user at any time, also during a check;
  the typed password is wiped. Esc and Ctrl+U clear the field.

## Users

`getent passwd` (NSS), uid within `UID_MIN..=UID_MAX` of
`/etc/login.defs` (default 1000..=60000), a shell other than `nologin`
and `false`; lowest uid first. Directories that do not list their users
(most LDAP setups) show only the local ones.

## Card

The card of [`locus-prompt`](polkit.md), in the polkit settings'
`PromptStyle`: the host name as the title, "Log in as <user>", the field,
layout and Caps Lock, the note and the key hints, the backdrop's switch
key among them. Around the card runs the maze of the
[lock screen](lock.md#backdrop). `Card.logo` puts the
Locus logo (`assets/locus_logo.png`, built into the binary) above the
card in place of the padlock: the transparent margin cropped, 640 logical
pixels wide or as wide as the output allows. On an output too low for
both, the padlock is back and the logo is left out. The logo is scaled by
averaging premultiplied pixels, once per size.

## Security notes

- The greeter runs as greetd's `greeter` user and holds no privilege.
  Who may log in is decided by greetd and PAM alone.
- Nothing in greeter mode starts a program from a key, and only processes
  of the `greeter` user reach its Wayland and IPC sockets.
- The typed password lives in `Secret` ([polkit](polkit.md#secret)). The
  request is encoded into one zeroizing buffer sized for the worst-case
  escaping, so it never reallocates. The process is non-dumpable.
- The config that draws the login screen is compiled into the installed
  `locus`, which only root can replace. The user's own files are not read
  before login.

## Deferred

A session picker, power buttons, typing a user name,
remembering the last user, wallpaper and clock, and unlocking the keyring
with the login password: see the plan's status table.
