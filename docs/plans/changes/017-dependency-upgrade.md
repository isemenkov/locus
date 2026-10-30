# Change 017 Implementation Plan — Dependency upgrade after the first check

Change request: apply what the first `make deps-check` (change 016,
2026-10-30) found: move `zbus` to 6, which drops the unmaintained
`zvariant`, `zvariant_derive` and `zbus_names` (RUSTSEC-2026-0370,
-0371, -0372) that fail `cargo deny check` and so `make ci`; take every
other newer crate, toolchain, tool and action version that is ready.
Where the old design only existed to fit an old dependency, it is
replaced by what fits the new one best (the user's direction). Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) and
[workspace.md](../../architecture/workspace.md#dependency-check).

## Scope recap

- **zbus 5.19 → 6.2** in `locus-bar`, with the D-Bus thread redesigned
  around zbus 6's runtime (below).
- **resvg 0.48.1 → 0.49.0** (`locus-bar` tray SVG icons).
- **Every semver-compatible lock update** (`cargo update`, 39 found),
  and the declared minimums raised to what is locked where they lag:
  `serde_json` 1.0.154, `proptest` 1.12.0, `globset` 0.4.21, `rustix`
  1.1.6, `clap` 4.6.7.
- **Rust 1.99.0 → 1.99.1**: `rust-toolchain.toml` and the three
  `rust:` base images. `rust-version` stays `1.99` (a minimum; a patch
  release does not raise it).
- **Tools**: `cargo-nextest` 0.9.148 → 0.9.150, `cargo-binstall`
  v1.25.3 → v1.26.1 in the dev image.
- **Actions**: `actions/checkout` v5 → v7 in both workflows.

Out of scope:

- `libdisplay-info` C 0.3.0 → 0.4.0: the Rust bindings
  (`libdisplay-info`/`-sys` 0.3.0, newest) accept `>= 0.1.0, < 0.4.0`
  only. Waits for a bindings release.
- `generic-array` 0.14.9: held back by the crate that requires it, not
  by us.
- `smithay` 0.7.0 and `cosmic-text`/`fontdb` advisories already
  ignored in `deny.toml`: still the newest releases.

## Sources of truth

- The first `make deps-check` report, in change 016's Status.
- zbus "Upgrading to zbus 6.0" guide
  (<https://z-galaxy.github.io/zbus/upgrading-to-6.html>), docs.rs
  zbus 6.2.0 (root docs on runtimes, `connection::Builder`, features),
  zruntime 0.2 docs.
- resvg `CHANGELOG.md` 0.49.0; `libdisplay-info-sys` `Cargo.toml`
  (`system-deps` range); actions/checkout v6 and v7 release notes.
- `crates/locus-bar/src/providers/dbus/*.rs`,
  `crates/locus-bar/tests/dbus.rs`, `docs/architecture/bar.md` (D-Bus
  thread).

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| D-Bus thread runtime | The thread runs on **zruntime**, the runtime zbus 6 is built on: `zbus::block_on` drives the thread's future; `async-io` and the per-connection `executor.tick()` loop go | zbus 6 removed `internal_executor`, `Connection::executor()` and the async-io backend; its own runtime is the supported path. Running the thread inside `block_on` keeps all D-Bus work on that thread (zruntime's helper thread only runs a runtime nobody is blocking on), with one runtime instead of zbus's plus `async-io`'s reactor thread. |
| Local tasks | `async-executor`'s `LocalExecutor` stays if zruntime has no spawn for `!Send` tasks (the providers share `Rc<Ctx>`); otherwise it goes too. Checked first in Phase B | Removing `Rc` sharing to fit a `Send` spawner would be churn for no gain. |
| Timers (retry 30 s, tray 100 ms) | zruntime's timer if it is public API; `zruntime` then becomes a direct dependency (MIT, already in the tree through zbus) | Replaces `async_io::Timer` without a second reactor. If zruntime exposes no timer, `async-io` stays for timers only, recorded as a deviation. |
| zbus features | `default-features = false`, `["default-rt", "proxy", "service"]` | `default-rt` replaces `async-io`; `proxy` gives `fdo::DBusProxy`; `service` gives `#[interface]` (watcher, tests). No `tracing` feature: zbus's own logs stay off as today. |
| zbus 6 API moves | `zbus::zvariant::{Value, OwnedValue}` → `zbus::{Variant, OwnedVariant}`; `ObjectPath`/`OwnedObjectPath` from the root; `Builder::address(..)` without `?`; `match_rule::Builder::build()?`; bitflags constants for `RequestNameFlags`; `Error` matches get a wildcard arm | Guide's path table; no use of the deprecated `zbus::zvariant` alias module, so no warnings carried to 7.0. |
| resvg | Plain bump | 0.49 keeps `tiny-skia` 0.12 and MSRV 1.85; its new enum variants are not matched in our code. |
| Compatible updates | `cargo update` whole lock; raise declared minimums to the locked version for the five entries above | One `make deps-check` afterwards shows the workspace current. |
| Rust 1.99.1 | toolchain and base images; `rust-version` unchanged | Patch release; the template README's "Rust 1.99 or newer" stays true. |
| actions/checkout v7 | Bump | v6 moves persisted credentials to `$RUNNER_TEMP`, v7 refuses fork PR code under `pull_request_target`/`workflow_run`; we use neither and run no git command from a container action. |
| New dependencies | `zruntime` direct (if the timer decision holds); `endi`, `winnow`, `zbus_utils`, `zruntime` transitively from zbus 6; `zvariant*`, `zbus_names`, `async-io` (if unused) leave | Each checked by `cargo deny` (licences, bans: `tokio` stays banned and zbus 6 does not pull it without its `tokio` feature). Recorded in `bar.md`. |
| Version | Patch `0.5.3`, untagged (`0.5.4` if 015 lands first; next free patch either way) | Dependency bumps and an internal redesign; no config API, CLI, IPC or behaviour change. |

## Files created / modified

- `Cargo.toml`: `zbus`, `resvg`, raised minimums, `zruntime` (maybe),
  `async-io` (removed if unused), version. `Cargo.lock`.
- `crates/locus-bar/Cargo.toml`: `dbus` feature dependencies.
- `crates/locus-bar/src/providers/dbus/{mod,menu,network,tray,mpris,bluetooth,icons}.rs`.
- `crates/locus-bar/tests/dbus.rs`: zbus 6 API in the fake services.
- `rust-toolchain.toml`, `docker/dev/Dockerfile`,
  `.github/workflows/{ci,release}.yml`.
- `docs/architecture/bar.md` (D-Bus thread), `workspace.md`
  (`Last checked`), `docs/roadmap.md`, `CHANGELOG.md`.

## Phase A — Compatible updates and resvg

`cargo update`; raise the five minimums; `resvg` 0.49.0. `make ci`
except `deny`, which still fails on the zbus advisories until Phase B.

## Phase B — zbus 6 and the D-Bus thread

1. Read zruntime 0.2's API in the registry source: local spawn, timer,
   `block_on` re-export through zbus; settle the two open decisions
   above and record the result.
2. Bump `zbus`, set features, apply the API moves in every provider and
   in `tests/dbus.rs`.
3. Replace `connect`'s builder-without-executor and ticker task with a
   plain `Builder::address(..).build().await`; `Bus` keeps only the
   connection. Thread body runs under `zbus::block_on`. Timers moved.
4. `cargo tree -i zvariant`, `-i zbus_names`, `-i async-io` show them
   gone (or `async-io` justified); `cargo deny check` green.

## Phase C — Toolchain, tools, actions

Rust 1.99.1 in `rust-toolchain.toml` and the base images;
`cargo-nextest@0.9.150`, `cargo-binstall` v1.26.1; `actions/checkout@v7`.
`make docker-build`, then `make ci`.

## Phase D — Docs and re-check

`bar.md` D-Bus thread paragraph rewritten for zruntime (threads, timers,
dependencies and why). `make deps-check`: only the out-of-scope items
remain; set `Last checked`. Version, changelog, roadmap row.

## Tests

- Existing `tests/dbus.rs` against a private `dbus-daemon` (network,
  Bluetooth, MPRIS, tray watcher and items, `dbusmenu`) passes on zbus
  6 unchanged in what it asserts; only API spelling changes.
- The retry path (bus unreachable → hidden, retried after `RETRY`) and
  the tray 100 ms delay keep their tests with the new timer.
- New test: the D-Bus thread does its work without spawning a zbus or
  zruntime helper thread (thread names under `/proc/self/task` before
  and after connecting), so the "one thread" property is checked, not
  just documented.
- Tray icon SVG snapshots unchanged under resvg 0.49 (or reviewed and
  accepted if pixels move).
- `make ci` green, including `cargo deny check`.

## Definition of done

- `make ci` green; `make deps-check` shows no advisories and only
  `libdisplay-info` 0.4.0 and `generic-array` as newer.
- `Cargo.toml` at the next patch; `CHANGELOG.md` `## [x.y.z] - <date>
  (untagged)`, `### Changed` (zbus 6 and the D-Bus thread on its
  runtime, resvg 0.49, Rust 1.99.1, tool and action versions) and
  `### Security` (unmaintained `zvariant`, `zvariant_derive`,
  `zbus_names` gone).
- `bar.md` describes the new D-Bus thread; `workspace.md` date set;
  roadmap row `done`.
- Manual: `make stage`, `sudo make install`, a Locus session on
  another TTY: the bar shows network, MPRIS and tray as before.

## Open risks to watch during implementation

- zruntime's budget: an executor that polls immediately after a yield
  spins once the 128-operation budget is spent (zruntime docs). Running
  under `zbus::block_on` avoids it; a `LocalExecutor` nested inside it
  must not busy-loop — the thread-count test plus a CPU check while
  idle catch it.
- `Body::deserialize` and header validation are stricter in 6.2
  (non-object-path paths rejected, nesting limits): a misbehaving real
  tray item may now be dropped where 5.19 read it. Log at debug, do not
  hide the whole tray.
- `MessageStream` now ends when its connection closes: the watch loops
  must treat stream end as a disconnect and go to the retry path, not
  spin.
- A D-Bus error reply with an `fdo` name now arrives as `Error::FDO`,
  not `MethodError`: check every match on error variants.
- `cargo deny` duplicate warnings may grow (`winnow`, `rustix`
  versions); warnings only, but listed in the Status.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Phase B.1 open decisions | `LocalExecutor` stays; zruntime timer (`SharedRuntime::current()?.sleep`) used, `async-io` removed; `zruntime` direct with `default-features = false, ["runtime", "helper"]` | `spawn_local` needs a `LocalRuntime`, whose `block_on` would leave the thread's shared runtime (the one zbus builds connections on) to the `zruntime` helper thread. `sleep` is public API. |
| `Bus` keeps only the connection | `Bus` removed; `connect` returns the `Connection` | A struct around one field is noise. |
| zbus API moves as listed | Also: `match_rule::Builder` and `connection::Builder` steps (`sender`, `interface`, `name`, `serve_at`, …) no longer return `Result`, the error comes from `build()`; `MessageStream::for_match_rule` takes `Option<NonZeroUsize>` (`NonZeroUsize::new(n)`) | Not in the guide's path table; found by the compiler. |
| zbus features `default-rt`, `proxy`, `service` | Plus a dev-dependency `zbus` with `object-manager` | The fake BlueZ in `tests/dbus.rs` serves `fdo::ObjectManager`, which is behind that feature in 6; the bar itself does not need it. |
| Services dropped after `block_on` | Dropped inside it | Connections then close on the runtime that runs them instead of handing that to the helper thread. |

## Status

Done 2026-10-30, `0.5.3` (untagged). `make ci` green: 930 tests,
including `the_dbus_thread_runs_its_buses_alone`; `cargo deny check`
reports advisories, bans, licences and sources ok. `make deps-check`:
no advisories, no lock updates, `generic-array` held, `libdisplay-info`
0.4.0 the only newer pin.

- `cargo deny` duplicate warnings (18 crates): `calloop`,
  `calloop-wayland-source`, `font-types`, `getrandom`, `linux-raw-sys`,
  `miniz_oxide`, `nom`, `rand_core`, `read-fonts`, `roxmltree`,
  `rustix`, `shlex`, `skrifa`, `smithay-client-toolkit`, `smol_str`,
  `syn`, `thiserror`, `thiserror-impl`. Warnings only.
- nextest marks `locus-bar::session
  scripts_and_ipc_text_redraw_the_bar_and_click_commands_spawn` leaky
  (cause not investigated); it passes and touches no D-Bus code.
- Manual check on a TTY session (network, MPRIS, tray) pending.

| Deferred | Why | Where it would go |
|---|---|---|
| `libdisplay-info` C 0.4.0 | Rust bindings accept `< 0.4.0` only | Dockerfile `--branch`, once `libdisplay-info-sys` supports it |
