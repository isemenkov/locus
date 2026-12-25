# Workspace layout

```
locus/
  Cargo.toml                  workspace root: members, [workspace.dependencies], [workspace.lints]
  rust-toolchain.toml         pinned stable toolchain (same version as docker/dev)
  LICENSE                     MIT license
  deny.toml                   cargo-deny: license allowlist, advisories, duplicate versions
  crates/
    locus-core/               domain model shared by every crate (no I/O, no Smithay)
    locus-layout/             pure layout algorithms: Scroll, Stack, Grid, overlay placement
    locus-rules/              window-rule engine: matchers, compiled RuleSet, example replay
    locus-anim/               animation clock, easing, geometry interpolation
    locus-wm/                 window-management state machine: State + Event → Effects
    locus-config/             config schema, builder API, validation → ValidConfig
    locus-ipc/                wire protocol: requests, replies, events, framing, client
    locus-render/             draw plan (pure) + GLES elements: borders, rounded clips, scrim, damage
    locus-compositor/         Smithay adapter: event loop, backends, protocols, input, effect executor
    locus-bar/                bar client: widget engine, providers, layer-shell transport
    locus-wallpaper/          wallpaper client: per-workspace images on the background layer
    locus-prompt/             full-screen password card shared by locus-polkit, locus-secrets, locus-greeter and locus-lock
    locus-polkit/             polkit authentication agent
    locus-secrets/            Secret Service: encrypted keyrings for libsecret apps, unlock prompt
    locus-greeter/            login screen: greetd client on the password card
    locus-lock/               lock screen: ext-session-lock client, PAM check in a second process
    locus/                    composition root: `run(config)`, default config, `locus` binary
    locusctl/                 CLI binary over locus-ipc
  assets/                     locus_logo.png, built into locus-greeter and locus-lock
  dist/                       session and login screen launchers, session entry, portals file, sample greetd config; arch/ holds the Arch package's PKGBUILD, install script and login screen unit
  config-template/            starter user-config crate (copied to ~/.config/locus); own [workspace],
                              tested by `cargo xtask template` against the checkout
  xtask/                      dev automation: lint, test, deny, deps (DAG check), snap, template, ci, run-nested, release-check, dist, bench, profile, mutants, mutants-due, mutants-summary, slow-tests
  ci/                         hetzner.sh (per-run Hetzner servers with a just-in-time runner), compose.yml (CI's cache mounts)
  .github/workflows/          CI on Ubicloud; mutants, mutants-due, profile and hetzner-reaper (testing.md#cloud-runs)
  docs/                       architecture/, plans/, research/, roadmap, process (docs/README.md)
```

## Dependency DAG

```
                        locus-core
        ┌──────────┬───────┼─────────┬──────────┐
   locus-layout  locus-rules  locus-anim  locus-ipc
        └──────────┴───┬───┴─────────┘          │
                    locus-wm                    │
                       │                        │
                  locus-config ─────────────────┤
          ┌────────────┼──────────────┐         │
   locus-render ─▶ locus-compositor  locus-bar ──┤
                       │             locus-wallpaper ┤
                       │             locus-prompt ───┘
                       │              ├── locus-polkit
                       │              ├── locus-secrets
                       │              ├── locus-greeter
                       │              └── locus-lock
                     locus  (composition root)        locusctl ── locus-ipc
```

Resolved edges (the exact table lives in `xtask/src/deps.rs`):

| Crate | Workspace deps |
| --- | --- |
| `locus-core` | — |
| `locus-layout`, `locus-rules`, `locus-anim`, `locus-ipc` | core |
| `locus-wm` | core, layout, rules, anim |
| `locus-config` | core, wm (no `ipc` edge; `rules`, `layout`, `anim` types come through `locus_wm::{rules, layout, anim}` re-exports) |
| `locus-render` | core, config, wm (reads `Scene` and `AnimationSet`) |
| `locus-compositor` | core, wm, config, render, ipc (`frame.rs` asks `locus-render` for the draw plan) |
| `locus-bar` | core, config, ipc |
| `locus-wallpaper` | core, config, ipc |
| `locus-prompt` | core, config, ipc |
| `locus-polkit`, `locus-secrets` | core, config, ipc, prompt |
| `locus-greeter`, `locus-lock` | config, ipc, prompt |
| `locus` | core, config, compositor (the bar, the wallpaper, the polkit agent, the Secret Service, the greeter and the lock screen are spawned by binary name, not linked) |
| `locusctl` | core, ipc |

