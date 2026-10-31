# Change 022 Implementation Plan — Profiling and optimization

Change request: make profiling Locus a single command, measure where
the compositor, `locus-bar` and `locus-wallpaper` spend CPU time and
memory, and optimize what the measurements show. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[testing.md](../../architecture/testing.md) (benches),
[compositor.md](../../architecture/compositor.md) (frame statistics),
[workspace.md](../../architecture/workspace.md) (profiles, dev image)
and the budgets of [step 16](../steps/16-hardening.md#budgets).

## Scope recap

- **Profiling tooling.** `perf` and `inferno` in the dev image; a
  `profiling` Cargo profile (release with line tables, not stripped);
  `cargo xtask profile <bench> [filter]` records a bench binary with
  `perf` and writes a flamegraph SVG; `make profile` runs it in a
  compose service allowed to use perf events, or records on the host
  when perf events do not work in the container. `make stage PROFILING=1`
  builds the staged binaries (and the config crate) with line tables so
  a real session can be recorded with the host's `perf`.
- **Missing measurement.** The frame CPU budget (< 1 ms p99 at 20
  windows) was never measured. A `locus-compositor` bench drives the
  headless backend with 20 test clients committing every frame, and the
  real session is measured by hand with `locusctl debug frames`.
- **Baseline.** Every bench, the new frame bench, idle CPU and RSS of
  `locus`, `locus-bar`, `locus-wallpaper` over 5 minutes, frame
  statistics at 20 windows idle and animating, flamegraphs of each.
- **Release profile.** The workspace and the config crate build with
  Cargo's default release profile (no LTO, 16 codegen units). Thin LTO,
  fat LTO and `codegen-units = 1` are measured; the chosen one goes
  into the workspace `Cargo.toml`, `config-template/Cargo.toml` and
  `~/.config/locus`.
- **Optimizations.** Hotspots from the baseline are listed in a
  findings table and shown for approval before any code changes; the
  approved ones are fixed here, each with before/after numbers. No
  behaviour changes: the replay suite, snapshots and tests stay as
  they are.

Out of scope:

- GPU time: frame statistics measure CPU only; GPU timer queries are
  their own change.
- `target-cpu=native`: the release tarball must run on any x86_64.
- An in-process profiler (`tracing-tracy`, `tracing-chrome`): new
  dependencies in every binary for what `perf` does from outside.
- Build-time optimization of `make ci`: done in change 018.
- Findings too large for this change (a new data structure in a pure
  crate, renderer redesign): listed in the deferral table and planned
  as follow-up changes.

## Sources of truth

- `perf-record(1)`, `perf-script(1)`; `inferno` (`inferno-collapse-perf`,
  `inferno-flamegraph`); `perf_event_paranoid` and `CAP_PERFMON`
  (Linux `Documentation/admin-guide/perf-security.rst`); Docker's
  default seccomp profile for `perf_event_open`.
- Cargo book: profiles (`inherits`, `lto`, `codegen-units`, `debug`,
  `strip`), `CARGO_PROFILE_<name>_<key>` environment overrides.
- Existing benches: `crates/{locus-rules,locus-layout,locus-wm,locus-render}/benches/`,
  `cargo xtask bench` (`xtask/src/main.rs`).
- Frame statistics: `crates/locus-compositor/src/frame_stats.rs`,
  `locusctl debug frames`.
- Headless test clients: `crates/locus-compositor/tests/damage.rs`
  and its `test-support` API, which the frame bench reuses.
- `Makefile` (`stage`), `docker-compose.yml`, `docker/dev/Dockerfile`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Profiler | `perf` (Debian `linux-perf`) in the dev image, `--call-graph dwarf` | Samples any binary unchanged, from outside; no code or dependency in Locus. Dwarf unwinding works without frame pointers in dependencies. |
| Flamegraphs | `inferno` installed with `cargo binstall` in the image, pinned like `cargo-nextest` | A tool, not a workspace dependency; `deps-check` already reports image tools. |
| Perf in the container | New compose service `profile` extending `dev` with `cap_add: [PERFMON]` | `dev` keeps no extra capability; only `make profile` gets it. |
| Perf on the host when the container cannot | `make profile` first runs `perf record` in the `profile` service; when it fails to open perf events, it falls back to the host: the container builds the bench and copies its binary to `profile/bin/`, the host's `perf record` and `perf script` write `profile/<name>.perf`, and the container turns that into the SVG with `inferno`. The fallback prints that it records on the host and why | No `seccomp=unconfined` or `SYS_ADMIN` on any container. The host needs only `perf` (Arch `perf`); building and flamegraphs stay in the container. |
| Profiling profile | `[profile.profiling]` in `.cargo/config.toml`: `inherits = "release"`, `debug = "line-tables-only"`, `strip = "none"` | Same code as release, with file:line in stacks; beside the dev profile so `xtask template` sees it too. |
| `cargo xtask profile` | `profile <bench> [filter] [-- perf args]`: builds the bench with `--profile profiling`, runs it under `perf record`, writes `profile/<bench>[-<filter>].svg` and keeps `perf.data` beside it. `--build-only` copies the bench binary to `profile/bin/` and prints its command line; `--flamegraph <file.perf>` only renders an SVG from `perf script` output. Both are what the host fallback calls | One command per hotspot; output in the gitignored `profile/`, which the host sees through the checkout mount (the `target` volume it does not). |
| Real-session profiling | `make stage PROFILING=1` sets `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` and `CARGO_PROFILE_RELEASE_STRIP=none` for both builds; recorded with the host's `perf record -g --call-graph dwarf -p <pid>` from a TTY session | The installed `locus` is the config crate's binary, built outside the workspace; environment overrides reach it without editing it. Manual, as udev runs only on the host. |
| Frame bench | `locus-compositor/benches/frame.rs` (divan): headless compositor, 5/20/50 clients, each committing a damaged buffer, measuring `dispatch` plus one frame; feature `test-support` for the bench | Puts a number on the frame budget without a GPU; headless records layers, so it measures Locus's CPU side, not GL. |
| Release profile | Measured in Phase C: default, `lto = "thin"`, `lto = "fat"`, each with `codegen-units = 1`. Chosen: the fastest one whose `make stage` cold build stays under 2× today's; ties go to thin LTO | Runtime gain against the cost of every `make stage` and config rebuild. `panic = "unwind"` stays (VT restore on `Drop`). |
| Where the release profile lives | Workspace `Cargo.toml` and `config-template/Cargo.toml` (and `~/.config/locus/Cargo.toml` by hand) | The config crate is its own workspace root; `make stage` builds it from `/config`, so neither the workspace `Cargo.toml` nor `.cargo/config.toml` reaches it. |
| Optimizations | Phase D lists findings (share of samples or budget missed, proposed fix, size); only the approved ones are implemented in Phase E | A plan cannot name hotspots before they are measured; the checkpoint keeps the code part under review. |
| What counts as a finding | A function or call path over 5% of samples in a scenario, a missed budget, idle CPU above 0.1% of a core, or an allocation per frame or per event that can be hoisted | Below that, fixes cost more review than they save. |
| New dependencies | None in the workspace | `perf` and `inferno` are image tools. |
| Version | Patch `0.5.8`, untagged | Tooling and performance, no config API, CLI, IPC or behaviour change. The template's release profile uses no new API, so no tag is due. |

## Files created / modified

- `docker/dev/Dockerfile`: `linux-perf`, `inferno` via `cargo binstall`.
- `docker-compose.yml`: `profile` service.
- `.cargo/config.toml`: `[profile.profiling]`.
- `Cargo.toml`: `[profile.release]` (Phase C), version.
- `config-template/Cargo.toml`: `[profile.release]` (Phase C).
- `xtask/src/profile.rs` (new), `xtask/src/main.rs`: `profile` command
  and help.
- `Makefile`: `profile` target, `PROFILING=1` in `stage`.
- `.gitignore`: `profile/`.
- `crates/locus-compositor/benches/frame.rs` (new),
  `crates/locus-compositor/Cargo.toml` (`[[bench]]`, `divan` dev-dependency).
- Phase E: the files of the approved findings, named in the Deviations
  table when they land.
- `docs/architecture/testing.md` (frame bench, profiling),
  `docs/architecture/workspace.md` (profiles, image tools, `profile`
  service), `docs/architecture/compositor.md` (measured frame budget),
  `docs/roadmap.md`, `CHANGELOG.md`.

## Phase A — Profiling tooling

Image with `perf` and `inferno`; `profile` service; `profiling`
profile; `cargo xtask profile` with `--build-only` and
`--flamegraph`; `make profile` with the host fallback; `make stage
PROFILING=1`. Checked: `make profile ARGS="resolve"` writes a
flamegraph naming `locus_rules` functions with file:line, once through
the container and once forced through the host path (`PROFILE_HOST=1`).

## Phase B — Frame bench and baseline

Frame bench. Then, on the reference machine (step 16's, same governor,
three runs, divan medians):

- `cargo xtask bench` for every bench, the frame bench included.
- Flamegraph of each bench.
- By hand from a TTY session (`make stage PROFILING=1` + install):
  `locusctl debug frames` at 20 windows idle and while switching
  workspaces; idle CPU and RSS of `locus`, `locus-bar`,
  `locus-wallpaper` over 5 minutes (`/proc/<pid>/stat`, `status`);
  `perf record` of each for 30 s idle and 30 s of workspace switching.

Numbers go in Status; flamegraphs stay local.

## Phase C — Release profile

Cold `make stage` time, binary sizes and the bench and frame-bench
medians for each candidate profile. Apply the chosen one to the
workspace, the template and `~/.config/locus`; `make ci` and the
template check green.

## Phase D — Findings (checkpoint)

A findings table in this plan's Status (scenario, function or path,
share, proposed fix, estimated size) shown for approval. Nothing in
Phase E starts before it.

