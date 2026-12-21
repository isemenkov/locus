# Change 068 Implementation Plan — Build against libdisplay-info 0.4

Change request: Locus no longer starts on the maintainer's Arch host.
`pacman -Syu` on 2026-12-21 moved `libdisplay-info` 0.3.0 → 0.4.0
(soname 3 → 4), and the compiled config exits at load with
`libdisplay-info.so.3: cannot open shared object file`, so every tty1
login falls back to the login prompt. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md) (dev container, pins
outside Cargo) and [compositor.md](../../architecture/compositor.md)
(`edid.rs`).

## Findings this plan starts from

- The dev container builds libdisplay-info from the upstream tag
  `0.3.0` (`docker/dev/Dockerfile`), so every binary it links needs
  `libdisplay-info.so.3`. Rebuilding today reproduces the failure.
- Arch rebuilt `mpv` and `vulkan-intel` against soname 4, so going back
  to 0.3.0 on the host is not an option. The host is unblocked for now
  by a copy of `libdisplay-info.so.3` in `/usr/local/lib` (outside
  pacman; removed once this change lands).
- No release of the `libdisplay-info` / `libdisplay-info-sys` crates
  knows 0.4 (newest 0.3.0, 2025-09-19). The sys crate's `auto` build
  script takes any native version `>= 0.3` as `v0_3` and uses the 0.3
  bindings.
- Header diff 0.3.0 → 0.4.0: `cta.h`, `displayid.h`, `displayid2.h`,
  `dmt.h`, `edid.h` change (CTA VICs become structs, so those layouts
  break); `info.h` does not change.
- Locus uses only `info.h`: `edid.rs` calls `Info::parse_edid`, `make`,
  `model`, `serial`. The linked binary imports exactly
  `di_info_parse_edid`, `di_info_get_make`, `di_info_get_model`,
  `di_info_get_serial`, `di_info_destroy`; all five are exported by
  `libdisplay-info.so.4` with unchanged signatures. Smithay 0.7.0 does
  not use libdisplay-info.

## Scope recap

- The dev container builds libdisplay-info `0.4.0`, so built binaries
  link `libdisplay-info.so.4`.
- A check that the compositor imports no libdisplay-info symbol outside
  `di_info_*`, since the 0.3 bindings are only correct for those.
- Docs name the host requirement (libdisplay-info 0.4).

Out of scope:

- Bumping the `libdisplay-info` crates: no release supports 0.4. A
  later change once one does.
- Supporting hosts that still ship 0.3 (Debian trixie ships 0.2 and is
  already unsupported as a host).

## Sources of truth

- `docker/dev/Dockerfile` (libdisplay-info stage and its comment).
- `libdisplay-info-sys` 0.3.0 `build.rs` and `Cargo.toml`
  (`system-deps`, `auto` feature).
- Headers of the Arch packages `libdisplay-info` 0.3.0-1 and 0.4.0-1;
  upstream tag `0.4.0` at
  `https://gitlab.freedesktop.org/emersion/libdisplay-info`.
- `crates/locus-compositor/src/backend/udev/edid.rs`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Container library | Dockerfile stage clones `--branch 0.4.0` | Arch, the reference host, ships 0.4.0; binaries must load there |
| Crate version | Stays `libdisplay-info = "0.3.0"`; `auto` selects `v0_3` | No newer crate exists; the only functions used are ABI-identical in 0.4 |
| Guard against the binding mismatch | `xtask` check, run in `cargo xtask ci` after the build: `nm -D --undefined-only` on the compositor binary, fail on any `di_` symbol not starting with `di_info_`, message names the symbol | Calling a CTA, EDID or DisplayID function through 0.3 bindings against 0.4 is undefined behaviour; the check turns that into a CI failure instead of a crash on a monitor |
| Host docs | `workspace.md` states binaries need libdisplay-info 0.4 (soname 4) on the host | Was implicit (comment in the Dockerfile only) |
| Version | Patch, `0.7.5` → `0.7.6`, untagged; tag due | Tooling fix. A tag is due: the last tag's template builds a binary that does not start on current Arch (crash-class failure) |

## Files created / modified

- `docker/dev/Dockerfile`: tag `0.4.0`, comment updated.
- `xtask/src/`: the symbol check and its call from `ci`.
- `docs/architecture/workspace.md`, `docs/architecture/testing.md`
  (the new CI check), `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`
  (version).

## Phase A — Container

1. Change the Dockerfile tag, rebuild the dev image, remove old
   containers and replaced images.
2. `docker compose run --rm dev pkg-config --modversion libdisplay-info`
   reads `0.4.0`.

## Phase B — Guard

1. Add the xtask symbol check; wire it into `ci`.
2. Unit test for the filter (a symbol list with `di_info_get_make`
   passes, one with `di_cta_vic_...` fails).

## Phase C — Host check (needs the maintainer)

1. Build the user config in the container (on request).
2. `ldd my-locus` shows `libdisplay-info.so.4`; tty1 login starts
   Locus; `locusctl` output lists monitor make and model.
3. Remove `/usr/local/lib/libdisplay-info.so.3*`, `ldconfig`, log in
   again.

## Tests

- xtask unit test for the symbol filter.
- `cargo test -p locus-compositor` and `cargo clippy -p locus-compositor`
  in the container against 0.4. Full check left to CI.

## Definition of done

- Dev image ships libdisplay-info 0.4.0; compositor builds and links
  `.so.4`.
- Symbol check in `cargo xtask ci`, with its test.
- Version `0.7.6`, `CHANGELOG.md` entry `(untagged)`, "tag due" reported.
- `workspace.md`, `testing.md`, roadmap row updated.

## Open risks to watch during implementation

- The sys crate's `system-deps` metadata has no upper bound, so it may
  accept 0.4 silently (expected) — or a future crate release may pin
  differently; recheck at the crate bump.
- CI image caches: the `CI` workflow must rebuild the dev image, not
  reuse a cached 0.3 layer.
- Release binaries (`make release`) built before this change keep
  needing soname 3.

## Deviations

- The check lives in `xtask/src/display_info.rs`; it builds the `locus`
  binary itself (`cargo build -p locus --bin locus`, dev profile) so it
  does not depend on what `test` happened to build, and runs after
  `test`, before `deny`. No command of its own: it runs only in `ci`.

## Status

Phases A and B implemented 2026-12-21, version 0.7.6 (untagged; tag
due, see Decisions). In the container: `pkg-config` reads `0.4.0`; the
debug `locus` binary links `libdisplay-info.so.4` and imports exactly
`di_info_destroy`, `di_info_get_make`, `di_info_get_model`,
`di_info_get_serial`, `di_info_parse_edid`; the check passes on it;
`xtask` tests (84) and `cargo nextest run -p locus-compositor` (342)
pass; `cargo clippy` clean for `xtask` and `locus-compositor` (all
features). Full check left to CI. Phase C done 2026-12-21 by the
maintainer: the user config and `/usr/local/bin/locus` link
`libdisplay-info.so.4`, Locus starts from tty1, and the
`/usr/local/lib` copy of `libdisplay-info.so.3` is removed. Done.

| Deferred | Why | Where |
|---|---|---|
| Crate bump to a release with 0.4 bindings | None published | Later change |