Rules (the morphly "only `pipeline` imports every stage" rule). Cargo only
rejects cycles, so `cargo xtask deps` (part of `xtask lint`) enforces the
rest from `cargo metadata`: every workspace edge must be in the table above,
and pure crates must not reach `smithay`, `calloop*`, `wayland-*`, `winit`,
`tokio`, `zbus`, `pipewire*`, `nix`, `rustix` or `mio` through normal/build
dependencies, transitively (dev-dependencies are exempt):

- `locus-core` depends on nothing in the workspace. Every other crate
  speaks `locus-core` types at its boundary.
- Pure crates (`core`, `layout`, `rules`, `anim`, `wm`, `config`, `ipc`)
  never depend on Smithay, calloop, wayland-*, or any I/O crate. They build
  and test on any machine in seconds.
- Sibling pure crates do not depend on each other except where the DAG above
  shows (`wm` composes `layout`/`rules`/`anim`). `layout` never knows about
  rules; `rules` never knows about layouts.
- Only `locus-compositor` touches Smithay, apart from `locus-render`'s
  `gles` feature (Smithay's GLES renderer types, enabled by the
  compositor's `winit` feature); only `locus-render` contains GPU code;
  only `locus-bar`, `locus-polkit` and `locus-secrets` touch D-Bus,
  only `locus-bar` PipeWire/sysfs; only `locus-wallpaper` decodes
  images; only `locus-polkit` talks to polkit's PAM helper; only
  `locus-greeter` talks to greetd; only `locus-lock` calls libpam; only
  `locus-secrets` holds cryptography. Without `gles`,
  `locus-render` is pure and builds with no Smithay.
- Only the `locus` crate wires the compositor, the client supervisors, the IPC
  server and the config together. It contains no logic of its own.
- `locus-ipc` depends only on `locus-core` + `serde`, so third-party tools
  can depend on it without pulling in the compositor.

## Workspace-wide settings

```toml
[workspace]
resolver = "3"
members = ["crates/*", "xtask"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.100"
license = "MIT OR Apache-2.0"
publish = false

[workspace.lints.rust]
unsafe_code = "deny"
missing_debug_implementations = "warn"
unreachable_pub = "warn"

[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "warn"
```

- `rust-version` tracks the `rust-toolchain.toml` pin and is bumped with it.
  Resolver 3 is MSRV-aware, so an older `rust-version` would make Cargo pick
  older dependency versions for a toolchain nothing tests.
- `module_name_repetitions` is not listed: Clippy moved it to `restriction`,
  so `pedantic` no longer enables it.
- `make ci` runs clippy with `-D warnings`, so every pedantic lint and
  `expect_used` are effectively errors outside tests (`clippy.toml` allows
  `unwrap`/`expect` in tests). A relaxed lint goes into
  `[workspace.lints.clippy]` with a reason, never a file-level `allow`.

- Every crate sets `[lints] workspace = true`. Pure crates add
  `#![forbid(unsafe_code)]`. `locus-render`/`locus-compositor` may
  `#[allow(unsafe_code)]` on individual items, each with a `// SAFETY:` note.
  `locus-lock` allows it in one module, `pam.rs`.
- All third-party versions live once in `[workspace.dependencies]`; member
  crates write `smithay = { workspace = true, features = [...] }`.
- `locus-prompt` (before change 061, `locus-polkit`) turns on
  `smithay-client-toolkit`'s `xkbcommon` feature
  (keysyms, UTF-8 and repeat for typing a password). `xkbcommon 0.8` was
  already in the lockfile through Smithay, so nothing new is downloaded
  and `cargo deny` is unchanged. Cargo unifies features per build, so a
  workspace build links `libxkbcommon` into `locus-bar` too; a
  `-p locus-bar` build does not.
- `locus-secrets`' cryptography (change 061), all RustCrypto, MIT or
  Apache-2.0, `cargo deny` clean; hand-written cryptography is not
  acceptable and std has none:
  - `argon2`: Argon2id, the key from the keyring password;
  - `chacha20poly1305`: XChaCha20-Poly1305, the sealed keyring body
    (random 24-byte nonces, safe to draw at random);
  - `hmac` with `sha2`: the attribute hashes searched while locked;
  - `crypto-bigint`, `hkdf`, `aes`, `cbc`: the Secret Service API's
    `dh-ietf1024-sha256-aes128-cbc-pkcs7` session, which libsecret asks
    for first (modular exponentiation in constant time, HKDF-SHA256,
    AES-128-CBC with PKCS#7);
  - `zeroize`: key material sits inside these crates' types, which the
    fixed-buffer wiping of the polkit agent's `Secret` cannot reach;
  - `getrandom`: salts, nonces, IVs and DH private keys from the OS.
  `getrandom` 0.4 was already in `Cargo.lock`. `sha2` 0.11 sits beside
  the 0.10 Smithay pulls in: the 0.13 line of `hmac` and
  `hkdf` needs it (`multiple-versions` only warns).
- libpam (change 072) is a system library of `locus-lock` alone:
  `libpam0g-dev` in the image, `libpam.so.0` on the host, which every
  system with a login has. `pam.rs` declares the few functions itself:
  their ABI is stable, `pam-client2` is MPL-2.0 and runs bindgen, and
  `nonstick` is a 0.1 release with four crates behind it.
- `cargo-deny` enforces the permissive-license policy from the crate research
  (MIT/Apache-2.0/BSD/ISC/Zlib; GPL/LGPL flagged) in `make ci` and bans `tokio`
  (calloop only, [compositor](compositor.md) and [bar](bar.md)).

## Dev builds

- The dev profile lives in `.cargo/config.toml`, not `Cargo.toml`:
  dependencies build without debug info, workspace crates with line
  tables only, so backtraces and panics still name files and lines.
  Cargo reads that file from the working directory, so `cargo xtask
  template`, whose copied crate is its own workspace, builds with the
  same profile. Tests inherit `dev`. To step into a dependency, set
  `[profile.dev.package.<name>] debug = true` locally.
- Every build, the template check included, shares one target dir:
  `/home/dev/target` in the container (`CARGO_TARGET_DIR`, the `target`
  volume), so the template reuses the workspace's dependency
  artifacts.
- `xtask` writes the `rustc -vV` release it built with to
  `<target>/.locus-toolchain`. `lint`, `test` and `ci` empty the
  target dir first when that stamp is missing or names another release
  and the dir holds anything else: artifacts of an old toolchain are
  never reused and only fill the disk. A plain `cargo build` does not
  check.
- The image builds libdisplay-info 0.4.0 from its upstream tag
  (trixie ships 0.2), so every binary it links, the user's config
  binary included, needs `libdisplay-info.so.4` on the host: Arch's
  `libdisplay-info` 0.4 (change 068). The `libdisplay-info` crate 0.4
  has bindings for it: its default `auto` feature picks them from the
  installed library's version (change 071). The crate's 0.3 refuses to
  build against the 0.4 library.
- `make clean-target` empties the `target` volume and `target/` and
  keeps the registry and git volumes; `make clean` drops those too.
- The `profiling` profile, also in `.cargo/config.toml`, inherits
  `release` with `debug = "line-tables-only"` and `strip = "none"`:
  the release code with file and line in perf stacks. `cargo xtask
  profile` builds with it ([testing](testing.md#profiling)).
- Image tools for profiling: `linux-perf` (Debian) and `inferno`
  (`cargo binstall`, pinned beside the other tools). `rustc-demangle`
  is an xtask-only entry in `[workspace.dependencies]`: perf 6.12
  in the image cannot demangle Rust's v0 symbols, and no tool in the
  image can.
- `toml` and `roxmltree`, also xtask-only, are the parsers of
  `cargo xtask slow-tests` (change 060): it reads the `mutants` limits
  from `.config/nextest.toml` and the test times from nextest's JUnit
  report, both formats the check must not misread, and std has neither
  parser. Both were already in `Cargo.lock` through other crates, at
  the same versions.

## Release builds

- `[profile.release]` in `Cargo.toml` and in `config-template/Cargo.toml`
  (copy it into an existing config crate by hand): `lto = "thin"`,
  `codegen-units = 1`. The config crate is its own workspace root, so the
  workspace's profile does not reach it. `panic = "unwind"` stays (see
  [compositor](compositor.md)).
- Measured in change 022 against Cargo's default, cold `make stage`
  (workspace plus config crate) on the reference machine: 282 s against
  186 s (1.52×); `wm` `handle` 12 to 24% faster, `Planner::build` 16%,
  the 20-window frame 6%, binaries 20 to 30% smaller; `resolve` at 1000
  rules about 0.2 µs slower. Fat LTO was a little faster on frames but
  took 2.09× the default's build; thin LTO alone gained next to nothing.

## Arch package

`make arch-package` (change 073) runs `make stage PREFIX=/usr`, so the
binaries are compiled in the dev container, then packs `stage/` with
`makepkg` on the host into `dist-bin/`. `dist/arch/PKGBUILD` compiles
nothing and takes the version and the staged tree from the environment.
Like `make stage` it holds the user's config build when there is one;
`CONFIG=` packs the default.

- Linked libraries are named in `depends` as `libfoo.so`; `makepkg` adds
  the soname version the binaries link, so pacman refuses an upgrade that
  would stop Locus from starting. A newly linked library is added there by
  hand; nothing checks it.
- `libgbm` has no such name in Arch's `mesa`, and EGL and GLES are loaded
  at run time, so `mesa` and `libglvnd` are named as packages.
- `greetd` is a dependency: the package adds `locus-greeter.service`, and
  `locus.install` enables it on the first install, unless another display
  manager is enabled (change 075,
  [greeter.md](greeter.md#on-by-default)). The package owns no file in
  `/etc`.

## Dependency check

Last checked: 2026-12-25

`make deps-check` (`cargo xtask deps-check`) reports and changes
nothing. It prints:

- **Crates in Cargo.lock**: from `cargo update --dry-run --verbose`,
  every locked package with a newer version, `update` when `cargo
  update` would take it, `held` when a requirement or `rust-version`
  keeps it back.
- **Crates in `[workspace.dependencies]`**: each entry's declared
  version against the newest on crates.io (`cargo info`, run outside
  the workspace), `current`, `compatible` or `incompatible`.
- **Pins outside Cargo**, read from the files that hold them:
  `rust-toolchain.toml`, `rust-version`, the `rust:` base images, the
  `cargo binstall` tools and `cargo-binstall` itself, the
  `xwayland-satellite` and `libdisplay-info` tags in
  `docker/dev/Dockerfile`, every `uses:` action in
  `.github/workflows/`, and the `hcloud` CLI and GitHub Actions runner
  versions in `ci/hetzner.sh`. The newest version comes from `git ls-remote
  --tags` (release tags only) or `cargo info`. Rust pins that disagree with the
  toolchain channel are listed as mismatches.
- **Advisories**: `cargo deny check advisories` against a freshly
  fetched database; vulnerabilities first, and named first in the
  summary. Unmaintained crates count only when a workspace crate
  depends on them directly (cargo-deny's default `workspace` scope), so
  `deny.toml` needs no ignores for ones pulled in by dependencies.

It exits non-zero only when a step cannot run (no network, unexpected
output), naming the step. `serde_json` reads `cargo deny --format json`.

Acting on the report: when `Last checked` is 7 or more days old at the
start of a session, run it, report the findings and set the date (a
date-only edit needs no plan). Vulnerable or yanked crates get their
own change first; the rest of a report may go in one refresh change
with a phase per incompatible upgrade. The `Last checked` date moves
even when nothing is updated.