## Phase E — Optimizations

One approved finding at a time: fix, before/after numbers of the bench
or scenario that found it, tests and replay suite unchanged. A diff
mutation run (`git diff master > mutants.diff`, `cargo xtask mutants
--in-diff mutants.diff`) when a fix rewrites a large part of a pure
crate; its missed mutants get tests here.

## Phase F — Docs

`testing.md`, `workspace.md`, `compositor.md`, step 16's budgets
measured in `compositor.md` (not in the step plan, which is a record),
changelog, roadmap, Status.

## Tests

- xtask unit tests: `profile` argument parsing (bench, filter,
  passthrough args, `--build-only`, `--flamegraph`), output path
  naming, an unknown bench rejected with the list of known ones.
- Frame bench builds in `make ci` (clippy over all targets) and runs
  under `cargo xtask bench`.
- Every optimization: existing tests, replay suite and `insta`
  snapshots pass unchanged; a new test where a fix adds a branch the
  existing ones do not cover.
- `make ci` green; test count only grows.
- Manual: real-session numbers of Phase B repeated after Phase E.

## Definition of done

- `make profile` and `make stage PROFILING=1` work; flamegraphs show
  file:line.
- Frame CPU p99 at 20 windows measured (bench and real session) and
  recorded against the 1 ms budget.
