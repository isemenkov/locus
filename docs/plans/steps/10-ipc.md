# Step 10 Implementation Plan — IPC + locusctl

Detailed plan for `locus-ipc`, the compositor's IPC server and the
`locusctl` CLI per [roadmap.md](../../roadmap.md).
Builds on [step 9](09-render.md) (its deviations table is
the baseline). Background: [README.md](../../architecture/README.md) sections 2
(DAG: `ipc` depends only on `core` + `serde`), 3 (`StateChange`,
`StateSnapshot`), 6 (`Effect::Broadcast` order, "every input becomes an
`Action`"), 9 (one thread, calloop sources, no tokio), 11 (IPC), 13
(error codes) and 14 (tests).

## Scope recap

Today `Effect::Broadcast` is logged and dropped, and nothing outside the
keyboard can drive `wm`. Step 10 opens the session to scripts and to the
bar (step 11):

- **Protocol** (`locus-ipc`, pure): versioned envelopes, `Request`,
  server `Message` (replies, errors, events), `Event`, `Topic`,
  `IpcError` + `ErrorCode`, newline-JSON `Codec`, an incremental line
  framer shared by server and client, socket path resolution, and a
  blocking `Client` over `std::os::unix::net::UnixStream`.
- **Server** (`locus-compositor/src/ipc_server.rs`): listening socket as
  a calloop source, one source per connection, requests answered on the
  loop thread from `wm`, `Action` requests going through the same
  `handle` + effects path as keybindings, subscriptions fed from
  `Effect::Broadcast`.
- **CLI** (`locusctl`, `clap` derive): `version`, `state`, `workspaces`,
  `windows`, `action …`, `subscribe …`, `debug state`.
- **Discovery:** `LOCUS_SOCKET` in every spawned child's environment.

Out of scope: the bar's consumer side (step 11), `bar_supervisor.rs`,
IPC-only actions that `wm` does not have yet (focus a window by id,
rename workspaces), authentication beyond the socket directory's mode,
a binary codec (the `Codec` trait only leaves room), D-Bus or
`ext-foreign-toplevel` exports, pointer actions.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Wire shape | One JSON object per line, UTF-8, `\n`-terminated. Client → server: `Envelope<Request>`; server → client: `Envelope<Message>`. `Envelope<T> { v: u32, id: Option<u64>, #[serde(flatten)] body: T }`. Example: `{"v":1,"id":7,"type":"action","action":{"type":"focus_next"}}`. | §11. Flat lines read well in `socat` and `jq`. |
| Nested tags | `Request` and `Message` are internally tagged on `type`; variants that carry a tagged core type use a named field: `Request::Action { action }`, `Request::Subscribe { topics }`, `Message::Event { event }`, `Message::State { state }`. | `Action` and `StateChange` are themselves tagged on `type`; a newtype variant would flatten two `type` keys into one object. |
| Requests | `Version`, `State`, `Workspaces`, `Windows`, `Action { action }`, `Subscribe { topics: Vec<Topic> }`, `Unsubscribe { topics }`. `#[non_exhaustive]`. | §11's list plus `Unsubscribe`, so a long-lived client (the bar) can narrow its stream without reconnecting. |
| Server messages | `Message`: `Version { protocol: u32, compositor: String }`, `State { state: StateSnapshot }`, `Workspaces { workspaces: Vec<WorkspaceSnapshot> }`, `Windows { windows: Vec<WindowInfo> }`, `Ok`, `Subscribed { topics }`, `Error(IpcError)`, `Event { event: Event }`. A reply echoes the request's `id`; events carry `id: null`. `#[non_exhaustive]`. | One line type per direction keeps the framer generic; `id` lets a client pipeline requests while subscribed. |
| `Workspaces` / `Windows` | Pure functions in `locus-ipc` over `StateSnapshot`: `workspaces()` is its workspace list; `windows()` flattens columns, overlays and scratchpad windows into `WindowInfo { id, app_id, title, kind: tile \| dialog \| scratchpad, output, workspace, focused }`. | The compositor answers from `wm().snapshot()` only; the mapping is unit-tested without a session. Per-window urgency is not in the snapshot (workspace-level only) and stays out until `wm` exposes it. |
| Events | `locus_ipc::Event` mirrors `StateChange` variant for variant (`workspace_focused`, `layout_changed`, `focus_changed`, `title_changed`, `track_changed`, `scratchpad_changed`, `urgent`, `outputs_changed`) with `From<StateChange>` written as an exhaustive `match`. `#[non_exhaustive]`. | The wire schema is owned and snapshotted by `locus-ipc`; a new `StateChange` variant fails to compile until the protocol decides how to expose it. |
| Topics | `Topic`: one per `Event` variant (`workspace`, `layout`, `focus`, `title`, `track`, `scratchpad`, `urgent`, `outputs`) plus `all`. `Event::topic()` is exhaustive. Subscribing is additive and idempotent. | Scripts ask for exactly what they print; the bar asks for `all`. |
| Initial state | No implicit dump on subscribe. Documented pattern: send `Subscribe` then `State` on the same connection; the reply to `State` reflects every change before it and every later `Event` is newer. | The loop is single-threaded and writes each connection in order, so this is race-free without snapshot-in-subscribe special cases. |
| Subscribed connections | Stay request-capable (requests and events interleave on one stream). | The bar needs one connection for events and clicks (`Action`). |
| Version check | Every request must carry `v == PROTOCOL_VERSION` (`1`); otherwise `unsupported_version` naming both numbers. Unknown fields are ignored in both directions (no `deny_unknown_fields`, which also conflicts with `flatten`). Unknown request `type` → `unknown_request`. | Additive fields don't need a bump; clients can feature-detect new requests by their error code. |
| `ErrorCode` | `snake_case`, stable: `invalid_json` (not JSON or not an object), `invalid_request` (known `type`, wrong fields), `unknown_request`, `unsupported_version`, `request_too_large`, `no_output` (action needs an output and none is connected), `internal`. `IpcError { code, message }` with `thiserror` `"{code}: {message}"`. | §11/§13: scripts match codes, never text. Codes are sent, so every code must be producible by the server or documented as reserved. |
| Client-side errors | `ClientError` (`thiserror`, `code()`): `socket_not_found` (no `LOCUS_SOCKET` and no `XDG_RUNTIME_DIR`/`WAYLAND_DISPLAY`), `connect { path }`, `io`, `decode`, `closed`, `remote(IpcError)` (code = the remote code). | `locusctl` prints `error[code]: message` like `locus` does. |
| Codec | `trait Codec { fn encode<T: Serialize>(&self, value: &T, out: &mut Vec<u8>) -> Result<(), CodecError>; fn decode<T: DeserializeOwned>(&self, line: &[u8]) -> Result<T, CodecError>; }`, one impl `JsonLines`. Separate `LineBuffer` (pure): push bytes, pop complete lines, `max_line` (1 MiB) → `request_too_large`. | §11 asks for the trait; framing is not codec-specific and is the part worth proptesting against split reads. |
| Socket path | `locus_ipc::socket_path(runtime_dir, wayland_display) -> PathBuf` = `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock`; a `WAYLAND_DISPLAY` that is an absolute path uses its file name. Client resolution order: explicit `--socket`, `LOCUS_SOCKET`, then `socket_path` from the environment. | §11; one function used by server, client and tests. |
| Directory safety | Server creates `$XDG_RUNTIME_DIR/locus` with `DirBuilderExt::mode(0o700)`; an existing directory must be owned by the current uid with no group/other bits (`MetadataExt`), else startup fails. Stale socket: if `connect` is refused, remove and bind; if it succeeds, another Locus owns the name → fail. Socket removed on drop. | Not `/tmp`, other users cannot connect (§11). Only `std` APIs, so no `nix`/`rustix` in `ipc` or new deps in the compositor. |
| Who listens | `HeadlessSpec::ipc: IpcSpec { None (default), Path(PathBuf) }`; winit uses `socket_path` for its Wayland socket name. `Compositor::ipc_socket() -> Option<&Path>`. | Headless tests stay hermetic; the IPC socket name follows the Wayland one so two nested sessions don't collide. |
| Server sources | Listener and each connection are calloop `Generic` sources over non-blocking `std::os::unix::net` types (they implement `AsFd`); no `unsafe`. A connection holds its `LineBuffer`, outgoing `Vec<u8>`, `topics` and an id; `WRITE` interest only while output is pending. | §9: one thread, no locks, calloop only. |
| Request handling | In `LocusState::ipc_request`: `Version`/`State`/`Workspaces`/`Windows` read `wm.snapshot()`; `Action` becomes `Event::Action` through the same `handle` + effects path as `input.rs` and replies `Ok` after the effects ran (so `locusctl action quit` gets `Ok` before exit); `Spawn` and `Quit` are allowed. Any request is logged at `debug` with its peer id. | §6 "one code path per behaviour". The socket is user-only, so `Spawn` grants nothing the user lacks. |
| Broadcast | `Effect::Broadcast(change)` → `Event::from(change)` encoded once, appended to every connection subscribed to its topic, in effect order. | §6 already orders broadcasts; encoding once keeps fan-out cheap. |
| Backpressure | Per-connection outgoing cap (4 MiB). A connection over the cap is dropped with a `warn!` naming its id; no `lagged` message. Read side: lines over 1 MiB get `request_too_large` and the connection is closed (the stream can't resync). | A stuck subscriber must not grow compositor memory; the bar reconnects on close (step 11). |
| Malformed input | `invalid_json` / `invalid_request` / `unknown_request` / `unsupported_version` reply with the request's `id` when it could be read, and keep the connection open. Invalid UTF-8 is `invalid_json`. | One bad script line should not kill a long-lived session. |
| `LOCUS_SOCKET` | `spawn.rs` sets it on every child next to `WAYLAND_DISPLAY` (removed when there is no IPC socket). The compositor never calls `set_var`. | `std::env::set_var` is `unsafe` in edition 2024; children are the only consumers. |
| Compositor error | New `CompositorError::Ipc { path, source }`, code `ipc` (cannot create the directory, unsafe directory, address in use by a live Locus, bind failed). Per-connection I/O errors are logged, never fatal. | §13 style: startup failures are named and coded. |
| `locusctl` CLI | `clap` derive. `locusctl [--socket PATH] [--json] <cmd>`: `version`, `state`, `workspaces`, `windows`, `debug state` (pretty `StateSnapshot`, same as `state` but always pretty JSON for bug reports), `action <action>` with one kebab-case subcommand per `Action` (`focus-next`, `move-column left`, `set-layout grid`, `focus-workspace 3\|next\|prev`, `send-to-workspace 2 --follow`, `toggle-scratchpad term`, `spawn -- foot -e htop`, …) plus `action json '<Action JSON>'`, `subscribe <topic>...` (one compact JSON event per line, flushes per line, exits 0 when the server closes). Exit codes: `0` ok, `1` error (`error[code]: message` on stderr), `2` usage (clap). | §11's commands; typed subcommands catch typos before the socket, `action json` covers anything new. |
| `Action` ↔ CLI | `ActionCmd` enum in `locusctl` converted with an exhaustive `match` to `locus_core::Action`, plus a test that every `Action` variant has a CLI spelling. | A new action fails the build until `locusctl` can send it. |
| Output format | Default: human-readable for `version`, `workspaces`, `windows` (one line per item); JSON for `state`; `--json` makes every command print the raw `Message` line. | Humans read lists, scripts pass `--json`. |
| Dependencies | `clap` (derive, `std`, `help`, `usage`, `error-context`) in `[workspace.dependencies]`, used only by `locusctl`. `locus-ipc` keeps `core`, `serde`, `serde_json`, `thiserror`. `serde_json` gets `float_roundtrip` if the proptest needs it. | DAG check (`xtask deps`) already lists `ipc → core` and the pure-crate ban list; `serde_json` isn't on it. |

## Files created / modified

```
Cargo.toml                      clap in [workspace.dependencies]
crates/locus-ipc/
  Cargo.toml                    serde, serde_json, thiserror; dev: insta, proptest, tempfile
  src/lib.rs                    crate docs (wire format, subscribe-then-state pattern), PROTOCOL_VERSION, re-exports
  src/envelope.rs               Envelope<T>
  src/request.rs                Request, Topic
  src/message.rs                Message, Event (+ From<StateChange>, topic()), WindowInfo, WindowKind
  src/error.rs                  IpcError, ErrorCode, ClientError, CodecError
  src/codec.rs                  Codec trait, JsonLines, LineBuffer
  src/view.rs                   workspaces(&StateSnapshot), windows(&StateSnapshot)
  src/path.rs                   socket_path, resolve (flag / LOCUS_SOCKET / env)
  src/client.rs                 Client: connect, request, subscribe → event iterator
crates/locus-ipc/tests/
  schema.rs                     insta JSON snapshot per Request / Message / Event / ErrorCode variant
  codec.rs                      round-trip + LineBuffer split-read proptests
  view.rs                       workspaces()/windows() on representative snapshots
  client.rs                     Client against a std UnixListener thread with canned replies
crates/locus-compositor/
  Cargo.toml                    locus-ipc
  src/ipc_server.rs             listener + connection sources, request dispatch, fan-out, caps
  src/state.rs                  IpcServer in LocusState; ipc_request()
  src/effects.rs                Broadcast → ipc fan-out
  src/spawn.rs                  LOCUS_SOCKET
  src/lib.rs                    IpcSpec, ipc_socket(), test-support insert_ipc_client(UnixStream)
  src/error.rs                  CompositorError::Ipc (code `ipc`)
  tests/ipc.rs                  requests, actions, subscriptions, errors, caps over UnixStream::pair
  tests/ipc_socket.rs           real socket in a tempdir: dir mode, stale socket, live-owner refusal, cleanup
crates/locus/src/lib.rs         log the IPC socket path at startup
crates/locusctl/
  Cargo.toml                    clap, serde_json; dev: tempfile
  src/main.rs                   Cli, run → ExitCode
  src/action.rs                 ActionCmd → Action
  src/print.rs                  human / JSON output
  tests/cli.rs                  parse cases; binary against a fake server (CARGO_BIN_EXE_locusctl)
xtask/src/deps.rs               compositor → ipc edge (already in the table; verify)
```

Modified docs: `ARCHITECTURE.md` §9 (`ipc_server.rs`, `LOCUS_SOCKET`,
Broadcast no longer dropped), §11 (actual `Request`/`Message`/`Event`
shapes, topics, codes, backpressure, subscribe-then-state), §13 (`ipc`
code, `ClientError`), §14 (IPC tests); `implementation-plan.md`
(step 10 status).

---

## Phase A — Protocol crate

`Envelope`, `Request`, `Topic`, `Message`, `Event`, `WindowInfo`,
`IpcError`/`ErrorCode`, `Codec`/`JsonLines`, `LineBuffer`, `view`,
`path`. Tests: an `insta` JSON snapshot for every variant, each list
built through an exhaustive `match` so a new variant cannot skip its
snapshot; `ErrorCode`s distinct and `snake_case` (like `CoreError`);
`From<StateChange>` and `Event::topic()` cover every variant; nested
tags produce one `type` key per object; envelope with unknown fields
decodes; wrong `v` and unknown `type` decode to the right error;
proptest: `decode(encode(x)) == x` for `Envelope<Request>` and
`Envelope<Message>` (strategies for `Action`, `StateChange`,
`StateSnapshot` with finite geometry), and `LineBuffer` yields the same
lines for any split of the byte stream and rejects lines over the cap;
`socket_path` with plain and absolute `WAYLAND_DISPLAY`; `windows()`
for tiles, dialogs, an open and a hidden scratchpad, focus.

## Phase B — Client

`Client::connect(path)`, `Client::from_env(Option<&Path>)`,
`request(&Request) -> Result<Message, ClientError>` (assigns ids,
skips interleaved events into a queue), `subscribe(topics)` returning
an iterator of `Result<Event, ClientError>` that drains queued events
first. Tests against a scripted `UnixListener` thread: id echo,
interleaved events, remote error → `ClientError::Remote` with its code,
server close → `closed`, missing env → `socket_not_found`.

## Phase C — Server in the compositor

`ipc_server.rs`, `LocusState::ipc_request`, Broadcast fan-out,
`IpcSpec`, `CompositorError::Ipc`, `LOCUS_SOCKET`, test-support
`insert_ipc_client`. Tests (`tests/ipc.rs`, headless, client end driven
with non-blocking reads between `dispatch(0)` like the Wayland tests):
`version`; `state` equals `wm().snapshot()`; `action focus_next` moves
focus and replies `Ok`; `action quit` replies `Ok` then the compositor
stops; `subscribe [track]` receives `track_changed` after a key binding
and nothing for focus-only topics; `all` receives every broadcast of a
scenario in effect order; subscribe-then-state ordering; unsubscribe;
two subscribers both receive; `invalid_json`, `invalid_request`,
`unknown_request`, `unsupported_version` keep the connection; a
1 MiB + 1 line closes it with `request_too_large`; a subscriber that
never reads is dropped at the cap while the session continues; client
disconnect mid-write removes the connection; spawned child sees
`LOCUS_SOCKET`. `tests/ipc_socket.rs`: directory created `0700`; an
existing `0755` directory refused with code `ipc`; stale socket file
replaced; second compositor on the same name refused; file removed on
drop.

## Phase D — locusctl

`Cli`, `ActionCmd`, printing, exit codes. Tests: `Cli::command().debug_assert()`;
parse table for every `Action` variant (and the exhaustiveness test);
`action json` with valid and invalid JSON; binary runs against a fake
server thread for `state`, `action`, `subscribe` (stops on close), a
remote error (exit 1, `error[unsupported_version]` on stderr), and no
socket (exit 1, `error[socket_not_found]`).

## Phase E — Manual check and docs

Nested (`cargo xtask run-nested`): `locusctl version`, `locusctl
windows` with two clients, `locusctl subscribe all` in a host terminal
while switching workspaces, scrolling and toggling a scratchpad (one
line per change, nothing while idle), `locusctl action focus-workspace
2` and `locusctl action spawn -- foot` (child has `LOCUS_SOCKET`),
`socat - UNIX-CONNECT:$LOCUS_SOCKET` with a hand-typed request,
`locusctl action quit`. The step 9 visual checklist is still pending
and can run in the same session. ARCHITECTURE.md and
implementation-plan.md updates, deviations table, status with measured
test counts.

---

## Tests

- Pure first: everything in `locus-ipc` (schema snapshots, codec and
  framing proptests, views, path) runs without a session.
- Compositor IPC tests stay headless on `UnixStream::pair`; one file
  uses a real socket in a `tempfile` directory for the filesystem
  rules.
- `locusctl` is tested as a parser (clap) and as a binary against a fake
  server; no compositor needed.
- Only the nested session (phase E) exercises a real winit session.

## Definition of done

- `cargo xtask ci` green natively and `make ci` in the dev container;
  `cargo xtask deps` passes with no new edges beyond the table
  (`locus-ipc` still core + serde only, no I/O crates).
- Every `Request`, `Message`, `Event`, `Topic` and `ErrorCode` variant
  has a schema snapshot; every `ErrorCode` except `internal` is produced
  by a test.
- Every `StateChange` emitted by the existing `wm` scenarios reaches a
  subscribed IPC client in the compositor tests.
- No `unsafe`, no `set_var`, no tokio; one thread in the compositor.
- A never-reading subscriber cannot grow compositor memory past the cap
  (test), and an idle session with a subscriber writes nothing.
- `locusctl` can send every `Action` (exhaustiveness test).
- ARCHITECTURE.md §9, §11, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **`serde(flatten)` + internal tags:** flatten buffers through
  serde's `Content`, which can turn `u64` ids and floats into other
  number types and reject them; if the round-trip proptest fails, drop
  `flatten` and serialize `Envelope` by hand (write `v`/`id`, then the
  body's map entries).
- **Float round-trip:** `serde_json` without `float_roundtrip` may parse
  some `f64` one ulp off, failing equality on geometry; enable the
  feature or compare snapshots with a tolerance.
- **`WAYLAND_DISPLAY` naming in winit:** the Wayland socket name is only
  known after `ListeningSocket::bind_auto`; the IPC socket must be
  created after it, inside `Compositor::new`.
- **Calloop `Generic` on std sockets:** confirm Smithay 0.7's calloop
  re-export accepts `UnixListener`/`UnixStream` via `AsFd` without
  `unsafe`; otherwise wrap them in a newtype implementing `AsFd`.
- **Reentrancy:** an IPC `Action` handled inside a calloop callback runs
  effects that may close other IPC connections or `Exit`; queue IPC
  requests and process them after the source callback, like Wayland
  requests, if borrowing gets awkward.
- **Event volume during animations:** `track_changed` fires on scroll
  changes, not per frame (animations live in the compositor), so the
  stream stays small; verify with `subscribe all` while holding a
  resize key.
- **`Spawn` over IPC from a sandboxed client:** any process of the user
  can already run programs; note it in §11 rather than adding auth.
- **Schema churn from core:** `StateSnapshot`, `TrackSnapshot` and
  `Action` are serialized as-is; a field rename in `locus-core` changes
  the protocol. The schema snapshots catch it; bump
  `PROTOCOL_VERSION` when one moves.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `IpcSpec { None, Path }`; winit derives the path itself | `IpcSpec { None, Auto, Path }`; `Auto` (winit and the `locus` binary's headless backend) derives the path from the Wayland socket after it is bound; none, with a `warn!`, without a Wayland socket or `XDG_RUNTIME_DIR` | One rule for both real backends; `locus`'s headless session gets IPC too, so its end-to-end test covers the socket. |
| `windows()` from the snapshot as it is | `ScratchpadSnapshot` gained `app_id` and `title` (core + `wm`; `locus-core` snapshot `.snap` updated) | Otherwise `locusctl windows` could not name scratchpad windows. Additive field. |
| Schema fixtures built through exhaustive matches | `Request`, `Message` and `Event` expose `TYPES` and `type_name()`; in-crate tests match exhaustively and compare with `TYPES`, the external snapshot tests compare their fixtures with `TYPES` | The enums are `#[non_exhaustive]`, so tests outside the crate need a `_` arm; this keeps "a new variant cannot skip its snapshot". |
| Error classification inside the server | `locus_ipc::decode_request` → `Envelope<Request>` or `RejectedRequest { id, error }` (pure, tested); `CodecError::LineTooLong` added | Classification and id recovery are protocol rules, testable without a session. Precedence: `invalid_json`, `unsupported_version`, `unknown_request`, `invalid_request` (also missing `v`, non-integer `id`). |
| `Unsubscribe` reply unspecified | Replies `subscribed` with the remaining topics; `unsubscribe all` clears every topic | One reply type for both; scripts see the resulting set. |
| `no_output` "action needs an output" | Every action except `spawn` and `quit` when no output is connected | `wm` routes every other action through the focused output. |
| Connection lifecycle not specified for half-close | EOF stops reading; replies already queued are still written; a non-subscribed connection closes once drained, a subscribed one stays until a write fails; blank lines are ignored | `printf '…\n' \| socat - UNIX-CONNECT:…` half-closes before the reply arrives. |
| Sources write on readiness | Output is queued and written at the end of each loop turn; a `WRITE` source exists only while a socket is full; sources are registered on duplicated fds and removed at the end of the turn | Batches writes, keeps the sockets in `IpcServer` (callbacks name ids), and never removes a calloop source from inside its own dispatch. |
| Directory owner check via `MetadataExt` | Owner compared with `/proc/self`'s uid | `std` has no `getuid`, and `nix`/`rustix` stay out. |
| `crates/locus/src/lib.rs` logs the IPC path | Logged in `Compositor::run`'s `compositor running` line beside the Wayland socket | Same place as the existing socket log; `locus` needs no change. |
| `--json` prints "the raw `Message` line" | Prints the reply's `Message` as one JSON line (no envelope); `subscribe --json` prints `{"type":"event",…}` lines | The envelope is transport; `v`/`id` carry nothing a script needs. |
| Every `StateChange` reaches a subscriber in compositor tests | All but `urgent`: test-support `Compositor::broadcasts()` records `Broadcast` effects and the `all` stream must equal them; the scenario produces every other change | The compositor has no source of `Event::Urgent` until `xdg_activation` (step 14); `urgent` is covered by the protocol tests. |
| `wl_data_device_manager` in step 14 | Added now (`handlers/selection.rs`, Smithay's `DataDeviceState`; the data device focus follows keyboard focus; `globals_are_advertised` checks it) | Found during phase E: foot and Ghostty (GTK 4) refuse a compositor without it, so no real terminal could open and `spawn` checks were impossible. foot and Ghostty now map in Locus; wezterm is out of scope for manual testing. |
| `LOCUS_SOCKET` only | Children also lose the host's `DISPLAY` and `WAYLAND_SOCKET` (`spawn.rs` unit tests on the built command's environment) | Found during phase E: a GTK client that could not use Locus fell back to the host's Xwayland and opened on the host desktop. |
| Dependencies | `locusctl` also uses `serde` (printing); `locus-compositor` dev-depends on `serde_json`; clap without `color`/`suggestions`; `serde_json` `float_roundtrip` enabled | Round-trip proptests compare geometry exactly. No new crate edges (`xtask deps` green). |

## Status

Done, except the phase E nested-session checklist run by hand in a winit
window. An automated stand-in ran against a headless `locus` with real
foot clients: two `spawn`ed foot windows listed by `windows`, the
`subscribe all` stream (track, focus, title, layout, workspace events in
order), `quit` answered `ok`, the subscriber exited, and the socket file
was removed.

Natively: `cargo fmt --check`, clippy `-D warnings --workspace
--all-targets --all-features`, `cargo xtask deps` (no new edges;
`locus-ipc` depends on `core`, `serde`, `serde_json`, `thiserror` only)
and `cargo xtask template` are green; `cargo test --workspace` 450
passed, 0 failed with default, `--all-features` and
`--no-default-features` (doctests included). `cargo xtask ci` stops at its
nextest step here because `cargo-nextest` is not installed, and `cargo
deny` is not installed either, so the licence/ban check for `clap` was
not run; `make ci` in the dev container not run.

New tests (87): `locus-ipc` 41 — unit 8 (error codes distinct and
`snake_case` for `ErrorCode` and `ClientError`, path resolution order and
display file name, `TYPES` vs variants and serde tags for requests,
messages, events, topics), `schema.rs` 14 (wire-line snapshots of every
request, message, event, topic and error code; events mirror
`StateChange`; one `type` per object; unknown fields ignored; optional
id; twelve rejected lines classified with their id), `codec.rs` 6
(round-trip proptests for `Envelope<Request>` and `Envelope<Message>`,
`LineBuffer` under arbitrary splits and over the cap), `view.rs` 5
(tiles, dialogs through owner chains, open and hidden scratchpads,
focus), `client.rs` 8 (id matching, interleaved events queued, remote
error code, close → `closed`, garbage → `decode`, stream ends on close,
`connect`, explicit socket). `locus-compositor` 27 — `ipc.rs` 21
(version, `state` equals the snapshot, workspaces/windows, action replies
after its effects, quit replies then stops, per-topic filtering after a
key binding, `all` equals the recorded broadcasts, subscribe-then-state
ordering, unsubscribe, additive subscribe, two subscribers, six malformed
lines keep the connection, oversized line closes, `no_output`, stuck
subscriber dropped at the cap while the session continues, idle session
writes nothing, disconnects and mid-write disconnects removed,
`LOCUS_SOCKET` set and removed), `ipc_socket.rs` 6 (directory `0700`,
`0755` and file refused with `ipc`, stale socket replaced, live socket
refused, file removed on drop). `locusctl` 19 — unit 6 (clap
`debug_assert`, every `Action` spelled through the CLI, spawn forms,
`action json`, bad values, global flags), `tests/cli.rs` 13 (state,
`debug state`, action, `--json`, windows/workspaces lines, version,
subscribe until close, remote error exit 1, unexpected reply, no socket,
nothing listening, `--socket` over env, usage exit 2). `locus`'s headless
test now also asks the binary's IPC socket for its version.

Phase E (pending, run by hand): `cargo xtask run-nested`, then
`locusctl version`, `locusctl windows` with two clients, `locusctl
subscribe all` in a host terminal while switching workspaces, scrolling
and toggling a scratchpad (one line per change, nothing while idle;
hold a resize key to check event volume), `locusctl action
focus-workspace 2`, `locusctl action spawn -- foot` (child has
`LOCUS_SOCKET`), `socat - UNIX-CONNECT:$LOCUS_SOCKET` with a hand-typed
request, `locusctl action quit`. The step 9 visual checklist can run in
the same session.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.
