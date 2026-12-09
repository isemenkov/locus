# Change 063 Implementation Plan — Answer KDE decoration requests with the mode asked

Change request: Gramdy (a Tauri app: GTK3 + WebKitGTK 4.1, AppImage)
blinks on workspace 7. Listed in
[roadmap.md](../../roadmap.md#change-requests).

## Findings this plan starts from

Session of 2026-12-09, Intel HD 530 (i915), DP-2 1920x1080@60.

- At idle, `my-locus` used about 50 % CPU and `gramdy-desktop` about
  40 % (`top`, 2 s sample).
- A second Gramdy run with `WAYLAND_DEBUG=1` for 10 s logged 263 010
  lines: 130 209 `org_kde_kwin_server_decoration.request_mode(1)`
  (Client) and 130 208 `mode(2)` (Server), strictly alternating, about
  13 000 round trips a second from the window's first commit until exit.
  The same 10 s had only 102 `wl_surface.commit`s.
- GTK3 binds `org_kde_kwin_server_decoration_manager` and never
  `zxdg_decoration_manager_v1`. Its window draws client-side
  decorations (window geometry `26, 23` inside the buffer: shadow
  margins) and asks for `Client` mode. GTK3 answers a `mode` event that
  differs from what it asked by asking again.
- `handlers/decoration.rs` answers every KDE `request_mode` with
  `mode(Server)`, whatever was asked. So each GTK3 toplevel that asks for
  `Client` loops for as long as it lives. The client's main loop and
  Locus's both spin, so frames arrive late and unevenly: the blinking.
- Forcing `Server` gains nothing for GTK3: it keeps drawing its own
  decorations anyway, since it never uses xdg-decoration.
- KWin and wlroots (`wlr_server_decoration`) send back the mode the
  client asked for; Smithay's default `KdeDecorationHandler::request_mode`
  does the same. Locus overrides it.

## Scope recap

- KDE decoration: answer `request_mode` with the mode the client asked
  for. The manager's `default_mode` stays `Server`, so clients that
  follow the default (Qt) still leave decorations to Locus.
- xdg-decoration: unchanged (server side always). That protocol has no
  such loop, since a client must accept the mode it is configured with.
- Docs: the "server side always" lines in `compositor.md` say which
  protocol forces it.

Out of scope:

- Telling GTK3 CSD windows they are tiled (`xdg_toplevel` `tiled_*`
  states) so they drop shadows and rounded corners. This is a separate
  look change, deferred.
- The `locus-secrets` `GetSecret` reply signature, found in the same
  Gramdy log (see the deferral table).

## Sources of truth

- `crates/locus-compositor/src/handlers/decoration.rs`,
  `crates/locus-compositor/tests/decoration.rs`.
- `org_kde_kwin_server_decoration` protocol (wayland-protocols-misc
  `server-decoration.xml`): `request_mode` asks, `mode` tells the client
  the mode in effect.
- The `WAYLAND_DEBUG` log above (session scratchpad, not kept).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| KDE `request_mode` answer | Send `mode(<requested>)`; an unknown enum value is answered with `Server` | Ends the loop at its cause. Matches KWin, wlroots and Smithay's default |
| Implementation | Drop the `request_mode` override and keep Smithay's default, if that default echoes and handles an invalid value without killing the client; otherwise a three-line echo in our handler | Less code of our own |
| KDE `default_mode` | Stays `Server` | Qt and other clients that follow the default keep using server-side decorations |
| xdg-decoration | Unchanged: always `ServerSide` | Clients must follow the configured mode, so there is no loop. The borders-as-decoration design stays for every client that uses it |
| Doc decision "server side always" (`compositor.md`) | Reword: xdg always server side; KDE server by default, the client's request honoured | Changes a documented design, so it needs maintainer approval through this plan |
| Version bump | Patch, `0.7.0` → `0.7.1`, untagged | Bug fix; no API, IPC or config change |

## Files created / modified

- `crates/locus-compositor/src/handlers/decoration.rs` (module doc and
  KDE handler).
- `crates/locus-compositor/tests/decoration.rs`.
- `docs/architecture/compositor.md` (handler list line and "Window
  protocols").
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`.

## Phase A — Echo the requested mode

Make the handler change and update the module doc.

## Phase B — Tests and docs

- `kde_manager_defaults_to_server`: keep the default check. A
  `request_mode(Client)` gets `mode(Client)`, and `request_mode(Server)`
  gets `mode(Server)`.
- New `kde_request_loop_settles`: a client that re-requests `Client`
  whenever it gets any other mode (as GTK3 does) gets exactly one `mode`
  event after a few roundtrips.
- Update `compositor.md`, `CHANGELOG.md` (Fixed) and the roadmap row.

## Tests

- In the container: `cargo test -p locus-compositor --test decoration`,
  then `cargo test -p locus-compositor`, then
  `cargo clippy -p locus-compositor --all-targets`.
- Full check left to CI.
- Hand check by the maintainer on a TTY with Gramdy on workspace 7: no
  blinking, and `my-locus` near idle CPU. Optionally,
  `WAYLAND_DEBUG=1 ./Gramdy_*.AppImage 2>&1 | grep -c request_mode`
  gives 1.

## Definition of done

- A GTK3 toplevel that asks for `Client` gets one `mode(Client)` and no
  loop (test and hand check).
- The xdg-decoration tests are unchanged and pass.
- `Cargo.toml` at `0.7.1`; `CHANGELOG.md` has `## [0.7.1] - <date>
  (untagged)` with a Fixed entry.
- `compositor.md` and the roadmap row updated.

## Open risks to watch during implementation

- Smithay's default handler might send `mode` without checking
  `WEnum::Unknown`. If so, keep our own handler.
- Another GTK3 app in this session may have been looping too (Locus's
  50 % CPU may not all be Gramdy's). The fix covers every such app.
  Check by hand whether other GTK3 apps on Locus look different now
  (they already drew their own decorations, so they should not).

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| An unknown KDE mode value is answered with `Server` | Smithay 0.7.0's default handler sends nothing for an unknown value (no protocol error); the decoration keeps the advertised default, `Server` | The implementation decision chose Smithay's default when it echoes and does not kill the client on an invalid value; both hold, so no handler code of our own |

## Status

Implemented 2026-12-09 as 0.7.1 (untagged): Locus's KDE `request_mode` override removed, Smithay's default echoes the mode asked. `locus-compositor` tests and clippy pass in the container; full check left to CI. Hand check on a TTY with Gramdy pending.

| Deferred | Why | Where it would go |
|---|---|---|
| `tiled_*` states for tiled toplevels (GTK3/GTK4 CSD drop shadows and corners) | Look change, separate from the loop | A follow-up compositor change |
| `locus-secrets` `Item.GetSecret` reply goes on the wire as `oayays` instead of `(oayays)`: zbus serialises a struct return value as the message body itself, so its fields become separate arguments. Gramdy's keyring client fails with "D-Bus argument type mismatch at position 0: expected Struct, found Path" and starts signed out. The zbus tests decode the reply the same way, so they pass | Separate crate and bug | Its own fix change: return `(WireSecret,)`, and add a test that checks the reply's body signature |
