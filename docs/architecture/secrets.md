# Secret Service

`locus-secrets` is Locus's Secret Service: it owns
`org.freedesktop.secrets` on the session bus, so apps that keep a login
or token through libsecret (Chromium and Electron apps, `secret-tool`,
Python `secretstorage`, oo7 clients) work without a keyring daemon of
the user's own. Secrets live in encrypted keyring files; a locked
keyring asks for its password on the same full-screen card as the
polkit agent ([polkit](polkit.md)), drawn by the shared `locus-prompt`
crate. Added in change 061
([plan](../plans/changes/061-secret-service.md)).

```
crates/locus-secrets/src/
  main.rs            non-dumpable first, then hand-off from stdin or --config FILE, exit codes
  lib.rs             harden, read_handoff / parse_handoff (protocol check), run
  error.rs           SecretsError: codes and exit codes
  service/mod.rs     D-Bus thread: give way or take the name, shared State, answers from the UI
  service/root.rs    org.freedesktop.Secret.Service
  service/collection.rs  org.freedesktop.Secret.Collection (named and alias objects)
  service/item.rs    org.freedesktop.Secret.Item
  service/prompt.rs  org.freedesktop.Secret.Prompt and .Session
  service/paths.rs   object paths ↔ collection names and item ids
  session.rs         transport: plain and dh-ietf1024-sha256-aes128-cbc-pkcs7
  store/mod.rs       the keyring directory: files, aliases.json, broken files
  store/format.rs    the keyring file format
  store/crypto.rs    Argon2id, XChaCha20-Poly1305, HMAC attribute hashes
  store/keyring.rs   one collection in memory, locked or unlocked
  store/fs.rs        keyring directory, atomic write
  prompts.rs         pure state machine: queue, unlock or create card, keys → effects
  caller.rs          the bus peer's program and command line for the card
  ui.rs              the Controller the shared overlay runs

crates/locus-prompt/src/
  card.rs            Card and Field: what a card shows
  secret.rs          the typed password: fixed buffer, wiped
  ipc.rs             focused output, keyboard layout and session lock over Locus IPC
  ui/                overlay surfaces, painting, text, keys, pulse and shake (moved from locus-polkit)
```

## Process and lifetime

- A separate binary, so secrets live only in a small process: a bar or
  polkit crash does not lock the keyrings, and a crash of this one does
  not take the prompt of the other. The compositor supervises it as its
  fourth first-party client ([compositor](compositor.md), client
  supervisors): `LOCUS_SECRETS`, else `locus-secrets` beside the
  executable, else on `PATH`; started after the polkit agent unless
  `secrets.mode` is `off`, with a `SecretsHandoff` on stdin.
- `main` makes the process non-dumpable (`PR_SET_DUMPABLE 0` through
  `rustix`) before reading anything: no core dumps, and other processes
  of the user cannot `ptrace` it or read `/proc/<pid>/mem`. A refusal is
  logged and the process runs on.
- Startup on the D-Bus thread, each give-way case decided before the
  name is taken:
  1. connect to the session bus (none: exit 3);
  2. `NameHasOwner(org.freedesktop.secrets)`: an owner logs
     `secrets_service_exists` with its PID and program, exit 3;
  3. `Auto` only: `ListActivatableNames` lists the name (gnome-keyring,
     KWallet, oo7-daemon installed): `secrets_service_activatable` with
     the activation file found under `$XDG_DATA_HOME` and
     `$XDG_DATA_DIRS` `dbus-1/services`, exit 3; the provider is never
     activated;
  4. open the keyring directory, serve the objects, `RequestName` with
     `DoNotQueue`; `Exists` there (a race) is the same as step 2;
  5. write `ready\n` on stdout, then run the prompt overlay.
- The compositor holds autostart until `ready`, the client's stdout
  closing (it gave way or failed), a failed spawn, or 1 s
  (`secrets_not_ready`), once per session.
- Exit codes: `0` when the compositor goes away; `1` on errors, restarted
  with the supervisor's back-off; `3`, not restarted, for another IPC
  protocol, a name already owned or activatable, and no session bus.
- KeePassXC registers the name only after it starts and does not take
  it from an owner, so with its Secret Service integration on the user
  sets `SecretsMode::Off`.

## D-Bus

`zbus` on a thread of its own, as the polkit agent and the bar. All
objects share one state behind a mutex, never held across an `await`.
Deriving a key (Argon2) runs on a short-lived thread, so calls are served
meanwhile. Secret Service API 0.2:

- `Service`: `OpenSession`, `CreateCollection`, `SearchItems`, `Unlock`,
  `Lock`, `GetSecrets`, `ReadAlias`, `SetAlias`, `Collections`, and the
  collection signals.
- `Collection`: `Delete`, `SearchItems`, `CreateItem` (with `replace`),
  `Items`, `Label`, `Locked`, `Created`, `Modified`, the item signals.
  The `default` alias object always exists, so a client can create into
  it; a write to a missing `default` first shows the create card for
  `login`.
- `Item`: `Delete`, `GetSecret`, `SetSecret`, `Locked`, `Attributes`,
  `Label`, `Created`, `Modified`. `GetSecret` returns a one-element tuple
  in Rust: zbus writes a bare struct as the whole message body, `oayays`,
  where the API wants one `(oayays)` argument.
