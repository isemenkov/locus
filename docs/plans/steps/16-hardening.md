# Step 16 Implementation Plan — Hardening

Detailed plan for the last step of
[roadmap.md](../../roadmap.md): make a session
reproducible when it goes wrong, measured, robust against its own
children and against clients, installable as a login session, and
released as the `v0.1.0` tag the template crate already names. Builds on
[step 15](15-xwayland.md). Background:
[README.md](../../architecture/README.md) sections 6 ("effects, not calls": a
recorded `Vec<Event>` reproduces any bug), 8 (template crate, git
dependency on a tag), 9 (one thread, client misbehaviour is never a
crash, `catch_unwind` never), 10 (damage), 12 (bar crash isolation), 13
(errors, `debug_assert!` and degrade in release) and 14 (recorded event
logs as wm regression tests).

## Scope recap

Steps 0–15 built every feature the product scope asks for; five of them
end with a manual checklist still open (steps 9–15). Step 16 adds no
user-facing feature. It adds:

- **Event log**: an opt-in recorder in the compositor writing every
  `wm::Event` with its clock time, a header that rebuilds the same
  `State`, and periodic snapshot checkpoints; a replayer that runs a log
  against `locus-wm` alone and fails on the first diverging checkpoint or
  broken invariant; a `tests/logs/` regression suite.
- **Performance pass**: benchmarks for the pure hot paths (rule
  resolution with a large rule set, `arrange`, `wm::handle`, `Planner`),
  frame-time and damage statistics from the running compositor, and
  headless tests that pin "idle renders nothing" and "a move damages old
  ∪ new only".
- **Crash isolation**: tests that kill, stop and flood Locus's children
  (bar, satellite, IPC subscribers, spawned processes) and clients that
  break protocol, vanish mid-operation or stop reading; anything that
  blocks the loop or panics is fixed.
- **Packaging**: a Wayland session entry, a `locus-session` launcher,
  the portals file and an `xtask install` that puts them and the three
  binaries under a prefix.
- **Release**: `CHANGELOG.md`, a `release-check` in `xtask`, a tag
  workflow that builds and attaches binaries, and the `v0.1.0` tag that
  makes the template's git dependency resolve. The open manual
  checklists of steps 9–15 are run once, together, before tagging.

