# IPC (`locus-ipc` + `locusctl`)

```
locus-ipc/src/
  envelope.rs   Envelope<T> { v, id, #[serde(flatten)] body }
  request.rs    Request, Topic
  message.rs    Message, Event (From<StateChange>, topic()), WindowInfo, WindowKind
  error.rs      ErrorCode, IpcError, ClientError, CodecError
  codec.rs      Codec trait, JsonLines, LineBuffer, decode_request (error classification)
  view.rs       workspaces(&StateSnapshot), windows(&StateSnapshot)
  path.rs       socket_path, resolve (flag / LOCUS_SOCKET / XDG_RUNTIME_DIR + WAYLAND_DISPLAY)
  client.rs     blocking Client: request (ids, queued events), subscribe → Events iterator
```

```rust
pub const PROTOCOL_VERSION: u32 = 1;

#[serde(tag = "type", rename_all = "snake_case")] #[non_exhaustive]
pub enum Request { Version, State, Workspaces, Windows, Action { action: Action },
                   Subscribe { topics: Vec<Topic> }, Unsubscribe { topics: Vec<Topic> },
                   SetBarText { name: String, text: Option<String> }, BarTexts,
                   FrameStats { reset: bool }, LogFilter { filter: Option<String> } }

#[serde(tag = "type", rename_all = "snake_case")] #[non_exhaustive]
pub enum Message { Version { protocol: u32, compositor: String },
                   State { state: StateSnapshot, xwayland: Option<XwaylandStatus>,
                           keyboard: Option<KeyboardLayout>, toplevels: Vec<ToplevelStatus>,
                           locked: bool },
                   Workspaces { workspaces: Vec<WorkspaceSnapshot> }, Windows { windows: Vec<WindowInfo> },
                   Ok, Subscribed { topics: Vec<Topic> }, Error(IpcError), Event { event: Event },
                   BarTexts { texts: BTreeMap<String, String> },
                   FrameStats { outputs: Vec<OutputFrameStats> }, LogFilter { filter: String } }

// Mirrors StateChange variant for variant (From<StateChange> is an exhaustive
// match), plus BarTextChanged, KeyboardLayoutChanged and LockChanged, which
// are no window-management state.
pub enum Event { WorkspaceFocused, LayoutChanged, FocusChanged, TitleChanged, TrackChanged,
                 ScratchpadChanged, Urgent, OutputsChanged, BarTextChanged { name, text },
                 KeyboardLayoutChanged { layout: KeyboardLayout }, LockChanged { locked: bool } }
pub enum Topic { Workspace, Layout, Focus, Title, Track, Scratchpad, Urgent, Outputs, BarText,
                 Keyboard, Lock, All }
pub struct KeyboardLayout { pub index: u32, pub short: String, pub name: String }

pub struct Envelope<T> { pub v: u32, pub id: Option<u64>, #[serde(flatten)] pub body: T }
pub struct IpcError { pub code: ErrorCode, pub message: String }   // "{code}: {message}"
```

- **Wire.** One compact JSON object per `\n`-terminated UTF-8 line, at most
  1 MiB. `{"v":1,"id":7,"type":"action","action":{"type":"focus_next"}}` →
  `{"v":1,"id":7,"type":"ok"}`. Variants carrying a tagged core type use a
  named field, so every object has one `type`. A reply echoes its
  request's `id`; events carry `id: null`. Easy to debug with `socat`.
  The codec sits behind a `Codec` trait (`JsonLines` today); framing is
  the codec-independent `LineBuffer`.
- **Versioning.** Every request carries `v == PROTOCOL_VERSION`, else
  `unsupported_version` naming both. Unknown fields are ignored both
  ways, so additive fields need no bump; an unknown `type` is
  `unknown_request`, so clients feature-detect. `Request`, `Message` and
  `Event` expose `TYPES` and `type_name()`; in-crate tests tie them to the
  variants with exhaustive matches.
- **`ErrorCode`** (stable, `snake_case`): `invalid_json` (not JSON, not
  UTF-8, not an object), `invalid_request` (no `v`, bad `id`, known `type`
  with wrong fields), `unknown_request`, `unsupported_version`,
  `request_too_large` (connection closed after the reply), `no_output`
  (action needs an output and none is connected), `locked` (the session
  is locked; only `power_outputs` runs), `internal` (the lock screen
  could not be started).
  `decode_request` classifies a line in that precedence and returns the
  `id` when it could be read; malformed lines keep the connection open,
  blank lines are ignored. Scripts match codes, never message text.