- Release profile chosen with numbers; template and `~/.config/locus`
  build with it.
- Approved findings fixed with before/after numbers; the rest in the
  deferral table.
- `Cargo.toml` at `0.5.8`; `CHANGELOG.md` `## [0.5.8] - <date>
  (untagged)` with `### Added` (`cargo xtask profile`, `make profile`,
  `make stage PROFILING=1`, frame bench) and `### Changed` (release
  profile, each optimization users can notice).
- Docs updated; roadmap row `done`.

## Open risks to watch during implementation

- `perf_event_open` in Docker: needs `CAP_PERFMON` and a host
  `kernel.perf_event_paranoid` ≤ 2; the seccomp profile may still
  block it. Then `make profile` records on the host (Decisions); the
  host needs `perf` installed, and `make profile` says so when it is
  missing.
- Host fallback runs a binary built in the Debian container: it links
  the image's libraries (libwayland, gbm, libdisplay-info 0.3 built in
  the image). Arch ships the same sonames, usually newer; a bench that
  fails to load is reported with the missing library, and the pure
  benches (rules, layout, wm, render) link none of them.
- Dwarf call graphs make large `perf.data` (hundreds of MB for 30 s);
  `xtask profile` limits frequency (`-F 999`) and keeps data under
  `profile/`, swept by the user.
- Bench noise: `schedutil` frequency changes; three runs and medians,
  same machine, compared only with each other.
- The headless frame bench skips GL; a real-session number can be far
  above it. Both are recorded, and udev frames carry no damage share.
- Fat LTO may make `make stage` and the config rebuild after every
  `locus` update slow enough to hurt; the 2× limit decides.
- An optimization that changes iteration order (hash maps, sorting)
  can change effect order: the replay suite's checkpoints catch it.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| Version `0.5.8` | `0.5.11` | Changes 024, 020 and 023 landed first and took `0.5.8` to `0.5.10`. |
