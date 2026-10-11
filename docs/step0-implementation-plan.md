# Step 0 Implementation Plan — Scaffolding

Detailed plan for the workspace scaffolding step per
[implementation-plan.md](implementation-plan.md). Background:
[ARCHITECTURE.md](ARCHITECTURE.md) sections 2 (workspace layout, DAG,
workspace-wide settings), 13 (errors), 14 (testing) and 17 (build order).

## Scope recap

Step 0 = Cargo workspace root, `rust-toolchain.toml`, `deny.toml`, twelve
empty member crates wired per the dependency DAG, `xtask`, CI skeleton.
No domain code: every crate body is empty apart from crate attributes. The
existing dev container (`docker/dev/Dockerfile`, `docker-compose.yml`,
`Makefile`) stays the local entry point and gets routed through `xtask`.

Out of scope: `config-template/` (step 7, needs `locus::run`),
`xtask run-nested` (step 8, needs the winit backend), Cargo features on
`locus-compositor` (step 8), any third-party dependency other than what
`xtask` itself needs.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Toolchain / MSRV | `rust-toolchain.toml` pins `1.99.0` (same as `docker/dev/Dockerfile`); `rust-version = "1.99"` in `[workspace.package]`, bumped together with the pin. ARCHITECTURE.md's `1.90` is updated. | Resolver 3 is MSRV-aware: with `rust-version = "1.90"` Cargo would pick older dependency versions to stay 1.90-compatible while nothing actually tests 1.90. Locus is an application; a separate MSRV can be introduced for `locus-ipc` if it is ever published for third parties. |
| License | Dual `MIT OR Apache-2.0` as ARCHITECTURE.md says: rename `LICENSE` → `LICENSE-MIT`, add `LICENSE-APACHE`. | Current `LICENSE` is MIT-only, contradicting the architecture doc. Alternative: set `license = "MIT"` and fix the doc instead. |
| DAG enforcement | `cargo xtask deps`: checks `cargo metadata` against an allowed-edge table plus a forbidden-crate list for pure crates; runs inside `xtask lint`. | Cargo only rejects cycles. `locus-layout → locus-rules` or `locus-wm → smithay` would compile fine; ARCHITECTURE.md's "DAG is a compile error" claim only holds with this check. |
| Internal edges | Declared now as path deps (table below). No `config → ipc` edge, `compositor → render` edge present, no `locus → locus-bar` edge. | DAG drawing is ambiguous on the first two; `frame.rs` in the compositor builds `locus-render` elements; the bar is a separate process spawned by binary name, not linked. |
| CI runner | GitHub Actions on native `ubuntu-latest`, toolchain from `rust-toolchain.toml`, tools via `taiki-e/install-action`. Not the dev image. | Step 0–7 crates need no system libraries; native is faster and cacheable. System packages get an `apt` step in step 8 when Smithay arrives. |
| tokio | Banned in `deny.toml` `[bans] deny`. | ARCHITECTURE.md §9/§12: no tokio in the compositor or the bar; easier to enforce than to remember. |
| `xtask` shape | Plain `std::env::args` dispatch, `anyhow` + `cargo_metadata`, no `clap`. | Six subcommands; argument parsing does not justify a dependency. |

## Files created

```
Cargo.toml                    workspace root
Cargo.lock                    committed (binaries in the workspace)
rust-toolchain.toml
deny.toml
clippy.toml
.cargo/config.toml            `cargo xtask` alias
.config/nextest.toml          `ci` profile
.github/workflows/ci.yml
LICENSE-MIT, LICENSE-APACHE   (per license decision)
crates/<12 crates>/Cargo.toml + src/lib.rs | src/main.rs
xtask/Cargo.toml, xtask/src/{main.rs, deps.rs}
```

Modified: `Makefile` (route through `xtask`), `docker/dev/Dockerfile`
(pin tool versions), `docs/ARCHITECTURE.md` (decisions above),
`docs/implementation-plan.md` (step 0 status).

---

## Phase A — Workspace root

### `Cargo.toml`