- **Queries.** `state` is `locus_core::StateSnapshot` (outputs with area
  and active workspace, workspaces with urgency, overlays with their
  owner, scratchpads with status and their window's app id and title,
  focused output and window); `workspaces` is its workspace list;
  `windows` flattens it into `WindowInfo { id, app_id, title, kind:
  tile|dialog|scratchpad, output, workspace, focused }`: tiles in
  workspace and column order, dialogs (placed through their owner chain),
  then scratchpad windows. Per-window urgency is not in the snapshot.
  The `state` reply also carries `xwayland: {display, running,
  client_windows} | null` (step 15; absent parses as `null`), which
  `locusctl debug state` prints beside the snapshot and `locusctl state`
  leaves out, and `toplevels` (change 042; absent parses as empty):
  every `xdg_toplevel` as `ToplevelStatus { window, app_id, title, pid,
  status: unannounced|pending|mapped, configured, buffer }`, placed ones
  by window id first ([diagnostics](diagnostics.md#debugging-a-client)).
- **Log filter** (change 042). `log_filter {filter}` replaces the
  compositor's log filter (`RUST_LOG` syntax) until it exits; `filter`
  null or absent only reads. The reply is `log_filter {filter}`, the
  filter in effect; an invalid one is `invalid_request` with the
  parser's message and leaves the filter. Additive: no
  `PROTOCOL_VERSION` bump.
- **Subscriptions.** `subscribe` adds topics (idempotent), `unsubscribe`
  removes them (`all` clears); both reply `subscribed` with the
  connection's set. Connections stay request-capable: replies and events
  interleave in order. Nothing is sent on subscribe; send `subscribe`
  then `state` on one connection: the reply reflects every earlier change
  and every later event is newer. An idle session sends nothing.
- **Bar texts** (step 12). `set_bar_text {name, text}` stores the text
  the bar's `ipc_text` widgets named `name` show (`text: null` or absent
  clears) and replies `ok`; `bar_texts` replies `bar_texts {texts}`.
  Names are `[a-z0-9_-]{1,64}`, texts at most 1 KiB, at most 64 set at
  once; a violation is `invalid_request` naming the rule
  (`check_bar_text`). The map lives in `ipc_server.rs`, outside `wm` and
  its snapshot, and outlives connections, so a restarted bar gets the
  values back; only a real change broadcasts `bar_text_changed` (topic
  `bar_text`). Additive: no `PROTOCOL_VERSION` bump.
- **Keyboard layout** (change 011). The compositor keeps the active xkb
  layout outside `wm`: `index` in the keymap, `short` (that entry of the
  configured `keyboard.layout`, else `name`) and xkb's `name`. `state`
  carries it as `keyboard`; a change, from an xkb group-switch option or
  the `next_keyboard_layout` / `prev_keyboard_layout` actions, sends
  `keyboard_layout_changed` (topic `keyboard`). Additive: no
  `PROTOCOL_VERSION` bump.
- **Session lock** (change 061). `state` carries `locked` (a screen
  locker holds the session; `false` when an older compositor leaves it
  out). `lock_changed {locked}` (topic `lock`) is sent with `true` once
  every powered output shows the lock, a moment after `state.locked`
  turned true (change 072), and with `false` on the unlock. `locus-secrets` follows it to
  lock its keyrings. Additive: no `PROTOCOL_VERSION` bump.
- **Frame statistics** (step 16). `frame_stats {reset}` replies
  `frame_stats {outputs}`: per output in connection order its name,
  `frames` (at most 600), and `cpu_us` (wall time), its parts `build_us`
  and `render_us`, `busy_us` (thread CPU time), `damage` (share of the
  output, `null` when the backend does not report it) and `elements` as
  `{p50, p95, p99, max}` (nearest rank); `reset: true` empties the record
  after answering. For diagnosis (`locusctl debug frames`), additive. The
  parts and `busy_us` (change 066) read as `None` from an older
  compositor: no `PROTOCOL_VERSION` bump. What they mean:
  [compositor](compositor.md).
- **Socket.** `$XDG_RUNTIME_DIR/locus/$WAYLAND_DISPLAY.sock` (a display
  given as a path contributes its file name), directory `0700` and owned
  by the user, exported as `LOCUS_SOCKET`. Not `/tmp`, so other users
  cannot connect; any process of the user can, including `spawn`, which
  grants nothing the user lacks. No further authentication.
- **Backpressure.** 4 MiB unwritten per connection, then it is dropped
  (no `lagged` message); the bar reconnects on close (step 11).
- **Client.** `Client::from_env(flag)` resolves flag, `LOCUS_SOCKET`, then
  `socket_path`. `ClientError::code()`: `socket_not_found`, `connect`,
  `io`, `decode`, `closed`, or the remote `ErrorCode`.
- **Schema stability is tested:** `insta` snapshots of every
  `Request`/`Message`/`Event` line, `Topic` and `ErrorCode`; a diff in
  review means a protocol change, so `PROTOCOL_VERSION` is bumped
  deliberately when a field is renamed or removed (including in
  `locus-core`'s `Action` and snapshots, which are serialized as-is).
- **Locking** (change 072). The `lock` action starts the lock screen and
  replies `ok` before anything is locked; it is refused with `locked`
  only once every output shows the lock. So `locusctl lock` subscribes to
  `lock`, sends the action, and returns on `locked` or on the event;
  after 5 s it fails with `not_locked`. `Client::event_within` is the
  wait with a deadline.
- **`locusctl`** (`clap` derive): `locusctl [--socket PATH] [--json]
  <version|state|workspaces|windows|debug state|debug frames [--reset]|debug log [FILTER]|action …|lock|subscribe
  TOPIC…|bar-text NAME [TEXT…]|bar-texts>`. `bar-text mode resize` sets
  `mode` (words joined by spaces), `bar-text mode` clears it,
  `bar-texts` prints `NAME TEXT` per line. `action` has one kebab-case subcommand per `Action`
  (`focus-next`, `focus-window 3`, `move-column left`, `resize-column -10%`,
  `set-column-width 800px`, `focus-workspace 3|next|prev|last`,
  `send-to-workspace 2 --follow`, `focus-output DP-1|left`,
  `toggle-scratchpad term`, `run-preset claude`, `scale-output +0.25 --output DP-1`, `spawn -- foot -e htop`,
  …) converted by an
  exhaustive `match`, plus `action json '<Action>'`; a test spells every
  `Action` through the CLI. `version`, `workspaces`, `windows` print one
  human line per item, `state` one JSON line, `debug state` pretty JSON,
  `debug frames` a `NAME: N frames` line per output and its frame time
  with its parts (µs; a part the compositor did not send has no line),
  damaged share (%) and layer count as p50/p95/p99/max,
  `debug log` the filter in effect,
  `subscribe` one event per line until the server closes; `--json`
  prints each reply's message. Exit 0 ok, 1 `error[code]: message`, 2
  usage.
