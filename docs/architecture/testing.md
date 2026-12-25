# Testing strategy

| Layer | Technique |
| --- | --- |
| `locus-layout` | `proptest` invariants + `insta` ASCII snapshots of arrangements |
| `locus-rules` | unit tests, example verification in `compile` over every rule (default config and the template's), prefilter-vs-full-scan proptest, error snapshots |
| `locus-anim` | fake `Clock`, retarget-mid-flight cases |
| `locus-wm` | scenario tests: `Vec<Event>` → snapshot + effects; `tests/replay.rs` replays every `tests/logs/*.jsonl` (invariants after each event, every checkpoint, an `insta` snapshot of the final state and effect counts per kind). The seed logs are recorded by the real recorder through the headless compositor (`locus-compositor/tests/record.rs`, rewritten with `LOCUS_WRITE_LOGS=1`); a bug report's redacted log is added beside them. Unit tests of the format: round trip, version, cut and bad lines, tampered checkpoint, broken rules, redaction |
| benchmarks | `divan` benches, `cargo xtask bench`, not in `make ci`: `locus-rules` resolve (10/100/1000 rules, app id and title rules), `locus-layout` arrange (Scroll/Stack/Grid at 1–500 windows), `locus-wm` handle over the seed logs with and without recording, `locus-render` `Planner::build` (10/100 windows and a dialog), `locus-compositor` frame (headless compositor, 5/20/50 grid windows of separate clients each committing a fully damaged buffer, then one loop turn that renders; clients' share included, GL excluded). Flamegraphs of any of them with `cargo xtask profile` ([Profiling](#profiling)). Budgets: [below](#budgets) |
| `locus-config` | one test per error code, rendered-errors snapshot, serde round-trip proptest; the template's `config_is_valid` run by `cargo xtask template` (part of `xtask ci`) on a copy whose `locus` git dependency is rewritten to this checkout's path, built into the shared target dir |
| `locus-ipc` | `insta` wire-line snapshots of every request, message, event, topic and error code (fixture lists built through exhaustive matches); `Envelope<Request>`/`Envelope<Message>` round-trip proptests over generated actions, changes and snapshots; `LineBuffer` split-read and over-cap proptests; request error classification; `windows()` views; `Client` against a scripted `UnixListener` thread |
| `locusctl` | clap parse table (every `Action` spelled through the CLI, exhaustive), the binary against a fake server thread (output formats, remote error and missing socket exit codes) |
| `locus-render` | compile-only check that the elements satisfy `RenderElement` for `GlesRenderer` and (feature `multi`) `GbmMultiRenderer`; draw plans of `wm` scenes (no GPU): `insta` snapshots of layer lists, ghosts and animation mid-flight with a fixed `Instant`; `RenderCache` bookkeeping unit tests; shader sources checked for their uniforms. Shader compilation and drawing are checked by hand |
| `locus-compositor` | integration tests against the headless backend: `wayland-client` test clients on `UnixStream::pair` in the same thread, each wait alternating `Compositor::dispatch(0)` with non-blocking client reads until a `wl_display.sync` returns; assertions on what clients received (configures, states, `close`, keyboard enter/keys), `wm().snapshot()` and the recorded layers (animations advanced with the `ManualClock`); key events injected as evdev codes through the same filter as winit's; a `ManualClock` through `Compositor::with_clock`. IPC: connections on `UnixStream::pair` via `insert_ipc_client`, read without blocking between dispatches; the `all` stream compared with the recorded `Broadcast` effects; caps, malformed lines, disconnects; one file binds real sockets in a tempdir for the directory rules. The test API sits behind the `test-support` feature. Pure units: `pick_mode`/`arrange` tables, `clamp` table + proptest (always lands on an output), `Pacing`, cursor theme fallback/size/animation with an injected loader, VT keysyms. Headless: cursor status per surface and shape (`cursor_shown`), relative motion across outputs (`pointer_motion`), output config applied, no dmabuf without a GPU. Step 14 suites, one per protocol family: `popups`, `layer_focus`, `selection` (two clients, real pipes), `decoration`, `activation` (spawned children's environment), `fractional_scale` (+ viewport), `presentation`, `session_lock` (fake session for VT keys), `idle` (real 50 ms timeout), `output_power`, `pointer_constraints`, `screencopy` (shm contents read back; with headless test fences, pipes the test signals: `ready` only after the signal and once, at once when already signalled, nothing for a frame destroyed while waiting, `failed` on lock or output removal while waiting); pure: the focus precedence table, activation freshness, confine rects, held frames. Step 15: `xwayland.rs` with `tests/common/fake-satellite.sh` (records argv, `DISPLAY` and its inherited fds, checked as listening in `/proc/net/unix`; accepts one client with `perl`) on a tempdir X directory: lazy start, `DISPLAY` in spawned children, restart by the next client, crash-loop stop, `--test-listenfd-support` failing, config off, missing binary, release on drop, `debug state`; pure: display search, lock format and stale locks, crash-loop counter. One test runs a real satellite (0.8.3), Xwayland and `xterm`, all in the dev image, so a native `cargo xtask ci` needs them installed. Step 16: `record.rs` (three recorded sessions replay with every checkpoint equal, a full disk stops recording only), `damage.rs` (5 s idle renders nothing, a focus move damages the two borders, a commit its surface, a bar redraw the bar; `frame_stats`), `isolation.rs` (a killed bar's zone released and the bar back after backoff, a stopped bar with a 128 KiB hand-off, a bar exiting mid hand-off, a child ignoring `SIGTERM` at quit; clients vanishing with a popup grab, before acking, mid capture, holding the clipboard; an unsent configure serial, an oversized buffer, long titles, 1000 map/unmap cycles, a client that stops reading; a proptest of 50 random operations over 3 clients with invariants after each). Winit is checked by hand (`cargo xtask run-nested`); udev (DRM, libseat, libinput, EDID, multi-GPU) is built and linted by `make ci` and checked by hand from a TTY Image copy capture: `image_copy_capture.rs` (constraints, captures at once, waiting and after a change in between, resize, lock, power and VT pauses, stopped sources, test fences, one case per protocol error, windows hidden, resized, unmapped, with popups and cursor; `window_captures` records what was drawn) and `foreign_toplevel_list.rs`; `damage.rs` guards that a hidden window no one captures gets no frame callbacks; `isolation.rs` has a client vanishing mid capture and sessions among its random operations. The GL side of captures is checked by hand |
| `locus-bar` | layout arithmetic with a no-overlap proptest; `OutputView`s and click/wheel → `Click` tables per button, `SystemState::apply`; the format renderer (proptest: valid templates leave no placeholder) and icon bands; PNG paint snapshots (`insta` binary) of every widget and state, decoration and scratchpad status, scale 1 and 2 (tray included), with a fixture font only; providers without a session: clock boundaries, sysfs on tempdir trees and recorded uevent datagrams, `LineSplitter`, `Backoff` and real `sh` scripts on a calloop loop, volume arithmetic; the D-Bus thread against a private `dbus-daemon` (tempdir config; the test fails when the binary is missing) with fake NetworkManager, MPRIS players, SNI items and watcher served by zbus, and a check that the D-Bus thread starts no thread of its own (`/proc/self/task` names); every step bounded to 10 s (fixture connections with a 10 s method timeout, each `block_on` step under a zruntime timeout naming it, the daemon's address read with a timeout, the fixture asserting the thread stops within 10 s); a silent tray item (a raw socket that registers and stops reading) neither stalls other items nor keeps the thread from stopping within 2 s, and the thread stops with every service running; the IPC provider against a scripted server on `UnixStream::pair`; end-to-end tests running the real binary against a headless compositor on real sockets (clicks, idle commits, a script line and a bar text redrawing, a click command spawned; a tray menu opened by a right click as a popup above the bar and chosen by keys, on a private bus). Menus: `dbusmenu` layout parsing from a recorded reply, a fake `dbusmenu` (open, click, `LayoutUpdated` re-read), the navigation table, PNG snapshots of a level at scale 1 and 2. PipeWire is checked by hand. Compositor side: `layer_shell.rs`, `pointer.rs`, `client_supervisor.rs` (scripts as fake bars, wallpaper and polkit clients, every case for each, `ManualClock` backoff), `ipc_bar_text.rs` |
| `locus-wallpaper` | pure: `place` table per mode and a sweep of degenerate and extreme sizes (crop inside the source, placement inside the buffer), exact pixels for `Center`/`Tile`/transparency/colour fill, `Recent` eviction, choice table, `~/` expansion, a failed path tried once, hand-off protocol check; PNG snapshots (`insta` binary) of every mode at scale 1 and 1.5 from generated gradients; end-to-end: the real binary against a headless compositor with two outputs (one at 1.5) on real sockets, asserting through the `test-support` accessors `background_pixel`, `background_buffer_size` and `background_buffer_id`: each output follows its active workspace and the default, JPEG/PNG/WebP, a missing image shows its colour, no surface without an image, a hot-plugged output, the buffer in physical pixels with the layer at the output's logical rect and no exclusive zone, no commit while idle or for the same image |
| `locus-prompt` | `Secret` wiped on pop, clear and its buffer never moving or growing, input past 1024 bytes ignored; anim curves; PNG paint snapshots (`insta` binary) with the bar's fixture font: the polkit cards moved from `locus-polkit` byte for byte (idle at scale 1 and 2, after a failure, Caps Lock with layout `ua` and two users at 2) and the keyring create card (at 1, a mismatch at 2); overlay, error-colour and second-field height checks; `Logo` cropping and averaging, the login card with the logo at scale 1 and 2, and the padlock back on an output too low for it; the lock screen with the field at scale 1 and 2, after a failure with Caps Lock, without the field and on a low output. The maze: proptests over sizes, clear areas and seeds (every cell joined without loops, one solution path, exactly the changed cells reported, the same seed the same maze), phase lengths at three sizes, resting and going on; a picture updated by damage in two padded buffers against one painted at once, at scales 1, 1.4, 1.5 and 2; snapshots of a grown and a solved maze on both screens |
| `locus-polkit` | pure: helper line parser for every line kind, `g_strcompress` escapes (octal UTF-8) and a proptest that arbitrary bytes never panic; identity resolution (current user first, group members, unknown accounts dropped) and `getent` line parsing; `session` tables: prompt and success, failure retry with shake and cleared field, PAM error kept, Enter before the prompt, a helper ending on its own, Esc, `CancelAuthentication` of the shown and of a queued request, queue order, Tab cycling, pulses, no users; command line from details; hand-off protocol check. Helper transport against a fake helper on `UnixStream::pair` and a spawned `sh` helper. End-to-end: the real binary against a headless compositor with two outputs, a private `dbus-daemon` as system bus with a fake polkit authority and logind served by zbus, and a fake helper socket: registration with the logind session, an overlay on both outputs, a wrong then right password typed as evdev keys, Esc and `CancelAuthentication` with a queued request, a caller other than polkit refused, an agent already registered exiting 3. Compositor side: `layer_focus.rs` (bindings reach the prompt, layout switch still runs). By hand on a TTY: `pkexec`, `systemctl`, two monitors, a fullscreen window |
| `locus-secrets` | pure: `prompts` tables (unlock, wrong then right, Esc, create refusing empty and mismatched passwords, a failure kept on the card, queue order, a session lock dismissing every card); crypto: Argon2id against RFC 9106, fixed-cost key stability, refused and bounded costs, AEAD opening only unchanged data, HMAC known answer; file format round trip, associated data, foreign and future versions, unbounded costs, proptests that arbitrary bytes and any damaged byte never panic; keyring search unlocked and locked alike (also after changed attributes), wrong password, lock wiping, `replace`, any flipped byte failing to unlock; store: keyrings and aliases across a reopen, a corrupt file left byte for byte, names from labels, path-escaping names refused; fs: a failed write leaves the old file, `0700` directory, data-home path; sessions: DH against a fixed peer with checked-in keys, left padding, degenerate peer keys, AES-CBC against SP 800-38A, plain, `NotSupported`. D-Bus against a private `dbus-daemon` with a zbus client and a fake prompt driver: store, lookup, lock, unlock and clear; the `GetSecret` reply's signature in the raw header bytes (zbus parses `oayays` and `(oayays)` alike, so a typed round trip cannot see the difference); a DH session; `Prompt` from another connection refused; an owner on the bus left alone; an activatable fake provider winning in `Auto` (never activated) but not in `Always`; the binary giving way with exit 3; the binary not dumpable (`/proc/<pid>/status`). End-to-end: the real binary against a headless compositor (wrong then right password typed as evdev keys, Esc). Argon2 runs with small costs in tests (the header carries them). Compositor side: `client_supervisor.rs` (as the other clients; autostart held until `ready`, held 1 s by a silent client, released at once when it exits, not held when off, missing or disabled, not run again on a restart; IPC and frames served during the wait), `session_lock.rs` (lock subscribers hear lock and unlock). By hand: see the plan |
| `locus-greeter` | pure: `login` tables (success, wrong then right password, notes answered empty, two questions, Enter before the prompt, Tab during a check, a late reply of a cancelled attempt, a session that does not start, a failure before any answer, accounts without a password, a closed socket); messages against `greetd-ipc(7)`, split and joined frames, an oversized length, a proptest that arbitrary bytes never panic, an encode buffer that never grows for a full password of escaped characters; users by uid range, shell and order; the session path refused for characters a shell reads. End-to-end: a headless compositor in greeter mode starts the real binary against a fake greetd and a fake `getent`: Tab, wrong then right password typed as evdev keys, the request sequence, the session command and environment, the compositor returning without an error; no users failing it. Compositor side: `client_supervisor.rs` (exit 0, exit 3, a missing binary, three quick exits, a late crash). Config side: `for_greeter` of a config that sets everything. By hand: see the plan |
| `locus-lock` | pure: `unlock` tables (success, wrong then right password, empty Enter, Enter before the prompt, success before the lock, messages, two questions, accepted without a question, a failure before any answer, the check dying idle, checking and before it was ready, Esc only for a slow check); check messages round-trip, split and oversized frames, a proptest that arbitrary bytes never panic, the conversation of each attempt, the screen leaving during one; the parent's handle against `sh` scripts; the clock at midnight and at a DST change. libpam itself with service files in a tempdir (`pam_start_confdir`): `pam_permit`, `pam_deny`, `pam_unix` asking, `pam_echo`, a missing service and module; its callback called directly: answers, giving up, a panic, a NUL, an unknown message. End-to-end: a headless compositor with two outputs starts the real binary with a stand-in check: wrong password, the locker killed while locked, the right password in the restarted one, a second lock; a check that fails leaving the session unlocked; the real check starting and refusing a wrong password; the maze moving on both outputs, `F2` hiding and showing it without typing, a hidden start. Compositor side: `session_lock.rs` (outputs off, turned off and unplugged while locking, `lock_changed` timing, layout bindings), `client_supervisor.rs` (every way the locker can end). Paint snapshots in `locus-prompt`. By hand: see the plan |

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
`perf report`), the `perf script -F +srcline` output and the collapsed
stacks (`.folded`) beside it. `--all` in place of the bench profiles
every bench; `--hot` adds `<stem>.hot.md`, the 15 functions with the
most self time and their share (source lines dropped, so a function's
samples add up); `--timings` first runs the bench without perf into
`<stem>.divan.txt`, so sampling does not skew its divan times.
`cargo xtask profile compare <base-dir> <head-dir> [--out dir]` writes
a differential flamegraph (`inferno-diff-folded`) per bench recorded in
both and a Markdown report: divan medians base against head with the
change, then head's hot functions.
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

Last profile: 2026-12-11 (3dc6066)

`Last profile: YYYY-MM-DD (<commit>)` records the date and the head
commit of the last `Profile` run whose numbers were read; the workflow's
default base (`last`) is that commit. Set it after each such run, with
the actuals below (a record-only edit).

### Budgets

Medians of the `Profile` run 48779170161 (2026-12-11, `3dc6066`, Hetzner
`ccx23`, 4 dedicated vCPUs). Two servers of that type differed by up to
10 % on unchanged code, so compare numbers from one run only.

| Budget | Actual | Where |
|---|---|---|
| `resolve` under 5 µs at 1000 rules | 0.23 µs unmatched, 0.26 µs indexed | bench |
| `arrange` under 50 µs at 500 windows | Grid 4.73, Scroll 2.56, Stack 0.57 µs | bench |
| `wm::handle` under 20 µs per event over the seed logs | 1.2, 2.2 and 1.8 µs (layout-animation, outputs-scratchpads-dialogs, window-churn) | bench |
| Frame plan and element build under 1 ms p99 at 20 windows | `build_us` not measured yet | live, `locusctl debug frames` |
| — | `frame` bench at 5 / 20 / 50 windows: 59.4 / 233.9 / 602.2 µs; headless, clients' share included, no element build | bench |

Live before the split of the frame time (2026-12-11, udev, i3-6100T, HD
530, `powersave`, load average 12 to 14, 4 layers): `cpu_us` p99 3.5 to
4.8 ms. That is wall time with rendering and waiting in it, so it says
nothing about the budget.

## Cloud runs

Change 055 moved the checks back to the cloud; releases stay local.

- **CI** (`.github/workflows/ci.yml`), on every push to `master` and
  every pull request, on an Ubicloud `ubicloud-standard-2` runner:
  deletes the runner image's unused toolchains (the first run left
  6.8 GiB of 82 GiB free without that), builds the dev image with buildx (layer cache in the Actions cache,
  scope `locus-dev`, written on `master` pushes), then runs `cargo xtask
  ci` with the nextest `ci` profile in it. That profile writes a JUnit
  report (`target/nextest/ci/junit.xml`), and `cargo xtask slow-tests`
  then fails the run when a pure-crate test took over half its limit
  in the `mutants` profile (see Hung tests below): cloud servers run
  tests slower than Ubicloud, and one over the limit stops a mutation
  run in its baseline. `ci/compose.yml` swaps the
  named volumes for bind mounts under `~/locus-ci`, which the workflow
  restores from the Actions cache and, on `master` pushes, saves
  without the incremental dirs. A newer push cancels a pull request's
  run, never a `master` one. No secrets.
- **Hetzner servers** for the heavy runs, created per run and deleted
  after it by `ci/hetzner.sh` with the pinned `hcloud` CLI, from
  GitHub-hosted `ubuntu-slim` control jobs (`up`, `down`): a server from
  Hetzner's `docker-ce` image, labelled `locus-ci=true`, `run=<run id>`
  and `deadline=<epoch>` (two minutes before its first billed hour
  ends), behind the
  `locus-ci` firewall (no inbound rules, so nothing reaches it) and
  with the `locus-ci` SSH key, whose private half nobody holds, so
  Hetzner mails no root password. Its cloud-init user data starts one
  pinned GitHub Actions runner from a just-in-time config (one job,
  labelled with the server's name, useless after it), as a `runner`
  user with UID 1001 like Ubicloud's, so image layers match. `up` waits
  up to 5 minutes for the runner to come online, else deletes the
  server; `down` runs after the job whatever its result and deletes
  the server and the runner registration. The `Hetzner reaper`
  workflow, every 3 hours, deletes `locus-ci` servers past their
  deadline (`dry-run` input to list only). The image layer cache of
  these runs is the Actions cache scope `locus-dev-hetzner`.
- **Server types** are chosen from live prices when a run starts
  (`ci/hetzner.sh types <kind>` lists them): `mutants` takes the x86
  type with the lowest net price per vCPU-hour, at least 1 GiB per
  vCPU and 8 or more vCPUs (more vCPUs first on a tie); `profile`
  takes the cheapest x86 type with 4 dedicated vCPUs, so timings do
  not share cores. Only types and locations at or under the
  workflow's `max-price` (EUR per hour net; 0.05 for mutants, 0.15 for
  profiling) are tried, best first, in each location the type is
  orderable in. When all of them are sold out, `up` waits a minute and
  tries again, 5 times, then fails without creating a server; it never
  falls back to a dearer type. The first run (2026-11-29) found `cx53`
  and `cx43` sold out everywhere and, without a cap, took `cpx62` at
  0.177 EUR/h, 3.7 times `cx53`.
- **Cost cap per run.** Hetzner bills every started hour. A mutation
  run goes on until it is done; `max-cost` (EUR net per run, default
  0.80, under $1 with VAT) bounds it instead of a fixed time: `up`
  gives each candidate type `floor(max-cost / hourly)` started hours,
  at most 24, and skips a type that cannot afford one. The job timeout
  is those hours × 60 − 10 minutes (runner start up to 5, `down` 1),
  a guard against a hung run; the reaper deadline sits two minutes
  before the last paid hour ends, and the reaper runs every 3 hours,
  so a stray server can cost up to 3 more hours. `down` deletes the
  server as soon as the job ends and first writes `Server cost: N h ×
  P EUR/h = C EUR net` (server type only, not the IPv4 address) to the
  job summary (`ci/hetzner.sh cost`). Profiling runs keep one billed
  hour (`up <name> profile 1`).
- **Mutants** (`mutants.yml`, manual dispatch). A `ci-passed` job
  runs first (`ci/hetzner.sh ci-passed <commit> 45`, the workflow token
  with `actions: read`): it goes on when the newest `CI` run of the
  dispatched commit succeeded, waits while it is queued or running (up
  to 45 minutes, polled every 30 s, job timeout 50), and fails when it
  failed, was cancelled or does not exist, so no server is created for
  a commit that would fail cargo-mutants' baseline. `up` needs it;
  `down` is skipped when `up` never ran. Scope `changed`
  (`--changed-since last`), `full` or `diff` (`--in-diff` against
  `base`), server type (`auto` or a name), `max-price` and `max-cost`. The job runs
  `make mutants`, so the memory cap and disk checks apply unchanged,
  uploads `mutants.out/` and puts `cargo xtask mutants-summary` (per
  crate: missed, timed out, caught, unviable, then the missed ones) in
  the job summary with the `Last run:` line to record. One run at a
  time.
- **Due check** (`mutants-due.yml`, Mondays): `cargo xtask mutants-due`
  on an `ubuntu-slim` runner; when a run is due it opens, or updates,
  one issue "Mutation run due". It starts nothing.
- **Profiling** (`profile.yml`, manual dispatch): base (default `last`,
  the commit of `Last profile:` in the dispatched commit's copy of this
  file) and head, resolved to commits in `up`, which fails before
  creating a server when `last` is the head commit itself; a base typed
  by hand is always accepted, the same commit for a noise run included.
  Both are checked out side by side on one server with
  `kernel.perf_event_paranoid` set to 1, each profiled with `cargo
  xtask profile --all --hot --timings` (or one bench) in its own
  compose project, then `profile compare`; the report goes to the job
  summary, the flamegraphs, differential flamegraphs, hot tables and
  divan output to the artifact. It reports and never fails on a
  slowdown: cloud timings are too noisy to gate on. Base must already
  have `--hot` and `--timings`.
- **Secrets**: `HCLOUD_TOKEN` (Hetzner project API token, read and
  write) and `RUNNER_TOKEN` (fine-grained, Administration: write on
  this repository only, for just-in-time configs and runner clean-up).
  Only the `ubuntu-slim` control jobs see them, with no third-party
  action; the Hetzner jobs see neither. CI needs the Ubicloud GitHub App
  installed for the repository.

## Mutation testing

Last run: 2026-12-11 (3dc6066)

`Last run: YYYY-MM-DD (<commit>)` records the date and the commit of
the last full or `changed` run; `cargo xtask mutants-due` and
`--changed-since last` read it. A line without a commit counts every
pure crate as changed.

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
- Changed crates: `make mutants ARGS="--changed-since <rev>"` mutates
  every pure crate with a commit since `<rev>` in full (`last`: the
  commit of `Last run:`); nothing runs when none changed.
  `--in-diff` would miss mutants that a removed or weakened test now
  lets through elsewhere in a crate.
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
  baseline run (about 110 s), stays as the backstop. A test over its
  limit in the baseline stops the whole run, so `CI` keeps every
  pure-crate test within half of it (`cargo xtask slow-tests`, which
  reads the limits from `.config/nextest.toml` and accepts only
  `package(..)` and `binary(..)` override filters joined by `&`).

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