| No new dependency in the workspace | `rustc-demangle` (xtask only) | Rust symbols are v0-mangled and the image's perf 6.12 does not demangle them; xtask rewrites `perf script` output before `inferno`. Recorded in `workspace.md`. |
| `perf record -g --call-graph dwarf` | `-F 999 --all-user --call-graph dwarf --user-callchains`, bench run with divan's `--min-time 1` | With `kernel.perf_event_paranoid` 2, the dev user (no effective `CAP_PERFMON`; the compose capability only lets Docker's seccomp allow `perf_event_open`) and the host user may sample user space only, and any kernel call chain fails. Default divan runs gave ~70 samples per bench. |
| Flamegraph frames carry file:line | `function @ file.rs:line` from `perf script -F +srcline`, joined by xtask | `inferno` drops a parenthesised suffix as C++ arguments. |
| Host fallback copies the container-built binary | Built with the checkout mounted at its host path (`/home/dev/target/host-path`), linked with `-z separate-code`, also for `make stage PROFILING=1` | Benches find fixtures through `env!("CARGO_MANIFEST_DIR")`, which must exist on the host. rust-lld packs read-only and code segments into shared file pages; the host's perf 7.3 (libdw) then records no stacks ("address range overlaps an existing module"), and perf 6.12 in the image cannot read 7.3's `perf.data`. |
| Frame bench reuses the `test-support` API | Includes `tests/common/mod.rs` through `#[path]`; `Client::pump` added there (reads what arrived without a roundtrip) | The harness clients are what the integration tests use; a roundtrip per frame would measure the harness. |
| `cargo xtask bench` over the pure crates | Also `locus-compositor` (the frame bench) | Planned in Tests; the bench list in `xtask` needed it. |
| Phase E: finding 3 deferred, 4 and 5 skipped | All five fixed | The maintainer approved every finding. |
| Finding 1: a set of the scene's ids built per build | A cursor walks the last frame against the scene in order; out-of-order windows that still animate are looked up in a set filled at most once per frame. `Planner::drawn` split out of `build` (clippy's 100-line limit) | The set alone made `plan build` at 10 windows 28% and its animating case 41% slower than before. |
| Phase E benches as listed | `plan build_animating` added (every window animating towards its frame); new tests: the hasher (`locus-core`), the merge (`locus-rules`), a reordered scene with a ghost (`locus-render`) | The existing `plan` bench has no animations, so it never reached the path finding 1 changed. |
| Phase C: about 30 to 60 min per candidate | 3 to 7 min per cold build, all four measured in one run | The estimate was wrong; the run was capped at 90% of host CPUs and memory without swap (`docker run --cpus --memory`), so the numbers are the same for every candidate. |

## Status

Implemented 2026-10-31 except Phase B by hand (real session from a TTY),
which needs the maintainer at the machine; its numbers and a repeat
after Phase E go here.

- Phase A done: `make profile` records in the `profile` service and,
  with `PROFILE_HOST=1`, on the host (perf 7.3); flamegraphs show
  demangled functions, about 90% with file:line.
- Phase B, benches: `cargo xtask bench` three times on the reference
  machine (Xeon E5-2630 v4, `schedutil`), median of the three divan
  medians, Cargo's default release profile:

  | Bench | Median |
  |---|---|
  | frame commit_all 5 / 20 / 50 windows | 105 µs / 370 µs / 931 µs |
  | arrange grid / scroll / stack, 500 windows | 13.4 µs / 5.58 µs / 1.68 µs |
  | plan build 10 / 100 windows | 0.60 µs / 7.94 µs |
  | resolve unmatched / indexed / app ids only, 1000 rules | 562 ns / 666 ns / 69.9 ns |
  | handle seed logs (per log) | 1.32 to 2.38 ms; recorded 1.16 to 2.63 ms |

  Top self time in the flamegraphs: `Planner::build` 42% and
  `Scene::item` 29% at 100 windows; `handle`: `arrange` 11%,
  `State::observe` 8%, SipHash of `WindowId` keys about 14%; `resolve`:
  SipHash of the app id about 14%, a `Vec` collected per call 5.6%;
  frame: flat (wayland dispatch 4.8%, smithay surface locks 3%, the
  headless layer diff 3%).