```toml
[workspace]
resolver = "3"
members = ["crates/*", "xtask"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.99"
license = "MIT OR Apache-2.0"
repository = "https://github.com/isemenkov/locus"
publish = false

[workspace.dependencies]
locus-core = { path = "crates/locus-core" }
locus-layout = { path = "crates/locus-layout" }
locus-rules = { path = "crates/locus-rules" }
locus-anim = { path = "crates/locus-anim" }
locus-wm = { path = "crates/locus-wm" }
locus-config = { path = "crates/locus-config" }
locus-ipc = { path = "crates/locus-ipc" }
locus-render = { path = "crates/locus-render" }
locus-compositor = { path = "crates/locus-compositor" }
anyhow = "<current>"
cargo_metadata = "<current>"

[workspace.lints.rust]
unsafe_code = "deny"
missing_debug_implementations = "warn"
unreachable_pub = "warn"

[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "warn"
```

- `module_name_repetitions` from ARCHITECTURE.md is dropped: Clippy moved
  it to the `restriction` group, so enabling `pedantic` no longer turns it
  on and the `allow` is dead config. Doc updated.
- `publish = false` is required by `deny.toml`'s `allow-wildcard-paths`
  (path deps without a version count as wildcards).
- Third-party versions are filled with whatever is current at
  implementation time; later steps add entries only when a crate first uses
  them.

### `rust-toolchain.toml`

```toml
[toolchain]
channel = "1.99.0"
components = ["rustfmt", "clippy"]
profile = "minimal"
```

Matches the `rust:1.99.0-trixie` base image, so rustup inside the container
uses the preinstalled toolchain instead of downloading one.

### `clippy.toml`

```toml
allow-unwrap-in-tests = true
allow-expect-in-tests = true
```

Without this, `unwrap_used = "deny"` rejects every test that unwraps.

### `.cargo/config.toml`

```toml
[alias]
xtask = "run --package xtask --"
```

No `rustfmt.toml`: edition 2024 defaults.

---

## Phase B — Member crates

All crates: `version`/`edition`/`rust-version`/`license`/`repository`/
`publish` = `.workspace = true`, `[lints] workspace = true`.

| Crate | Kind | Workspace deps | `forbid(unsafe_code)` |
|---|---|---|---|
| `locus-core` | lib | — | yes |
| `locus-layout` | lib | core | yes |
| `locus-rules` | lib | core | yes |
| `locus-anim` | lib | core | yes |
| `locus-ipc` | lib | core | yes |
| `locus-wm` | lib | core, layout, rules, anim | yes |
| `locus-config` | lib | core, wm | yes |
| `locus-render` | lib | core, config | no (item-level `allow` + `// SAFETY:` later) |
| `locus-compositor` | lib | core, wm, config, render, ipc | no |
| `locus-bar` | bin | core, config, ipc | no (will touch FFI-backed libs) |
| `locus` | lib + bin | core, config, compositor | yes |
| `locusctl` | bin | core, ipc | yes |

- Pure crates' `src/lib.rs` contains only `#![forbid(unsafe_code)]`.
  Binaries get an empty `fn main() {}`.
- `locus` has `lib.rs` and `main.rs` both named `locus`; the bin gets
  `[[bin]] name = "locus" path = "src/main.rs" doc = false` to avoid
  `cargo doc`'s lib/bin output-filename collision warning.
- `locus-bar` starts as a plain bin. Splitting out a lib for paint
  snapshot tests is a step 11 decision.

---

## Phase C — `xtask`

`xtask/Cargo.toml`: deps `anyhow`, `cargo_metadata`; `[lints] workspace =
true`. Invokes tools through `std::process::Command` using `$CARGO`; a
missing tool (`cargo-nextest`, `cargo-deny`, `cargo-insta`) fails with the
install command in the message.

| Subcommand | Runs |
|---|---|
| `lint` | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then `deps` |
| `test` | `cargo nextest run --workspace` (profile from `NEXTEST_PROFILE`), then `cargo test --workspace --doc` (nextest does not run doctests) |
| `deny` | `cargo deny check` |
| `deps` | DAG check (below) |
| `snap` | `cargo insta review`, extra args passed through |
| `ci` | `lint`, `test`, `deny` in order; what CI and `make ci` run |