Out of scope: event log minimisation (shrinking a log to the shortest
failing prefix), a crash reporter or upload of any kind, recording
client-side input (keys, pointer positions) or surface contents,
continuous performance tracking in CI, fuzzing the Wayland protocol
layer with a coverage-guided fuzzer, distro packages (PKGBUILD, deb,
rpm), crates.io publishing (`publish = false` stays), man pages, shell
completions for `locusctl`, a systemd-managed session (uwsm-style
units). The deferred list in ARCHITECTURE §16 is untouched.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| What a log records | `wm::Event`s only, exactly what `LocusState::handle` passes to `wm.handle`, with the clock time. Not Wayland requests, not keys. | The wm is the pure, replayable part (§6); a compositor bug that never reaches an `Event` is not reproducible this way, and that is accepted. Keys arrive as `Event::Action`, so a key binding bug is still covered. |
| Log format | Newline JSON, one object per line. Line 1: `{"v":1,"type":"header","locus":"0.1.0","wm":WmConfig,"rules":[Rule]}`. Then `{"type":"event","t_ms":u64,"event":Event}` per event, and `{"type":"checkpoint","n":u64,"snapshot":StateSnapshot}` after every 100th event and at clean exit. `t_ms` is the time since the recorder started, from the compositor's `Clock`. | Everything is already `Serialize + Deserialize` (`Event`, `WmConfig`, `Rule`, `StateSnapshot`). JSON lines survive a crash (each line flushed), are greppable and diffable, and match the IPC wire format. Checkpoints turn "replay ran" into "replay ran *the same*". |
| Where the format lives | New module `locus-wm/src/log.rs`: `LogLine` enum, `Recorder<W: Write>` (`header`, `event`, `checkpoint`, `finish`), `replay(reader) -> Result<Replay, ReplayError>`. `ReplayError` codes: `log_version`, `log_parse` (line number), `log_rules` (rules no longer compile), `diverged` (checkpoint `n`, both snapshots), `invariant`. | `locus-wm` already owns `Event`, `State`, `WmConfig`, the snapshot and `check_invariants`; it depends on `locus-rules` and `serde_json` is a workspace dependency. No new crate, no DAG edge. |
| Turning recording on | `LOCUS_RECORD=<path>` read once by `locus::run` (the composition root, like `LOCUS_BACKEND`), passed as `Compositor::record(File)`. The file is created `0600`, truncated. Write failure → `warn!` once and recording stops; the session continues. No IPC to start it mid-session. | A log only replays from an empty `State`, so it must start with the session. Env var keeps `locus-compositor` free of path policy. A full disk must not end a session. |
| Cost | `BufWriter`, one `write` + `flush` per event (events are rare: maps, actions, output changes, ticks only while animating). Checkpoints serialize a snapshot every 100 events. Off by default: one `Option` check per event. | Flush per line is what makes the log useful after a crash or `SIGKILL`; measured in phase B on a recorded session, not assumed. |
| Privacy | The log contains window titles and app ids. `locus::run` logs `warn!("recording wm events to {path}; the log contains window titles")` at start. Replayer has `--redact` (titles → `title-N`, stable per window) for logs attached to bug reports. | Titles are user data; a bug report must be shareable without them. Rules matching on titles may then replay differently, which the checkpoint reports instead of hiding. |
| Replay entry points | `cargo xtask replay <log> [--redact <out>]` (prints events applied, checkpoint results, first divergence as a snapshot diff), and `crates/locus-wm/tests/replay.rs` replaying every `tests/logs/*.jsonl` with `check_invariants` after each event and an `insta` snapshot of the final `StateSnapshot` plus effect counts per kind. | A bug report becomes a regression test by copying its (redacted) log into `tests/logs/`. `xtask` is the tool for humans, the test for CI. |
| Seed logs | Phase A records three logs with the headless compositor in tests (window churn on one output; two outputs with hotplug, scratchpads and dialogs; layout switching under animation) and checks them in. | The suite is not empty on day one, and the logs are produced by the real recorder, not hand-written. |
| Benchmarks | `divan` (one dev-dependency, MIT/Apache, no plotting deps), `benches/` in `locus-rules` (resolve with 10/100/1000 rules, half app-id-indexed, half title regexes; prefilter vs. full scan), `locus-layout` (`arrange` Scroll/Stack/Grid at 1/10/100/500 windows), `locus-wm` (`handle` throughput over the seed logs), `locus-render` (`Planner::build` with 10/100 windows and a dialog). `cargo xtask bench` runs them; not in `ci`. | Benchmarks need repeatable inputs, which the pure crates have. `divan` is lighter than `criterion` (no `plotters`, `rayon`); `deny.toml` checked in phase B. Timing in CI is noise. |
| Budgets | Written down, checked by hand on the reference machine: `resolve` < 5 µs at 1000 rules for a window whose app id has no rule; `arrange` < 50 µs at 500 windows; `wm::handle` < 20 µs median over the seed logs; frame CPU time (plan + element build, not GPU) < 1 ms p99 at 20 windows. Missed → profile and fix in phase B, or record the actual in the deviations table. | Numbers make "performance pass" finishable. The frame budget is CPU-side because GPU time is per-machine. |
| Frame statistics | `LocusState` keeps per output a ring of the last 600 frames: CPU time from frame start to submit, damaged area / output area, element count. `locusctl debug frames` (new IPC request `frame_stats`, `debug` only) prints p50/p95/p99 and max per output and resets on request. | Frame time on real hardware is the measurement that matters and only exists in a running session; a ring is O(1) per frame and allocation-free after start. |
| Damage tests | Headless (`test-support` counters on the recorded frames): an idle session renders no frame for 5 s of `ManualClock`; a focus move across one column damages only the old and new border rects; a client commit damages only its surface; a bar text change damages only the bar. | Pins step 9's damage design so a later change cannot silently redraw whole outputs. |
| No `catch_unwind` | Kept (§9). Instead: a panic hook installed by `locus::run` logs the panic with `error!` (message, location, backtrace when `RUST_BACKTRACE` is set) and flushes the recorder, then the default hook runs. | The rule stays; the hook makes a panic diagnosable from the journal and leaves a complete log behind. |
| Crash isolation suite | New `locus-compositor/tests/isolation.rs`, headless, each test ending with "the compositor still dispatches, `wm` invariants hold, other clients still get configures". Children: bar `SIGKILL` (zone released, wm area restored, restart after backoff, layer re-mapped), bar `SIGSTOP` for 3 s (loop keeps running), bar exiting during hand-off; satellite killed with X windows mapped (windows unmapped, next X client respawns); IPC subscriber that never reads (dropped at the output cap, others keep receiving); spawned child that ignores `SIGTERM` on quit. Clients: disconnect with an open popup grab, a pending configure, a session lock, an active screencopy, a held selection; `ack_configure` with a serial never sent; buffer of a different size than configured; 1 MiB title and app id; 1000 map/unmap cycles; a client whose socket buffer is full (stops reading). | One suite listing the failure modes the architecture promises to survive; each one either already passes (test pins it) or is a bug fixed in phase C. |
| Randomised clients | One `proptest` in `isolation.rs`: a seeded sequence of 50 operations over 3 test clients (create/destroy toplevel, set parent, set title, set min/max size, commit, ack latest/stale configure, create/destroy popup, disconnect, IPC action) with `check_invariants` after each dispatch and no panic. Shrinks to a minimal failing sequence. | Cheap coverage of orderings nobody writes by hand, inside the existing test harness; not a protocol fuzzer. |
| Blocking writes | Audit every write to a child or client fd on the loop thread. The bar hand-off (`stdin.write_all` in `bar_supervisor.rs`) moves to a non-blocking pipe written from a calloop source; Wayland clients are already non-blocking (Smithay); IPC already caps per-connection output. | A stopped bar with a hand-off larger than the pipe buffer (64 KiB) would freeze the compositor: the one-thread rule makes every blocking write a session hang. |
| Session entry | `dist/locus.desktop` for `share/wayland-sessions/` (`Name=Locus`, `Exec=locus-session`, `DesktopNames=locus`). `dist/locus-session` (POSIX `sh`): runs `$LOCUS_BIN`, else `~/.config/locus/target/release/my-locus` when executable, else `locus`; stdout/stderr to the journal through `systemd-cat -t locus` when present, else `$XDG_RUNTIME_DIR/locus.log`; `dbus-run-session` only when no session bus exists; `exec`s the compositor. | Display managers start one fixed command; the user's compiled config is the real compositor (§8), so the launcher finds it. Activation environment and `XDG_CURRENT_DESKTOP` are already set by the compositor (step 14). |
| Install | `cargo xtask install [--prefix /usr/local] [--destdir DIR]`: builds `locus`, `locus-bar`, `locusctl` in release, installs them to `bin/`, `locus-session` to `bin/`, `locus.desktop` to `share/wayland-sessions/`, `locus-portals.conf` to `share/xdg-desktop-portal/`, the licences to `share/licenses/locus/`. `make install` calls it outside docker. | One command a packager or a user can run; `DESTDIR` makes it usable from a PKGBUILD later without Locus shipping one. |
| Version and tag | Workspace stays `0.1.0`; tag `v0.1.0`. `CHANGELOG.md` (Keep a Changelog format) with a `0.1.0` section summarising steps 0–16. `cargo xtask release-check`: clean tree, `CHANGELOG.md` has a section for the workspace version, every `tag = "vX"` in `config-template/` and its README equals `v{version}`, `locus-ipc`'s protocol version recorded in the changelog, then `ci`. Tagging and pushing are done by hand. | The template, the README's `cargo install --tag` lines and the bar compatibility check all depend on this one tag; the check keeps them in sync for later releases too. Publishing a tag is outward-facing, so not automated. |
| Release workflow | `.github/workflows/release.yml` on `v*` tags: `xtask release-check` minus the clean-tree check, `xtask install --destdir` into a staging dir, tarball `locus-{version}-x86_64-linux.tar.gz` with `sha256`, attached to a GitHub release created as a draft. | Users without a Rust toolchain on the bar's side still need `locus-bar`; a draft lets the tag be checked before it is public. |
| Manual checklists | Before tagging, one combined run of the open checklists (step 9 E, 10 E, 11, 12 G, 13 G, 14 I, 15 E), nested and on hardware, with `LOCUS_RECORD` on. Results go into each step's status section; failures are fixed or recorded as known issues in the changelog. | Five steps say "pending"; a release over unverified hardware paths would make the tag mean less than the docs claim. The logs from the run seed `tests/logs/` further. |