- Phase C done. One run, capped at 18 of 20 CPUs and 90% of memory,
  each candidate in its own empty target dir; cold `make stage` is the
  workspace install plus the config crate's `cargo test --release` and
  `cargo build --release`; benches are the median of three runs'
  divan medians.

  | Profile | Cold stage (workspace + config) | `locus` / `locus-bar` / `locus-wallpaper` |
  |---|---|---|
  | default | 186 s (113 + 73) | 18.2 / 15.3 / 6.1 MB |
  | `lto = "thin"` | 186 s (108 + 78) | 17.8 / 14.3 / 5.4 MB |
  | thin, `codegen-units = 1` | 282 s (153 + 129), 1.52× | 14.3 / 11.4 / 4.3 MB |
  | `lto = "fat"`, `codegen-units = 1` | 389 s (198 + 191), 2.09× | 12.4 / 10.3 / 3.9 MB |

  | Bench median | default | thin | thin, cgu 1 | fat, cgu 1 |
  |---|---|---|---|---|
  | frame 20 / 50 windows | 372 / 925 µs | 364 / 720 µs | 350 / 785 µs | 332 / 852 µs |
  | handle seed logs | 1.21 to 2.22 ms | 1.26 to 2.14 ms | 1.06 to 1.69 ms | 1.06 to 1.81 ms |
  | plan build 100 | 7.51 µs | 8.07 µs | 6.31 µs | 8.24 µs |
  | arrange grid 500 | 12.3 µs | 13.7 µs | 13.0 µs | 13.3 µs |
  | resolve app ids only / indexed, 1000 rules | 55 / 543 ns | 60 / 733 ns | 49 / 730 ns | 48 / 651 ns |

  Chosen: thin LTO with `codegen-units = 1`. Fat LTO misses the 2×
  build limit; thin alone gains next to nothing. `resolve` with 1000
  rules is about 35% slower than with the default profile (0.2 µs, once
  per mapped window), as with every LTO candidate; Phase E more than
  wins it back. Applied to `Cargo.toml`, `config-template/Cargo.toml`
  and `~/.config/locus/Cargo.toml`. The frame bench at 50 windows is
  bimodal (650 to 930 µs within one build) and is not compared.
- Phase D: findings, all approved.

  | # | Scenario | Function or path | Share | Fix |
  |---|---|---|---|---|
  | 1 | plan build, 100 windows | `Scene::item` per window of the last frame, O(n²) | 29% | In-order cursor, lazy set (Deviations) |
  | 2 | handle, every seed log | SipHash on `WindowId` keys | about 14% | `locus_core::hash::FastMap`/`FastSet` in the wm, `AnimationSet`, the render caches |
  | 3 | handle, every seed log | `State::observe` twice per event | `arrange` 11%, `observe` 8% | The after-observation is kept as the next `before`; debug builds recompute and assert equal |
  | 4 | resolve, 1000 rules | SipHash of the app id | about 14% | `FastMap` for the rule index |
  | 5 | resolve | `Vec` of candidates per call | 5.6% | Ascending merge of the three sorted lists |
  | 6 | frame, 20 windows | flat | — | none |

- Phase E done. Release profile chosen above, median of three runs
  before and after:

  | Bench | Before | After | Change |
  |---|---|---|---|
  | handle layout-animation / outputs-scratchpads-dialogs / window-churn | 1060 / 1065 / 1954 µs | 621 / 794 / 1004 µs | −41% / −25% / −49% |
  | handle recorded, same logs | 1031 / 1253 / 2059 µs | 641 / 781 / 1305 µs | −38% / −38% / −37% |
  | plan build 10 / 100 | 0.551 / 7.48 µs | 0.507 / 3.73 µs | −8% / −50% |
  | plan build_animating 10 / 100 (A/B against the old planner) | 1.06 / 12.2 µs | 1.01 / 8.96 µs | −5% / −27% |
  | resolve unmatched / indexed / app ids only, 1000 rules | 623 / 741 / 63 ns | 515 / 618 / 44 ns | −17% / −17% / −31% |
  | frame 5 / 20 windows | 94.0 / 346 µs | 81.1 / 286 µs | −14% / −17% |

  Tests, replay suite and snapshots unchanged and green; the debug
  check of the kept observation passed over the whole suite.
- Frame budget: the headless frame at 20 windows takes 0.29 ms of the
  1 ms; the real session is Phase B by hand.
- No diff mutation run yet: due for the new `locus-core::hash` module,
  runs only after approval.

| Deferred | Why | Where it would go |
|---|---|---|