- `Session.Close`; `Prompt.Prompt`, `Prompt.Dismiss`, `Completed`.
- Errors: `org.freedesktop.Secret.Error.IsLocked`, `.NoSession`,
  `.NoSuchObject`; an unknown session algorithm is
  `org.freedesktop.DBus.Error.NotSupported`.
- `SearchItems` on a locked collection returns the matches in `locked`
  (found by attribute hash), so libsecret then calls `Unlock`.
- `Prompt.Prompt` and `Dismiss` are accepted only from the connection
  that got the prompt path. The `window-id` argument is ignored; the card
  goes on the focused output. Sessions and prompts of a peer that leaves
  the bus (`NameOwnerChanged`) are closed and dismissed.

## Transport sessions

- `plain`: secrets as they are, empty parameters.
- `dh-ietf1024-sha256-aes128-cbc-pkcs7`: Diffie-Hellman in RFC 2409's
  1024-bit group 2 (`crypto-bigint`), the shared value left-padded to 128
  bytes as libsecret does, HKDF-SHA256 with no salt and empty info to a
  16-byte key, AES-128-CBC with PKCS#7 and a fresh random IV per secret.
  Peer keys at most 1 or at least p−1 are refused.

## Storage

- One file per collection, `$XDG_DATA_HOME/locus/keyrings/<name>.keyring`
  (else `~/.local/share/…`), and `aliases.json` (`{"default": "login"}`)
  beside them. The directory is `0700`, files `0600`. Names are
  `[A-Za-z0-9_]`, at most 64 bytes: they become file names and object
  paths. A new collection's name comes from its label.
- Writes are atomic: a temp file in the same directory, `fsync`, rename,
  `fsync` of the directory.
- A file that does not decode is kept as broken: never overwritten, and
  any write to its name is refused naming the file.

File format (little-endian):

```text
"LSK1" version:u8
argon2 memory_kib:u32 passes:u32 lanes:u32 salt:[16]
attribute_hash_salt:[32] nonce:[24]
items:u32 { id:u32 attributes:u16 { hmac:[32] } }
body_len:u32 body:[body_len]
```

- The body is XChaCha20-Poly1305 over the JSON of the label, times and
  items (label, attributes, secret, content type, times), keyed with
  Argon2id of the password. Everything before `body_len` is the
  associated data: a changed header, cost or index fails to open.
- Argon2id costs are stored per file: 64 MiB, 3 passes, 1 lane by default
  (RFC 9106's second recommended setting, about 0.3 s). A file may ask
  for at most 1 GiB, 16 passes and 16 lanes, so a changed header cannot
  make an unlock allocate without bound. Decoding checks every length
  against the bytes left; arbitrary bytes never panic.
- A wrong password is an AEAD failure: `WrongPassword`, never garbage.
- An empty keyring password is refused on the create card.

## Locking

- Collections start locked. Unlocked, a keyring holds the derived key and
  the opened body in `Zeroizing` buffers; locking drops and wipes both.
- `Lock`, process exit, and with `lock_on_session_lock` (default on) a
  session lock seen on the IPC `lock` topic lock every collection; open
  cards are dismissed.
- No idle timeout, no per-application access: any process of the user
  may read an unlocked collection, as with gnome-keyring and KeePassXC.

## Prompt

`prompts.rs` is pure: events (`Begin`, `Verdict`, `End`, keys, session
locked) in, effects (`Check`, `Finish`, `Pulse`, `Shake`) out.

- One card shows at a time; others wait in order.
- Unlock card: "Unlock the keyring “<label>”", the calling program
  (`GetConnectionUnixProcessID` → `/proc/<pid>/exe` file name and the
  command line), one password field. A wrong password shakes and clears
  the field and says so; the user tries again.
- Create card: two fields; Enter or Tab on the first moves on, Enter on
  the second compares them. An empty password or a mismatch shakes.
- Keys do nothing while a check runs. Esc dismisses (`Completed` with
  `dismissed = true`).
- The card's look is the polkit agent's: `SecretsHandoff.style` is the
  `PromptStyle` resolved from the polkit settings. The compositor treats
  an exclusive layer of namespace `locus-secrets` like the polkit one:
  bindings other than the layout switches reach the card.

## Security notes

- Locked search needs the attribute hashes in clear: HMAC-SHA256 of
  `name\0value` keyed with the per-file salt, which is in clear too.
  Anyone with the file can test guessed values (`service=gramdy`). That
  is the exposure of gnome-keyring, which stores unsalted hashes. The
  secrets, labels and attribute values themselves are sealed.
- Key material is not `mlock`ed: rustix's `mlock` is `unsafe`, and
  `mlockall` cannot cover Argon2's 64 MiB under the default 8 MiB
  `RLIMIT_MEMLOCK`. Use encrypted swap or zram.
- A full-screen client can draw the same card; the calling program line
  is the defence, as in the polkit agent.
- Same-user processes cannot read the unlocked key from memory or a core
  dump (non-dumpable), but any of them can ask an unlocked collection
  for its secrets over D-Bus.

## Deferred

Unlock at login through PAM, importing gnome-keyring or KWallet keyrings,
the Flatpak `impl.portal.Secret` backend, an idle lock timeout,
per-application access control, a keyring manager or `locusctl secrets`,
changing a keyring's password, `mlock`, empty-password keyrings and a bar
indicator: see the plan's status table.