## Files created / modified

```
crates/locus-wm/
  src/log.rs                        LogLine, Recorder, replay, ReplayError, redact
  src/lib.rs                        pub mod log
  tests/replay.rs                   replays tests/logs/*.jsonl, invariants, snapshots
  tests/logs/*.jsonl                seed logs (phase A), checklist logs (phase F)
  benches/handle.rs                 handle throughput over the seed logs
crates/locus-rules/benches/resolve.rs
crates/locus-layout/benches/arrange.rs
crates/locus-render/benches/plan.rs
crates/locus-compositor/
  src/lib.rs                        Compositor::record, recorder flush on drop
  src/state.rs                      recorder call in handle, frame stats ring
  src/frame.rs                      per-frame CPU time, damage ratio, element count
  src/bar_supervisor.rs             non-blocking hand-off write
  src/ipc_server.rs                 frame_stats request
  src/lib.rs (test-support)         damage counters, frame counters
  tests/isolation.rs                children, clients, randomised sequence
  tests/damage.rs                   idle, focus move, commit, bar text
crates/locus-ipc/
  src/…                             Request::FrameStats, FrameStats message
  tests/snapshots/…                 schema snapshot updated
crates/locusctl/src/…               debug frames [--reset]
crates/locus/src/lib.rs             LOCUS_RECORD, panic hook, warning
xtask/src/
  main.rs                           replay, bench, install, release-check
  install.rs                        prefix/destdir layout
  release.rs                        release-check
dist/
  locus.desktop
  locus-session
.github/workflows/release.yml
CHANGELOG.md
Makefile                            install
deny.toml                           divan if its licences need it
config-template/README.md           installing a session, recording a log for bug reports
```