### `deps.rs` — DAG check

Input: `cargo_metadata::MetadataCommand::new().exec()`. Two checks, both
over **normal + build** dependencies only (dev-deps may pull `proptest`,
`insta`, test clients):

1. **Workspace edges:** every edge between workspace members must appear in
   a static `ALLOWED: &[(&str, &[&str])]` table equal to Phase B's
   table. An unlisted edge fails with `locus-layout -> locus-rules is not
   in the dependency DAG (docs/ARCHITECTURE.md §2)`. A listed-but-missing
   edge is fine (crates may not need every allowed dep yet).
2. **Pure-crate isolation:** for `core`, `layout`, `rules`, `anim`, `wm`,
   `config`, `ipc`, walk the resolved graph **transitively** and fail on any
   package matching the forbidden list: `smithay`, `calloop*`,
   `wayland-*`, `winit`, `tokio`, `zbus`, `pipewire*`, `libc`-backed I/O
   crates named explicitly as they appear (`nix`, `rustix`, `mio`). Error
   names the full path (`locus-config -> foo -> calloop`).

Core logic is a pure function `check(graph: &DepGraph) -> Vec<Violation>`
over a small owned graph type built from metadata, so it is unit-testable
without running Cargo.

---

## Phase D — `deny.toml`

```toml
[graph]
all-features = true

[advisories]
version = 2
yanked = "deny"

[licenses]
version = 2
allow = [
  "MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception",
  "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0",
]
confidence-threshold = 0.93

[licenses.private]
ignore = true

[bans]
multiple-versions = "warn"
wildcards = "deny"
allow-wildcard-paths = true
highlight = "all"
deny = [{ crate = "tokio", reason = "calloop only; see ARCHITECTURE.md §9, §12" }]

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

- `Unicode-3.0` is needed by `unicode-ident` (pulled by nearly every
  proc-macro); without it the first `serde` derive fails `deny`.
- GPL/LGPL/MPL are simply absent from `allow`, so they fail. Exceptions
  are added per crate under `[[licenses.exceptions]]` with a reason.
- `multiple-versions = "warn"` not `deny`: the Smithay/wayland ecosystem
  routinely carries duplicate versions; revisit once step 8 shows the real
  duplicate set.

---

## Phase E — CI and local entry points

### `.config/nextest.toml`

```toml
[profile.ci]
fail-fast = false
failure-output = "immediate-final"
```

### `.github/workflows/ci.yml`

Triggers: `push` to `master`, `pull_request`. `concurrency` group per ref
with `cancel-in-progress`. `CARGO_TERM_COLOR=always`. Three parallel jobs,
each: checkout, `rustup show` (installs the pinned toolchain),
`Swatinem/rust-cache`, then:

| Job | Extra setup | Command |
|---|---|---|
| `lint` | — | `cargo xtask lint` |
| `test` | `taiki-e/install-action` → `cargo-nextest` | `NEXTEST_PROFILE=ci cargo xtask test` |
| `deny` | `taiki-e/install-action` → `cargo-deny` | `cargo xtask deny` |

Action versions pinned to major tags, tool versions pinned explicitly.

### `Makefile`

`lint`, `test`, `deny` call `cargo xtask <cmd>` inside `$(DEV)`; add
`ci` and `snap` targets. `build`, `fmt`, `shell`, docker targets unchanged.

### `docker/dev/Dockerfile`

`cargo binstall` currently installs latest `cargo-nextest`, `cargo-deny`,
`cargo-insta`. Pin each to the same version CI installs
(`cargo-nextest@x.y.z` etc.), so a local green run means a CI green run.

---

## Tests

- `xtask/src/deps.rs` unit tests over hand-built graphs:
  - allowed edge → no violation;
  - sibling edge (`layout → rules`) → violation naming both crates;
  - pure crate reaching `calloop` transitively through a third-party crate
    → violation with the full path;
  - forbidden crate as dev-dependency only → no violation;
  - non-pure crate (`locus-compositor → smithay`) → no violation.
- `cargo xtask deps` on the real workspace runs in `lint`.
- Manual negative checks, done once and recorded in the status section:
  add `locus-rules` to `locus-layout` → `deps` fails; add an `.unwrap()` in
  a pure crate → clippy fails; add a GPL crate → `deny` fails; misformat a
  file → `fmt --check` fails. All reverted.

## Definition of done

- `make build lint test deny` green inside the dev container.
- `cargo xtask ci` green natively with the pinned toolchain.
- CI green on a PR against `master`, all three jobs.
- Negative checks above observed failing for the right reason.
- `docs/ARCHITECTURE.md` updated: `rust-version`, license files,
  `module_name_repetitions` removal, `xtask deps` as the DAG enforcement
  mechanism, resolved DAG edges (`config`/`ipc`, `compositor → render`),
  xtask subcommand list.
- Step 0 marked done in `docs/implementation-plan.md`.

## Open risks to watch during implementation

- **Pedantic + `-D warnings`** turns every pedantic lint into a CI failure.
  Any lint relaxed goes into `[workspace.lints.clippy]` with a reason, never
  a silent file-level `allow`.
- **`expect_used = "warn"` is effectively deny** under `-D warnings`. If
  that is intended, say so in ARCHITECTURE.md; otherwise drop it to
  `allow` and rely on review.
- **Dockerfile `apt` list vs CI** will drift once step 8 adds system
  packages to CI. Options then: one shared package list file read by both,
  or run CI inside the built dev image.
- **Unpinned `cargo-binstall` bootstrap** (`releases/latest`) in the
  Dockerfile stays unpinned unless pinned here too; low risk, noted.
- **Toolchain download in CI** for a non-default 1.99.0: cached by
  `rust-cache`; if slow, switch to `dtolnay/rust-toolchain` with the same
  version.
- **Forbidden-crate list** for pure crates is a deny list, so a new I/O
  crate not on it slips through. Revisit when steps 1–7 settle their real
  dependency sets; an allow list may fit better then.

## Status

Done. All decisions above taken as proposed.

### Measured

- Tool versions pinned in CI and `docker/dev/Dockerfile`:
  `cargo-nextest@0.9.148`, `cargo-deny@0.20.2`, `cargo-insta@1.49.0`.
- Workspace deps: `anyhow 1.0.104`, `cargo_metadata 0.23.1`.
- `make build`, `make ci` (lint, test, deny) green in the rebuilt dev
  container; `cargo xtask lint` green natively on rustc 1.99.0.
- `deps.rs`: 6 unit tests (the five planned plus "unknown workspace member's
  edges are rejected").

### Negative checks (all reverted)

| Change | Result |
|---|---|
| `locus-rules` added to `locus-layout` | `deps`: `locus-layout -> locus-rules is not in the dependency DAG` |
| `tempfile` (normal) + `mio` (dev) added to `locus-core` | `deps`: `locus-core -> tempfile -> rustix` reported for core and every pure dependent; dev-only `mio` ignored |
| `.unwrap()` in `locus-core` | clippy: `used unwrap() on a Result value` (plus pedantic `missing_panics_doc`) |
| misformatted `locusctl/src/main.rs` | `fmt --check`: diff reported |
| `gmp-mpfr-sys` (LGPL-3.0+) + `tokio` in `locus-bar` | `deny`: `licenses FAILED` (rejected LGPL), `bans FAILED` (`tokio` explicitly banned) |

### Deviations

| Item | Change | Why |
|---|---|---|
| `deny.toml` | added `unused-allowed-license = "allow"` | allowlist is intentionally ahead of the dependency set; otherwise every run warns about unmatched BSD/ISC/Zlib entries |
| CI toolchain step | `rustup toolchain install` instead of `rustup show` | rustup ≥ 1.28 no longer installs the toolchain on `rustup show` |

### Pending

- CI green on a PR against `master`: not run yet (needs push).
