# Testing strategy

| Layer | Technique |
| --- | --- |
| `locus-layout` | `proptest` invariants + `insta` ASCII snapshots of arrangements |
| `locus-rules` | unit tests, example verification in `compile` over every rule (default config and the template's), prefilter-vs-full-scan proptest, error snapshots |
| `locus-anim` | fake `Clock`, retarget-mid-flight cases |
| `locus-wm` | scenario tests: `Vec<Event>` → snapshot + effects; `tests/replay.rs` replays every `tests/logs/*.jsonl` (invariants after each event, every checkpoint, an `insta` snapshot of the final state and effect counts per kind). The seed logs are recorded by the real recorder through the headless compositor (`locus-compositor/tests/record.rs`, rewritten with `LOCUS_WRITE_LOGS=1`); a bug report's redacted log is added beside them. Unit tests of the format: round trip, version, cut and bad lines, tampered checkpoint, broken rules, redaction |
| benchmarks | `divan` benches, `cargo xtask bench`, not in `make ci`: `locus-rules` resolve (10/100/1000 rules, app id and title rules), `locus-layout` arrange (Scroll/Stack/Grid at 1–500 windows), `locus-wm` handle over the seed logs with and without recording, `locus-render` `Planner::build` (10/100 windows and a dialog), `locus-compositor` frame (headless compositor, 5/20/50 grid windows of separate clients each committing a fully damaged buffer, then one loop turn that renders; clients' share included, GL excluded). Flamegraphs of any of them with `cargo xtask profile` ([Profiling](#profiling)). Budgets in [rules](rules.md), [compositor](compositor.md) and [step 16](../plans/steps/16-hardening.md#budgets) |
| `locus-config` | one test per error code, rendered-errors snapshot, serde round-trip proptest; the template's `config_is_valid` run by `cargo xtask template` (part of `xtask ci`) on a copy whose `locus` git dependency is rewritten to this checkout's path, built into the shared target dir |
| `locus-ipc` | `insta` wire-line snapshots of every request, message, event, topic and error code (fixture lists built through exhaustive matches); `Envelope<Request>`/`Envelope<Message>` round-trip proptests over generated actions, changes and snapshots; `LineBuffer` split-read and over-cap proptests; request error classification; `windows()` views; `Client` against a scripted `UnixListener` thread |
| `locusctl` | clap parse table (every `Action` spelled through the CLI, exhaustive), the binary against a fake server thread (output formats, remote error and missing socket exit codes) |
| `locus-render` | compile-only check that the elements satisfy `RenderElement` for `GlesRenderer` and (feature `multi`) `GbmMultiRenderer`; draw plans of `wm` scenes (no GPU): `insta` snapshots of layer lists, ghosts and animation mid-flight with a fixed `Instant`; `RenderCache` bookkeeping unit tests; shader sources checked for their uniforms. Shader compilation and drawing are checked by hand |
| `locus-compositor` | integration tests against the headless backend: `wayland-client` test clients on `UnixStream::pair` in the same thread, each wait alternating `Compositor::dispatch(0)` with non-blocking client reads until a `wl_display.sync` returns; assertions on what clients received (configures, states, `close`, keyboard enter/keys), `wm().snapshot()` and the recorded layers (animations advanced with the `ManualClock`); key events injected as evdev codes through the same filter as winit's; a `ManualClock` through `Compositor::with_clock`. IPC: connections on `UnixStream::pair` via `insert_ipc_client`, read without blocking between dispatches; the `all` stream compared with the recorded `Broadcast` effects; caps, malformed lines, disconnects; one file binds real sockets in a tempdir for the directory rules. The test API sits behind the `test-support` feature. Pure units: `pick_mode`/`arrange` tables, `clamp` table + proptest (always lands on an output), `Pacing`, cursor theme fallback/size/animation with an injected loader, VT keysyms. Headless: cursor status per surface and shape (`cursor_shown`), relative motion across outputs (`pointer_motion`), output config applied, no dmabuf without a GPU. Step 14 suites, one per protocol family: `popups`, `layer_focus`, `selection` (two clients, real pipes), `decoration`, `activation` (spawned children's environment), `fractional_scale` (+ viewport), `presentation`, `session_lock` (fake session for VT keys), `idle` (real 50 ms timeout), `output_power`, `pointer_constraints`, `screencopy` (shm contents read back; with headless test fences, pipes the test signals: `ready` only after the signal and once, at once when already signalled, nothing for a frame destroyed while waiting, `failed` on lock or output removal while waiting); pure: the focus precedence table, activation freshness, confine rects, held frames. Step 15: `xwayland.rs` with `tests/common/fake-satellite.sh` (records argv, `DISPLAY` and its inherited fds, checked as listening in `/proc/net/unix`; accepts one client with `perl`) on a tempdir X directory: lazy start, `DISPLAY` in spawned children, restart by the next client, crash-loop stop, `--test-listenfd-support` failing, config off, missing binary, release on drop, `debug state`; pure: display search, lock format and stale locks, crash-loop counter. One test runs a real satellite (0.8.3), Xwayland and `xterm`, all in the dev image, so a native `cargo xtask ci` needs them installed. Step 16: `record.rs` (three recorded sessions replay with every checkpoint equal, a full disk stops recording only), `damage.rs` (5 s idle renders nothing, a focus move damages the two borders, a commit its surface, a bar redraw the bar; `frame_stats`), `isolation.rs` (a killed bar's zone released and the bar back after backoff, a stopped bar with a 128 KiB hand-off, a bar exiting mid hand-off, a child ignoring `SIGTERM` at quit; clients vanishing with a popup grab, before acking, mid capture, holding the clipboard; an unsent configure serial, an oversized buffer, long titles, 1000 map/unmap cycles, a client that stops reading; a proptest of 50 random operations over 3 clients with invariants after each). Winit is checked by hand (`cargo xtask run-nested`); udev (DRM, libseat, libinput, EDID, multi-GPU) is built and linted by `make ci` and checked by hand from a TTY |
| `locus-bar` | layout arithmetic with a no-overlap proptest; `OutputView`s and click/wheel → `Click` tables per button, `SystemState::apply`; the format renderer (proptest: valid templates leave no placeholder) and icon bands; PNG paint snapshots (`insta` binary) of every widget and state, decoration and scratchpad status, scale 1 and 2 (tray included), with a fixture font only; providers without a session: clock boundaries, sysfs on tempdir trees and recorded uevent datagrams, `LineSplitter`, `Backoff` and real `sh` scripts on a calloop loop, volume arithmetic; the D-Bus thread against a private `dbus-daemon` (tempdir config; the test fails when the binary is missing) with fake NetworkManager, MPRIS players, SNI items and watcher served by zbus, and a check that the D-Bus thread starts no thread of its own (`/proc/self/task` names); every step bounded to 10 s (fixture connections with a 10 s method timeout, each `block_on` step under a zruntime timeout naming it, the daemon's address read with a timeout, the fixture asserting the thread stops within 10 s); a silent tray item (a raw socket that registers and stops reading) neither stalls other items nor keeps the thread from stopping within 2 s, and the thread stops with every service running; the IPC provider against a scripted server on `UnixStream::pair`; end-to-end tests running the real binary against a headless compositor on real sockets (clicks, idle commits, a script line and a bar text redrawing, a click command spawned; a tray menu opened by a right click as a popup above the bar and chosen by keys, on a private bus). Menus: `dbusmenu` layout parsing from a recorded reply, a fake `dbusmenu` (open, click, `LayoutUpdated` re-read), the navigation table, PNG snapshots of a level at scale 1 and 2. PipeWire is checked by hand. Compositor side: `layer_shell.rs`, `pointer.rs`, `client_supervisor.rs` (scripts as fake bars, wallpaper and polkit clients, every case for each, `ManualClock` backoff), `ipc_bar_text.rs` |
| `locus-wallpaper` | pure: `place` table per mode and a sweep of degenerate and extreme sizes (crop inside the source, placement inside the buffer), exact pixels for `Center`/`Tile`/transparency/colour fill, `Recent` eviction, choice table, `~/` expansion, a failed path tried once, hand-off protocol check; PNG snapshots (`insta` binary) of every mode at scale 1 and 1.5 from generated gradients; end-to-end: the real binary against a headless compositor with two outputs (one at 1.5) on real sockets, asserting through the `test-support` accessors `background_pixel`, `background_buffer_size` and `background_buffer_id`: each output follows its active workspace and the default, JPEG/PNG/WebP, a missing image shows its colour, no surface without an image, a hot-plugged output, the buffer in physical pixels with the layer at the output's logical rect and no exclusive zone, no commit while idle or for the same image |
| `locus-polkit` | pure: helper line parser for every line kind, `g_strcompress` escapes (octal UTF-8) and a proptest that arbitrary bytes never panic; `Secret` wiped on pop, clear and its buffer never moving or growing, input past 1024 bytes ignored; identity resolution (current user first, group members, unknown accounts dropped) and `getent` line parsing; `session` tables: prompt and success, failure retry with shake and cleared field, PAM error kept, Enter before the prompt, a helper ending on its own, Esc, `CancelAuthentication` of the shown and of a queued request, queue order, Tab cycling, pulses, no users; anim curves, command line from details; hand-off protocol check. Helper transport against a fake helper on `UnixStream::pair` and a spawned `sh` helper. PNG paint snapshots (`insta` binary) at scale 1 and 2 (idle, after a failure, Caps Lock with layout `ua` and two users) with the bar's fixture font, plus overlay and error-colour pixel checks. End-to-end: the real binary against a headless compositor with two outputs, a private `dbus-daemon` as system bus with a fake polkit authority and logind served by zbus, and a fake helper socket: registration with the logind session, an overlay on both outputs, a wrong then right password typed as evdev keys, Esc and `CancelAuthentication` with a queued request, a caller other than polkit refused, an agent already registered exiting 3. Compositor side: `layer_focus.rs` (bindings reach the prompt, layout switch still runs). By hand on a TTY: `pkexec`, `systemctl`, two monitors, a fullscreen window |

The bulk of behaviour lives in the pure crates, so `cargo nextest run` over
them is the primary feedback loop. It runs without a GPU, a seat, or a
Wayland session.

Every nextest profile ends a hung test: the default one (and `ci`, which
inherits it) terminates a test after 300 s (`slow-timeout` period 60 s,
`terminate-after = 5`; the slowest test takes 19 s), the `mutants`
profile much sooner (below).

## Profiling

`cargo xtask profile <bench> [filter] [--build-only] [-- perf args]`
(`make profile ARGS="..."` on the host) builds one bench binary with the
`profiling` profile (release with line tables, not stripped), records
it with `perf record -F 999 --all-user --call-graph dwarf
--user-callchains` and divan's `--min-time 1`, and writes
`profile/<bench>[-<filter>].svg` with `inferno`, keeping `.data` (for
`perf report`) and the `perf script -F +srcline` output beside it.
xtask demangles the frames (perf leaves Rust's v0 names mangled) and
names each one `function @ file.rs:line`; for a caller that is the
line of the call. `profile/` is git-ignored and swept by hand.

- User space only: with the usual `kernel.perf_event_paranoid` of 2
  an unprivileged process may sample its own user space and nothing
  else, kernel call chains included.
- In the container: the `profile` compose service adds `CAP_PERFMON`,
  which Docker's seccomp profile needs to allow `perf_event_open`;
  `dev` has no extra capability.
- On the host: when perf cannot open events in the container (xtask
  exits 3) or `PROFILE_HOST=1` is set, `make profile` builds with the
  checkout mounted at its host path (so the bench finds its sources),
  copies the binary to `profile/bin/`, records and runs `perf script`
  with the host's `perf`, and renders in the container.
- Bench and staged binaries for perf link with `-z separate-code`:
  rust-lld otherwise packs the read-only and code segments into shared
  file pages, and the host's perf 7.3 (libdw unwinder) records no
  stacks for them ("address range overlaps an existing module").
- A real session: `make stage PROFILING=1` (line tables, symbols,
  `-z separate-code` for both builds), install, start it from a TTY
  and `perf record -F 999 --all-user --call-graph dwarf
  --user-callchains -p <pid>` with the host's `perf`;
  `locusctl debug frames` for frame times.

## Mutation testing

Last run: 2026-10-31

`cargo-mutants` (pinned in the dev image) changes one piece of logic at
a time (a comparison flipped, a branch dropped, a function returning a
constant), rebuilds, and runs the tests. A mutant the tests still pass
is `MISSED`: code whose behaviour no test pins. `cargo xtask mutants
[args...]` runs it over the pure crates `locus-core`, `locus-layout`,
`locus-rules`, `locus-anim`, `locus-wm`, `locus-ipc` and
`locus-config`; the rest is Wayland, GPU, D-Bus and pixels, where a
survivor mostly means "not observable by a test". It is not part of
`make ci`.

Settings live in `.cargo/mutants.toml`: nextest as the runner, only the
mutated crate's own tests per mutant (`test_workspace = false`), the
copy of the tree without git-ignored files, and `exclude_re` for
mutants that are equivalent (no behaviour can tell them apart), each
with a reason. `Debug` impls are excluded. The xtask unsets `CARGO_TARGET_DIR`, so
each worker builds in the `target/` of its own copy of the tree under
`/tmp`: workers sharing one target dir test each other's builds, not
their own mutant. A run does not touch the normal build.

Running it, from the host with `make mutants ARGS="..."` (the args go
to `cargo xtask mutants`):

- Over a change: `git diff master > mutants.diff`, then
  `make mutants ARGS="--in-diff mutants.diff"`. Only functions the diff
  touches are mutated, so it takes minutes.
- Full: `make mutants`, or in parts with `--shard 1/4` ...
  `--shard 4/4`; each shard is a quarter of the mutants.
- Narrower: `--file 'crates/locus-layout/**'` for one crate (not
  `--package`, which adds to the xtask's list), `--file` with one
  source path, `--list` to see the mutants without running them.
- After fixing missed mutants: `--iterate` skips the mutants the
  previous run in `mutants.out/` caught and retests the rest.

Limits, so a runaway mutant cannot take the host down:

- Memory. `make mutants` runs in the `mutants` compose service, limited
  to 80% of the host's `MemTotal` (`MUTANTS_MEM_PERCENT` changes the
  share) with no swap: a mutant that reaches the limit is killed at once
  instead of swapping. The xtask refuses to run without a cgroup memory
  limit (`/sys/fs/cgroup/memory.max`); `--no-memory-limit` skips the
  check. After the run it reads `oom_kill` from `memory.events` and
  says how many processes the limit killed; their mutants show as
  caught or unviable, since cargo-mutants cannot tell why a test died.
- Disk. Each worker's copy of the tree and target dir takes about
  1.2 GiB under `/tmp` (counted as 1.6 GiB). The xtask refuses to start
  unless the jobs' copies fit and 2 GiB stay free, and stops the run
  (SIGINT, so cargo-mutants keeps `mutants.out/`) when free space falls
  below 1 GiB.
- Workers. `--jobs` defaults to the smallest of the host's cpus / 4,
  the memory limit / 3.2 GiB (one worker's peak over `locus-wm`, 2.6
  GiB, plus 25%) and the disk bound, between 1 and 8; a `--jobs` or
  `-j` in the args wins. Each worker's nextest gets cpus / jobs test
  threads (`NEXTEST_TEST_THREADS`).
- Hung tests. The xtask selects the nextest `mutants` profile
  (`.config/nextest.toml`): fail-fast, and a test running 5 s (the wm
  invariants proptest: 60 s) is terminated and fails, so its mutant is
  caught in seconds. The limits are about 3x the slowest baseline test
  (1.3 s; the proptest 19 s). cargo-mutants' own timeout, 5x the
  baseline run (about 110 s), stays as the backstop.

Measured on the 20-core, 31 GiB host (2026-10-31): one worker over
`locus-ipc` peaked at 17.4 GiB, from a test loop that collected lines
forever under a mutated `LineBuffer::pop`; the loop now stops at more
lines than were written, and the scripted server of the client tests
gives up after 3 s without a request, so those mutants fail instead of
hanging.

The exit is non-zero when a mutant was missed or timed out. Results go
to `mutants.out/`: `missed.txt`, `caught.txt`, `timeout.txt` (an
infinite loop, counts as caught), `unviable.txt` (did not compile,
counts for nothing), and `log/` with each mutant's build and test
output. A missed mutant is fixed with a test that fails on it; an
equivalent one goes to `exclude_re`. When to run it:
[process](../process.md#mutation-testing).