Modified docs: `ARCHITECTURE.md` §6 (log format and replay), §9
(recorder, panic hook, non-blocking hand-off, frame stats), §11
(`frame_stats`), §13 (`ReplayError` codes, `LOCUS_RECORD`), §14 (replay
suite, isolation and damage suites, benches); `implementation-plan.md`
(step 16 status; every step's checklist status after phase F).

---

## Phase A — Event log and replay

`locus-wm/src/log.rs`: `LogLine`, `Recorder`, `replay`, `redact`,
`ReplayError`. Compositor: `Compositor::record`, the call in
`LocusState::handle` (before `wm.handle`, so a panic inside it still
leaves the event on disk), checkpoint every 100 events, final checkpoint
on clean exit. `locus::run`: `LOCUS_RECORD`, warning, panic hook.
`xtask replay`. Tests: unit — header/event/checkpoint round trip,
unknown `v` → `log_version`, truncated last line ignored (a crash
mid-write) but a bad middle line → `log_parse` with its number, a
tampered checkpoint → `diverged` naming `n`, redaction stable per window
and leaving app ids; headless — a scripted session (maps, actions,
hotplug, scratchpad, dialog, animation ticks) recorded through
`Compositor::record` replays with all checkpoints equal; recorder on a
full disk (`/dev/full`) → one warning, session continues. Three seed
logs checked in; `tests/replay.rs` green.

## Phase B — Performance

Benches with `divan`, `xtask bench`, numbers against the budgets on the
reference machine, fixes for any miss (likely candidates: title-regex
rules skipping the prefilter, snapshot cloning in `handle`, per-frame
allocations in `Planner`). Frame statistics ring, `frame_stats` request,
`locusctl debug frames`. Damage suite. Tests: frame stats ring wraps at
600 and percentiles over a fixed table; `frame_stats` wire snapshot;
`locusctl debug frames` output; the four damage tests; recorder overhead
measured on a seed log replayed through the headless compositor with and
without `LOCUS_RECORD`.

## Phase C — Crash isolation

Blocking-write audit and the bar hand-off fix first, then
`isolation.rs` test by test; each failure found is fixed in this phase
with the test as its regression. The randomised-sequence proptest last,
run with a raised case count once locally (`PROPTEST_CASES=5000`) before
settling at the default. Tests: listed in the decisions table; a
"stopped bar with a 128 KiB hand-off" test proves the non-blocking
write.

## Phase D — Packaging

`dist/locus.desktop`, `dist/locus-session`, `xtask install`, `make
install`. Tests: `xtask install --destdir` into a tempdir produces the
expected tree with modes (`0755` binaries and script, `0644` data);
`desktop-file-validate` on the entry when installed (dev image gets
`desktop-file-utils`); `locus-session` with `LOCUS_BIN` pointing at a
script records its argv and environment (bus started only when absent,
log target chosen); `shellcheck` on `locus-session` in `xtask lint` when
present. By hand: GDM and SDDM list "Locus" and start it on hardware.

## Phase E — Release tooling

`CHANGELOG.md`, `xtask release-check`, `release.yml`. Tests:
`release-check` against a temp copy with a mismatched template tag and
with a missing changelog section fails naming the file; `release.yml`
dry-run on a `v0.0.0-test` tag in a fork (or `act`) produces the tarball
and checksum.

## Phase F — Checklists and tag

Combined manual run of steps 9–15's open checklists, nested
(`make nested`) and on hardware, recording logs; status sections
updated; failures fixed or listed in the changelog. Interesting logs
redacted into `tests/logs/`. `make ci` and `xtask release-check` green.
Then, by hand: `git tag -a v0.1.0`, push, check the draft release,
publish; a fresh `cp -r config-template ~/.config/locus && cargo build
--release` resolves the tag from GitHub.

---

## Tests

- Pure first: log format, replay, redaction, frame-stat percentiles,
  install layout, release-check rules.
- Replay suite: every checked-in log, invariants after each event,
  snapshot at the end; growing with each bug report.
- Headless: recorder end-to-end, damage, isolation (children, clients,
  randomised sequence).
- Benchmarks outside CI, numbers in the status section.
- Hardware and display managers by hand in phase F.

## Definition of done

- `cargo xtask ci` green natively and `make ci` with `--all-features`;
  `cargo xtask release-check` green.
- A session recorded with `LOCUS_RECORD` replays with every checkpoint
  equal; at least three logs in `tests/logs/`, plus any from phase F.
- Budgets met on the reference machine or the actuals recorded with the
  reason.
- Every isolation test passes; no blocking write to a child or client
  on the loop thread; no `catch_unwind`, no `unsafe`, no extra threads.
- `xtask install` produces a tree a display manager starts; GDM or SDDM
  checked once.
- Steps 9–15 status sections reflect the phase F run; nothing still
  says "pending" without a reason.
- `v0.1.0` tagged and pushed by hand; the template builds against it
  from GitHub.
- ARCHITECTURE.md §6, §9, §11, §13, §14 and implementation-plan.md
  updated; deviations recorded below.

## Open risks to watch during implementation

- **Replay determinism:** `wm` must not read anything outside `Event`
  and `Clock` (no `HashMap` iteration order leaking into effects, no
  `Instant::now()`). The checkpoint catches it; if it does, the fix is in
  `wm`, not in the log.
- **Events the compositor synthesises:** output areas change when the
  bar's exclusive zone arrives, and ticks depend on frame timing. They
  are recorded as they happen, so replay is exact, but a log from winit
  will not equal one from udev for the "same" session. Fine for
  regression tests; noted for bug reports.
- **Schema drift:** a later change to `Event`, `WmConfig` or `Rule`
  breaks old logs. `v` in the header plus `#[serde(default)]` on new
  fields; a breaking change bumps `v` and regenerates the seed logs in
  the same commit.
- **Log size:** a long session with animations produces many `Tick`s.
  Measure in phase F; if large, record ticks as a count between events
  instead of one line each (format `v2`).
- **Panic hook and udev:** with `panic = "unwind"` (the default)
  `Drop` restores the VT; switching to `abort` would leave a dead
  console. Note in §9; keep unwind.
- **Benchmark noise:** CPU frequency scaling makes small numbers jump;
  record the machine and governor with each run.
- **Session launcher variance:** some display managers start sessions
  without a user bus or with a minimal `PATH` (`~/.cargo/bin` missing);
  the launcher's search order must not depend on the interactive shell.
- **Tag immutability:** once `v0.1.0` is public, configs pin it; a fix
  after tagging is `v0.1.1`, never a moved tag.
- **Divan and the toolchain:** Rust 1.99 and edition 2024; if `divan`
  lags, fall back to `criterion` with `default-features = false` and
  record it.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Event line `t_ms` | `t_ns` | `wm` compares `Instant`s; milliseconds could move a scratchpad expiry across a tick on replay. Nanoseconds reproduce every duration exactly. |
| Header `{"v":1,"type":"header","locus","wm","rules"}` | Also `border_width` | `WmConfig::border_width` is `#[serde(skip)]` (it is copied from the appearance); without it a bordered session replays at other sizes. |
| `Compositor::record(File)` | `Compositor::recording(config, backend, clock, Box<dyn Write>)` | Outputs are added inside the constructor; a log must start before the first `OutputAdded`. A `Write` lets tests record into memory and onto `/dev/full`. |
| `replay(reader)` | `replay(reader)` plus `Log::{parse, state, events, replay, redact}` | The benches and redaction reuse the parsed log; `redact` is `Log::redact(out) -> io::Result`. |
| Panic hook flushes the recorder | The hook only logs | Every line is flushed as written; the recorder lives in the loop's state, reachable from a hook only through a global. |
| Recorder overhead measured through the headless compositor | Measured in the `handle` bench (`seed_log_recorded`, one flushed line per event to `/dev/null`) | Same work without the headless dispatch noise; within run-to-run noise (0 to 2 µs per event). |
| Fix for a missed `resolve` budget "e.g. title regexes skipping the prefilter" | A `RegexSet` over each unindexed rule's required title regex | 42 µs → 0.39 µs at 1000 rules; the prefilter proptests compare it with a full scan. |
| `Backend::render -> bool` kept | `-> Rendered { damaged, damage: Option<f64> }` | Frame statistics need the damaged share; udev's `DrmCompositor` result does not expose it, so `None` there. |
| Headless damage tests on recorded counters | Headless computes damage rects from the layer and commit diff (popups and drag icons count as the whole output) | Headless has no renderer; the diff is what a damage tracker would see at layer granularity. |
| Focus-move damage test "across one column" | Three columns of 1/3 | With two halves the two borders are the whole output and the test would prove nothing. |
| Isolation: satellite killed with X windows, IPC subscriber that never reads, session lock held at disconnect | Already pinned in `xwayland.rs`, `ipc.rs`, `session_lock.rs`; `isolation.rs` names them | X windows are satellite's client's toplevels and unmap like any client's (covered by the vanishing-client tests). |
| 1 MiB title and app id | 3000 bytes each, through `wm` and the IPC `windows` reply | A Wayland message is at most 4 KiB (libwayland and wayland-rs), so no client can send 1 MiB. |
| "A client whose socket buffer is full" passes | It is disconnected when its buffer fills; the other client keeps its configures | wayland-backend's behaviour; the test pins that nothing else is affected. |
| Bar `SIGKILL`: layer re-mapped by the restarted bar | The bar's layer surface is a test client, killed with the fake bar process | Fake bars are shell scripts without a Wayland connection. |
| Bar stopped for 3 s | 1 s of mapping windows while stopped | The point is that the loop runs; the hand-off is then read in full after `SIGCONT`. |
| Proptest operations "ack latest / stale" | Latest is the harness's automatic ack; stale acks serial 1; `close` is among the IPC actions | Every other operation as planned; failure persistence off. 5000 cases ran once (182 s), the suite runs the default 256. |
| — | Found by `isolation.rs`: hit-testing used the scene's target rects while frames draw animated rects, so a click during a slide missed. Windows are now hit at their animated rect and an ending animation refreshes the pointer | The test froze the clock mid-slide; on hardware the miss lasted the 150 ms of the slide. |
| `desktop-file-validate` on the entry | Passes except for `DesktopNames`, which it does not know | GDM and SDDM read the desktop name from it (sway and niri ship it too); `xtask lint` tolerates exactly that complaint. |
| Launcher search order | Also `~/.cargo/bin` on `PATH`, `$XDG_CONFIG_HOME` for the config, exit 127 with a message when nothing is found | Display managers start sessions with a minimal `PATH`; `XDG_CONFIG_HOME` is where the config lives when set. |
| `CHANGELOG.md` `0.1.0` section | Headed `- unreleased`; `release-check` requires a `YYYY-MM-DD` date | The release date is the tag's; the check keeps an undated section from being tagged. `release-check` gains `--tag`, `--allow-dirty` and `--no-ci`. |
| `release.yml` runs `release-check` and `install` on the runner | Both inside the dev image (`docker compose run dev`) | `ci` needs nextest, deny, Xwayland, satellite and `xterm`; the binaries then link Debian trixie's glibc. |
| `release.yml` dry run on a `v0.0.0-test` tag | Not run | Needs a fork or `act`; neither is available here. |
| Dev image gets `desktop-file-utils` | Also `shellcheck`, in its own layer | `xtask lint` runs both when present. |
| — | `xtask → locus-wm` added to the dependency DAG check | `xtask replay` parses logs with `locus-wm`. |

## Budgets

Reference machine: Intel Xeon E5-2630 v4 @ 2.20 GHz, 20 threads,
`schedutil` governor, Rust 1.99, `cargo xtask bench` (divan medians).

| Budget | Actual |
|---|---|
| `resolve` < 5 µs at 1000 rules, app id without a rule | 0.39 µs (42 µs before the title `RegexSet`); 0.48 µs for an indexed app id; app-id-only sets 0.06 µs |
| `arrange` < 50 µs at 500 windows | Grid 15.6 µs, Scroll 6.0 µs, Stack 1.7 µs |
| `wm::handle` < 20 µs median over the seed logs | 8.2 to 12.4 µs per event (80 to 121 K events/s); recorded: within noise of that |
| Frame CPU < 1 ms p99 at 20 windows | Not measured: needs a GPU session (phase F, `locusctl debug frames`). `Planner::build` alone: 0.59 µs at 10 windows, 7.8 µs at 100 |

## Status

Phases A–E implemented. `v0.1.0` tagged and pushed 2026-10-11, ahead of
phase F: the combined manual checklists of steps 9–15 and a display
manager starting the session are still not run. A failure they find is
fixed in `v0.1.1`, never by moving the tag.

Phase F done 2026-10-31: the maintainer ran the manual checklists, nested and on hardware, and a display manager starting the session; all passed.
