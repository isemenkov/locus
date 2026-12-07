# Change 061 Implementation Plan — Secret Service

Change request: apps that keep a login or token through libsecret
(Gramdy, Chromium and Electron apps, `secret-tool`, Python
`secretstorage`) fail under Locus unless the user installs and starts
a keyring daemon. Seen with Gramdy 0.11.10: "Secure storage is
unavailable", because nothing on the session bus owned
`org.freedesktop.secrets`. Locus gets its own Secret Service,
`locus-secrets`. It is a first-party client that the compositor
supervises like `locus-polkit`. It stores secrets in an encrypted
keyring file. When a locked keyring is needed, the same full-screen
password card as the polkit agent asks for the keyring password. Listed
in [roadmap.md](../../roadmap.md#change-requests). Builds on
[polkit.md](../../architecture/polkit.md) (prompt UI, secret buffer,
supervision), [compositor.md](../../architecture/compositor.md) (client
supervisors), [config.md](../../architecture/config.md) and
[workspace.md](../../architecture/workspace.md).

## Scope recap

- New crate `crates/locus-secrets` (binary and library). The compositor
  supervises it as a fourth first-party client (`LOCUS_SECRETS`, else
  the binary next to `locus`, else on `PATH`). It gets a
  `SecretsHandoff` on stdin and starts after the polkit agent. On by
  default, and it gives way to a keyring the user already has (see
  Config). At session start, autostart waits until the client has
  either taken the bus name or given way, so autostarted apps never
  find the service missing and never trigger another keyring's D-Bus
  activation. The wait is at most 1 s.
- Hardening: the process makes itself non-dumpable at start (no core
  dumps; other processes of the same user cannot `ptrace` it or read
  `/proc/<pid>/mem`). Key material lives in `Zeroizing` buffers.
- It owns `org.freedesktop.secrets` on the session bus and serves the
  Secret Service API 0.2:
  - `Service`: `OpenSession`, `CreateCollection`, `SearchItems`,
    `Unlock`, `Lock`, `GetSecrets`, `ReadAlias`, `SetAlias`, the
    `Collections` property and the `CollectionCreated`,
    `CollectionDeleted` and `CollectionChanged` signals.
  - `Collection`: `Delete`, `SearchItems`, `CreateItem` (with
    `replace`), and the `Items`, `Label`, `Locked`, `Created` and
    `Modified` properties and signals.
  - `Item`: `Delete`, `GetSecret`, `SetSecret`, and the `Locked`,
    `Attributes`, `Label`, `Created` and `Modified` properties.
  - `Session` (`Close`) and `Prompt` (`Prompt`, `Dismiss`, `Completed`).
- Session algorithms: `plain` and
  `dh-ietf1024-sha256-aes128-cbc-pkcs7`. libsecret, `secretstorage`
  and oo7 ask for the DH one first.
- Storage: one file per collection under
  `$XDG_DATA_HOME/locus/keyrings/<name>.keyring`. The secrets, labels
  and attributes are encrypted with a key derived from the keyring
  password. Writes are atomic (temp file, `fsync`, rename) and the
  file mode is `0600`.
- The `default` alias points to a `login` collection. A client's first
  write when no keyring exists opens a prompt that creates `login`
  (new password, typed twice).
- Prompts use the polkit agent's overlay card. The prompt UI moves out
  of `locus-polkit` into a shared library crate, `locus-prompt`.
  - Unlock card: "Unlock keyring 'login'", the calling program (from
    the bus peer's PID: `/proc/<pid>/exe` name and command line), the
    password field, the layout name, and the Caps Lock warning.
  - Create card: new password and confirmation. A mismatch shakes the
    field.
  - A wrong password shakes the field, clears it and lets the user try
    again. Esc dismisses the prompt (`Completed` with
    `dismissed = true`).
- Locking: the `Lock` method; process exit (the derived key is wiped).
  With `lock_on_session_lock` (default on), a session lock seen over
  Locus IPC locks every collection.
- Config: `ConfigBuilder::secrets(Secrets)` with `mode` and
  `lock_on_session_lock`. The card's look comes from the polkit config:
  one prompt theme. `SecretsMode`:
  - `Auto` (default): gives way when the name already has an owner, or
    when another provider is D-Bus-activatable (`ListActivatableNames`
    lists `org.freedesktop.secrets`: gnome-keyring, KWallet,
    oo7-daemon). Such a user already keeps secrets there, and taking
    the name would hide them.
  - `Always`: gives way only to a running owner.
  - `Off`: not started.
- Giving way logs `secrets_service_exists` (with the owner's PID and
  program) or `secrets_service_activatable` (with the provider's
  activation file), then exits `3`, so it is not restarted.

Out of scope:

- Unlocking at login through PAM (`pam_gnome_keyring`-style). That
  needs a PAM module and a greeter hand-off.
- Reading or importing gnome-keyring or KWallet keyrings.
- `org.freedesktop.impl.portal.Secret` for Flatpak apps.
- Locking after an idle timeout.
- Per-application access control. Any process of the user may read an
  unlocked collection, the same as gnome-keyring and KeePassXC. This
  is written down in `secrets.md`.
- A keyring manager UI or a `locusctl secrets` command.
- Changing a keyring's password.

## Sources of truth

- Secret Service API draft 0.2
  (`specifications.freedesktop.org/secret-service-spec/latest/`):
  object paths, the method list, the prompt flow, the `Secret` struct
  `(oayays)`, and the DH session algorithm (IETF 1024-bit MODP group
  2, HKDF-SHA256 with no salt and empty info, AES-128-CBC with PKCS7).
- libsecret 0.21.8 (the host's version), the client side:
  `secret-session.c` (DH exchange, fallback to `plain` on
  `NotSupported`), `secret-service.c` (`Unlock` and prompt handling,
  the `default` alias).
- gnome-keyring `daemon/dbus/gkd-secret-*.c`: behaviour only (alias
  creation, what `SearchItems` returns for locked items). No code is
  copied (GPL).
- oo7 (`crates/oo7` file backend, MIT): how it hashes attributes so
  locked items can still be found. Behaviour only.
- `crates/locus-polkit` (supervision, hand-off, the `Secret` buffer,
  the overlay UI that moves to `locus-prompt`, checking the caller by
  bus owner).
- RFC 9106 (Argon2id parameters), RFC 8439 / XChaCha20-Poly1305 draft.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Own daemon versus supervising gnome-keyring or oo7-daemon | Own crate `locus-secrets` (maintainer's choice) | Same prompt as polkit, supervised with the session, no GNOME pieces |
| Process | Separate binary, fourth `ClientSupervisor` (`SECRETS`) | Secrets live only in a small process. A bar or polkit crash does not lock the keyrings |
| Plan split | One plan, phase A (the `locus-prompt` move) lands first and stays green on its own | The refactor is reviewable alone: unchanged polkit snapshots prove it. A separate plan would add a version without a user-visible step |
| Default | On, as `SecretsMode::Auto` (maintainer's choice). `Auto` gives way to a running owner or an activatable provider | Apps work out of the box on a fresh Locus session. Giving way to gnome-keyring, KWallet or oo7-daemon keeps the secrets of users who already have one. The gap: KeePassXC registers only after it starts, so `Auto` takes the name first and KeePassXC's integration then reports another service. Those users set `SecretsMode::Off`; the changelog's **Breaking:** entry and the README say so |
| Startup order in the client | Connect to the session bus → `NameHasOwner` → `ListActivatableNames` (`Auto` only) → `RequestName` with `DoNotQueue` (`Exists` there is the same as an owner, for the race) → write `ready` | Each give-way case is decided before the name is taken. `DoNotQueue` keeps a client that gave way off the bus queue |
| Prompt UI | Move `locus-polkit/src/ui/` and `secret.rs` into a new library crate `locus-prompt` with a `Card` description (title, message, details, fields, identity line). Both binaries use it | One card, one set of key and animation code, no copy. The polkit agent's look and behaviour stay the same (its snapshots must not change) |
| Workspace edges | `locus-prompt` → core, config, ipc; `locus-polkit` → prompt; `locus-secrets` → core, config, ipc, prompt (`xtask/src/deps.rs`) | Same layering as the polkit agent today |
| File format | `LSK1` magic, version, Argon2id parameters and salt, a random attribute-hash salt, then an XChaCha20-Poly1305 sealed body (serde_json of label, created, modified, items). Per item in clear: id and attribute hashes. The header is the AEAD's associated data, so a changed header fails to decrypt | One AEAD over everything except what search needs; tampering with the parameters or the hashes is detected at unlock |
| Own format versus gnome-keyring's | Own format. Importing gnome-keyring files is deferred | gnome-keyring's format uses iterated SHA-256 and AES-128-CBC with no authentication. Argon2id with an AEAD is stronger, and a later import does not need the format to match |
| Empty keyring password | Refused on the create card ("A keyring needs a password") | An empty password makes the file readable by anyone who copies it. Auto-unlock at login belongs to the deferred PAM work |
| Hardening | `PR_SET_DUMPABLE 0` at start through `rustix::process` (no `unsafe`). No `mlock`: rustix's `mlock` is `unsafe`, and `mlockall` cannot cover Argon2's 64 MiB under the default 8 MiB `RLIMIT_MEMLOCK`. `secrets.md` recommends encrypted swap or zram | Same-user processes cannot read the unlocked key from memory or a core dump. Swap is the remaining exposure, documented rather than half-fixed |
| Readiness before autostart | The client writes `ready\n` on stdout once it owns the name. Autostart is released by whichever comes first: `ready`, the client exiting (it gave way, failed, or got another protocol), a failed spawn, or a 1 s timeout (`secrets_not_ready`, then autostart runs). The supervisor reads stdout through a calloop source, so frames, input and IPC keep running during the wait. The wait happens once per session: restarts after a crash release nothing, because autostart has already run. Only `locus-secrets` pipes stdout | Today the supervised clients start just before autostart with no handshake. An autostarted app reading a secret in its first milliseconds would hit "no service", or D-Bus activation would start another keyring. The expected time is a bus connection and three calls (tens of ms); 1 s only bounds a hung bus, and it is short enough that a broken client never delays the desktop noticeably. The measured time is logged at debug level and recorded in Status |
| Prompt `window-id` | Ignored; the card goes on the focused output | The argument is an X11 or Wayland foreign handle that Locus does not export; the overlay covers every output anyway |
| Key derivation | Argon2id, m = 64 MiB, t = 3, p = 1 (stored in the header, so they can be raised later) | RFC 9106's second recommended setting. About 0.3 s on the host |
| Search while locked | HMAC-SHA256 of `name\0value`, keyed with the per-file attribute-hash salt, which is stored in clear. This is a salted hash, not a secret: anyone with the file can test guessed values. It is the same exposure as gnome-keyring, which stores unsalted hashes | `SearchItems` must return matches in `locked` so libsecret then calls `Unlock`. Without the password Locus cannot read anything else, and lookups would answer "not found", so apps would think the user is signed out |
| DH session | IETF group 2 (1024-bit, as the spec requires): `crypto-bigint` for modular exponentiation, `hkdf` + `sha2`, `aes` + `cbc` | libsecret uses it when the service offers it. Required to work with clients that refuse `plain` |
| New dependencies | `chacha20poly1305`, `argon2`, `hmac`, `hkdf`, `aes`, `cbc`, `crypto-bigint`, `zeroize`; `sha2` and `getrandom` are already in the lockfile | All RustCrypto, MIT/Apache, `cargo deny` clean. Hand-written crypto is not acceptable. `zeroize` is added now, because key material sits inside these crates' types and the polkit approach of a fixed-size buffer wiped by hand cannot reach it. Each is recorded in `workspace.md` |
| Async and D-Bus | `zbus` (workspace) on the session bus on its own thread, UI on calloop, channels between them | Same split as the polkit agent and the bar |
| Caller check on prompts | `Prompt.Prompt` accepted only from the connection that got the prompt path | Another process must not raise someone else's unlock card |
| Who is asking | `GetConnectionUnixProcessID` → `/proc/<pid>/exe` file name and `cmdline` on the card's details line | The user sees which program wants the keyring |
| Collections | `login` is created on first use. `CreateCollection` with a label makes another file after a create prompt. The `default` alias is stored in `aliases.json` beside the keyrings | Spec complete without many keyrings in practice |
| Lock on session lock | IPC `lock` topic; on `locked`, every collection is locked and its key wiped | A locked screen should not leave secrets readable; on by default, can be turned off |
| Exit codes | `0` when the compositor goes away; `1` on errors (restarted); `3` for another IPC protocol, the name already taken, or no session bus | Same as the polkit agent |
| Config | `SecretsConfig { mode: SecretsMode, lock_on_session_lock }` and `Secrets` builder input; `SecretsHandoff` with the mode and the resolved prompt theme taken from `PolkitConfig`; validation code `secrets` | Same split as `PolkitConfig` / `Polkit`. A mode, not a bool, because "on unless the user has another keyring" is the default users need |
| Template | `config-template` code unchanged (it takes the default). `config-template/README.md` gets a "Passwords and keyrings" section: what `Auto` does, when it gives way, `SecretsMode::Off` for KeePassXC, and how to see the decision in the log | The default is right for the template |
| Wire formats | `PROTOCOL_VERSION` and `log::VERSION` unchanged | IPC is only read (`state`, `lock` and `keyboard` topics already exist) |
| Version | minor `0.6.13` → `0.7.0` (untagged) | A changed default: Locus now serves `org.freedesktop.secrets`. A KeePassXC user with Secret Service integration loses it until they set `Off`. **Breaking:** entry. New pub config API (`Secrets`, `SecretsMode`, `ConfigBuilder::secrets`) |
| Tag | due after landing | A **Breaking:** entry; tag only when the maintainer asks |

## Files created / modified

- `crates/locus-prompt/` (new library): `Cargo.toml`, `src/lib.rs`,
  `src/card.rs` (card description), `src/secret.rs` (moved), `src/ui/`
  (`surface.rs`, `paint.rs`, `text.rs`, `keys.rs`, `anim.rs`, moved),
  `tests/` (paint snapshots move with it)
- `crates/locus-polkit/`: `Cargo.toml`, `src/lib.rs`, `src/session.rs`
  (builds a `Card`), the `ui/` and `secret.rs` it no longer has, tests
- `crates/locus-secrets/` (new): `Cargo.toml`, `src/main.rs`,
  `src/lib.rs`, `src/error.rs`, `src/store/` (`format.rs` file format,
  `crypto.rs` KDF / AEAD / HMAC, `keyring.rs` collection in memory,
  `fs.rs` atomic write), `src/session.rs` (plain and DH transport),
  `src/service/` (`service.rs`, `collection.rs`, `item.rs`,
  `prompt.rs`, `paths.rs`), `src/prompts.rs` (pure state machine:
  queue, unlock or create, retries → effects), `src/caller.rs`,
  `src/ipc.rs`, `tests/`
- `Cargo.toml` (members, workspace dependencies), `Cargo.lock`,
  `deny.toml` if a licence needs listing, `xtask/src/deps.rs`, the
  `xtask` install and stage binary lists
- `crates/locus-config/src/secrets.rs` (new), `src/builder.rs`,
  `src/lib.rs`, `src/validate.rs`, tests, the default config wire
  snapshot in `crates/locus/tests/snapshots/`
- `crates/locus-compositor/src/client_supervisor.rs`, `src/lib.rs`,
  `src/state.rs` (fourth supervisor, stdout readiness, deferred
  autostart), `src/spawn.rs` (piped stdout for one client),
  `crates/locus/src/lib.rs`, tests
- `docker/dev/Dockerfile` only if the tests' `dbus-daemon` is missing
  for a session bus (it is present for the polkit tests)
- `docs/architecture/secrets.md` (new), `polkit.md` (UI now in
  `locus-prompt`), `README.md` (contents table), `workspace.md` (DAG,
  edges, new dependencies and why), `compositor.md` (supervisors),
  `config.md`, `testing.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `config-template/README.md`

## Phase A — `locus-prompt` from `locus-polkit`

Move `ui/` and `secret.rs` into `locus-prompt` behind a `Card`
(title, message, details, one or two password fields, identity line or
none) and a `PromptEvent` / `PromptEffect` interface. `locus-polkit`
builds its card from the polkit request. No visible change: the
existing paint snapshots and end-to-end tests pass unchanged, and
their snapshot files move with the code.

## Phase B — Store

`crypto.rs`: Argon2id, XChaCha20-Poly1305, HMAC attribute hashes,
random salts and nonces from `getrandom`. All key material is held in
`Zeroizing`. `format.rs`: encode and decode the file format, with the
version checked. `keyring.rs`: items, search by hashed attributes
while locked and by plain attributes while unlocked, unlock with a
password (wrong password = AEAD failure), lock. `fs.rs`: atomic write (temp file in the same directory, `fsync`,
rename, `fsync` of the directory), `0600`, the directory created
`0700`. A file that fails to decode is never overwritten; a new write
to that collection is refused with an error naming the file. `main.rs`
sets the process non-dumpable before reading anything.

## Phase C — Transport sessions

`session.rs`: `plain`; DH group 2 key exchange, HKDF-SHA256 to a
16-byte AES key, AES-128-CBC with PKCS7 and a random IV for each
secret. An unknown algorithm gets
`org.freedesktop.DBus.Error.NotSupported`.

## Phase D — D-Bus service

`service/`: the objects listed in the scope recap on the session bus,
with `paths.rs` mapping ids to object paths.
- `Unlock` of a locked collection or item returns a prompt path.
  `Prompt.Prompt` shows the card through the `prompts.rs` state
  machine, and `Completed` carries the unlocked paths.
- `CreateItem` into a missing `default` starts the create prompt
  first.
- Spec errors: `IsLocked`, `NoSession`, `NoSuchObject`.
- Signals are sent on every change.
- Name ownership uses `DoNotQueue`. If the name is already owned:
  `secrets_service_exists`, exit `3`.
- `ipc.rs`: focused output and layout (as in the polkit agent), and
  the `lock` topic for `lock_on_session_lock`.

## Phase E — Config and supervision

`SecretsConfig`, `Secrets`, `SecretsHandoff`, validation, and the
builder method. The compositor's fourth supervisor (`LOCUS_SECRETS`)
starts after the polkit agent unless the mode is `Off`. Readiness:
`ClientSupervisor` gets an optional piped stdout with a line reader
(only for this client). `Compositor::autostart` becomes deferred while
a readiness wait is open, and runs on `ready`, after 1 s, when the
client exits, or when the spawn fails. A timeout is logged as
`secrets_not_ready`. The order of autostart commands and presets
(`start_actions`) does not change. Install and stage include the
binary.

## Phase F — Docs

`secrets.md` (layout, file format, threat model: what an unlocked
keyring exposes, the cleartext attribute hashes, fake cards as in
polkit). Update the other architecture files, `config-template/README.md`,
the changelog, the version, the roadmap row and the status.

## Tests

- `locus-prompt`: the moved polkit paint snapshots unchanged; a create
  card (two fields, mismatch shake) snapshot at scale 1 and 2.
- `crypto`: KDF output for fixed parameters (RFC 9106 test vector),
  AEAD round trip, tampered byte → error, HMAC known answer.
- `format`: round trip; proptest that arbitrary bytes never panic in
  decode; unknown version → error; wrong password → `WrongPassword`,
  not a panic or garbage.
- `keyring`: create, store, search while unlocked and while locked
  (paths in `locked`), lock wipes the key and plain data, `replace`
  in `CreateItem`.
- `fs`: atomic write leaves the old file whole when the rename is
  skipped; modes `0600` and `0700`.
- `session`: DH against a fixed peer key (vectors computed once with
  libsecret's algorithm and checked in); plain round trip;
  `NotSupported`.
- `prompts` state machine tables: unlock success; wrong then right
  password; dismiss; create with mismatch then match; queued prompts in
  order; a session lock during a prompt dismisses it.
- D-Bus end to end: a private session `dbus-daemon`, the real binary
  with a fake prompt driver (prompt answers come from the test, no
  Wayland), then:
  - `secret-tool store` / `lookup` / `clear` (libsecret, already in
    the dev image through `libsecret`; if not, Python `secretstorage`
    or a zbus client in the test);
  - a lookup with the keyring locked → `Unlock` → prompt → secret;
  - the name already taken → `secrets_service_exists`, exit `3`;
  - `Auto` with a fake activatable `org.freedesktop.secrets` service
    file in the test bus's service directory →
    `secrets_service_activatable`, exit `3`, and the fake is never
    activated; `Always` with the same file takes the name;
  - `Prompt.Prompt` from another connection refused.
- Wayland: the headless compositor shows the unlock card on the
  focused output and keys reach it (as in the polkit end-to-end test).
- Config: builder, defaults (`mode: Auto`, `lock_on_session_lock:
  true`), validation, the default wire snapshot updated.
- Compositor readiness, with fake clients on the test clock:
  - autostart runs after `ready`;
  - with a silent client, after 1 s, with `secrets_not_ready` logged;
  - with a client that exits, or a failed spawn, at once;
  - with `Off`, with no wait;
  - a restart after a crash does not run autostart again;
  - frames and IPC are served during the wait;
  - the existing start-order tests pass unchanged.
- Hardening: the spawned binary's `/proc/<pid>/status` shows it is not
  dumpable; a keyring file with a flipped header byte fails to
  unlock; a corrupt file is left on disk byte for byte; the create
  card refuses an empty password.
- By hand (`make stage`, install, new session, the default mode,
  KeePassXC's Secret Service integration off):
  - Gramdy sign-in survives a restart of the app;
  - `secret-tool` round trip;
  - unlock card after re-login;
  - lock with `swaylock`, then a lookup prompts again;
  - Chromium keeps its passwords;
  - the readiness time in the debug log is recorded in Status;
  - with KeePassXC's integration turned on and `SecretsMode::Off`,
    KeePassXC serves the name.

## Definition of done

- Phases A–F landed. Narrow checks pass in the container
  (`cargo test -p locus-prompt -p locus-polkit -p locus-secrets -p
  locus-config`, clippy for those crates); the full check is left to
  CI.
- `Cargo.toml` at `0.7.0`. `CHANGELOG.md` gets
  `## [0.7.0] - <date> (untagged)`:
  - Added: `locus-secrets`, Locus's own Secret Service (keyrings for
    libsecret apps) with an unlock prompt; `ConfigBuilder::secrets`
    with `SecretsMode` and `lock_on_session_lock`.
  - Changed: **Breaking:** Locus serves `org.freedesktop.secrets`
    by default, unless another keyring is already running or
    D-Bus-activatable. KeePassXC users with Secret Service integration
    set `SecretsMode::Off`. Autostart waits up to 1 s for it at
    session start.
  - Changed: the polkit agent's prompt UI is shared with the keyring
    prompt (no visible change).
- Tag due noted in the report.
- `cargo deny` passes with the new dependencies, each recorded in
  `workspace.md`.
- A mutants diff run is due (new modules in a new crate) and is
  proposed after landing, not started.
- Roadmap row 061 `done` after the hand check. Status filled.

## Open risks to watch during implementation

- **Locked-search metadata.** Someone with the file can test guesses
  of attribute values (for example `service=gramdy`). Before
  writing `keyring.rs`, check in libsecret's `secret-service.c` and
  `secret-methods.c` whether a lookup with the unlock flag also
  unlocks when `SearchItems` returns every locked item, not only the
  matches, filtered after unlock. If it does, keep the hash key under
  the password, close this leak, and record a deviation.
- **KeePassXC detection.** Check KeePassXC's `src/fdosecrets/` before
  Phase D. If it asks for the name with `ReplaceExisting`, and so takes
  it from an `AllowReplacement` owner, Locus requests with
  `AllowReplacement`, locks and exits `3` on `NameLost`. KeePassXC
  then wins without the user setting `Off`. Record a deviation if so.
- **Readiness and calloop.** Autostart today runs right after
  `Compositor::new` in `crates/locus/src/lib.rs`. Deferring it must
  not change the order of autostart commands and presets
  (`start_actions`) or delay it when secrets are off.
- **`rustix` features.** `set_dumpable_behavior` must be available
  with the workspace's `rustix` features (`process` is already on). If
  it needs another feature, that feature is recorded in
  `workspace.md`.
- **zbus 6 and `(oayays)` with an empty `ay`.** Check that the
  serialisation matches what libsecret expects (the content type is a
  string, the parameters may be empty).
- **Prompt timing.** libsecret calls `Prompt.Prompt` with a window id
  and waits for `Completed` without a timeout. A queued prompt must
  not starve; the state machine dismisses prompts whose caller left
  the bus (`NameOwnerChanged`).
- **Argon2 memory.** 64 MiB per unlock is fine on a desktop. Under the
  test container's memory cap, the tests use small parameters (the
  header carries them).
- **D-Bus activation race.** A `org.freedesktop.secrets.service` file
  from gnome-keyring or KeePassXC can activate another daemon before
  Locus starts its client. That counts as "name taken": exit `3` and a
  logged warning naming the owner's process.
- **`locus-prompt` extraction.** The polkit snapshots must stay
  byte-for-byte. If the `Card` abstraction forces a pixel change, stop
  and ask before updating the snapshots.
- **Mutants budget.** A new pure-ish crate adds mutants time. Check
  `cargo xtask mutants-due` scope and the 060 per-test time gate after
  the tests land.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Wire formats unchanged: the IPC `lock` topic "already exists" | No such topic existed. Added the `lock` topic, the `lock_changed { locked }` event (sent on `ext_session_lock_v1` lock and unlock) and `locked` in `state` (`#[serde(default)]`). `PROTOCOL_VERSION` stays 1 | `lock_on_session_lock` needs the lock seen over IPC. Additive, like the `keyboard` topic in change 011: old clients never subscribe to it. It is still an IPC change, so the tag is due for it too |
| `locus-prompt` takes `ui/` and `secret.rs` | It also takes `ipc.rs` (focused output, keyboard layout, now the session lock); `locus-polkit` keeps a small `ui.rs` with its `Controller` | Both prompts follow the same IPC state; one copy |
| `SecretsHandoff` with "the resolved prompt theme" | `PromptStyle` in `locus-config` (`PolkitHandoff::style()`), carried as `SecretsHandoff.style` | One type for the shared look, not a second copy of seven fields |
| Validation code `secrets` | None | `SecretsMode` and a bool cannot be invalid |
| Files: compositor `client_supervisor.rs`, `lib.rs`, `state.rs`, `spawn.rs` | Also `focus.rs` (namespace `locus-secrets` holds bindings like `locus-polkit`), `handlers/session_lock.rs` and `ipc_server.rs` (the lock event and field), `locusctl` (ignores `locked`), a `large_enum_variant` allow on `BackendChoice` (`HeadlessSpec` grew) | Needed for the keyring card to take keys under bindings, and for the IPC deviation above |
| Version `0.6.13` → `0.7.0` | `0.6.14` → `0.7.0` | Change 062 (security fix) landed first as `0.6.14` |
| `secret-tool` in the D-Bus tests, else `secretstorage` or zbus | A zbus client in the test | No new tool in the dev image; the plan's fallback |
| — | The prompt UI logs `wrong password; asking again` at debug level when a wrong-password verdict lands; the end-to-end test waits for that line before typing again | Keys are ignored while a check runs; under a loaded test run the second password arrived during the first check and was dropped (flaky test) |

## Status

implemented; hand check pending. Narrow checks in the container:
clippy `-D warnings` on `locus-prompt`, `locus-polkit`, `locus-secrets`,
`locus-config`, `locus-ipc`, `locus-compositor`, `xtask` (all targets,
all features); nextest for those crates and `locus`: all pass. The full
check is left to CI. Open:

- The by-hand checks in Tests, including the readiness time from the
  debug log (to record here).
- KeePassXC risk: the name is requested with `DoNotQueue` and without
  `AllowReplacement`, as planned, so KeePassXC users set `Off`; whether
  KeePassXC would take the name with `ReplaceExisting` is to be
  confirmed in the hand check.
- Locked-search risk: kept as planned (salted HMAC in clear); the
  libsecret check for a lookup that unlocks without matches was not
  recorded.
- A mutants diff run (new modules in a new crate) is due after landing.
- Tag due: a **Breaking:** entry and an IPC protocol addition.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| Unlock at login through PAM | Needs a PAM module and greeter hand-off | Follow-up change |
| Importing gnome-keyring / KWallet keyrings | Other file formats; no request yet | Follow-up change |
| Flatpak `impl.portal.Secret` | Portal backend work | Follow-up change, `locus-portals.conf` |
| Idle lock timeout | `lock_on_session_lock` covers the common case | Follow-up change |
| Per-application access control | Same model as gnome-keyring; needs a policy design | Follow-up change |
| Keyring manager UI / `locusctl secrets` | Not needed for apps to work | Follow-up change |
| Changing a keyring password | Rare; recreate the keyring works | Follow-up change |
| `mlock` of key pages | Needs `unsafe` or a new crate; `RLIMIT_MEMLOCK` too small for Argon2 | Follow-up if encrypted swap advice proves not enough |
| Empty-password (auto-unlocked) keyrings | Readable by anyone who copies the file; PAM unlock is the right answer | With the PAM follow-up |
| Locked/unlocked indicator in the bar | Not needed for apps to work | Bar widget follow-up |
