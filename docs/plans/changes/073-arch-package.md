# Change 073 Implementation Plan — Arch package

Change request: `make arch-package` builds an Arch Linux package of
Locus, so pacman installs, upgrades and removes it instead of
`sudo make install` copying files into `/usr/local`. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[workspace.md](../../architecture/workspace.md#release-builds) and the
install tree of step 16 ([16-hardening.md](../steps/16-hardening.md),
which deferred distro packages).

## Scope recap

In scope:

- `dist/arch/PKGBUILD`: packs an already staged tree, compiles nothing.
- `make arch-package`: the release build of `make stage` with prefix
  `/usr`, then `makepkg` on the host. The result is
  `dist-bin/locus-<version>-1-x86_64.pkg.tar.zst`; the target prints the
  `sudo pacman -U` command and does not run it.
- `shellcheck` of the PKGBUILD in `cargo xtask lint`.
- README: building and installing the package, moving from `/usr/local`.

Out of scope, in the deferral table: an AUR package that builds from
source, attaching the package to GitHub releases, signing, a pacman
repository, other distributions.

## Sources of truth

- `PKGBUILD(5)`, `makepkg(8)`, `makepkg.conf(5)`.
- `Makefile` (`stage`, `install`), `xtask/src/install.rs`, `dist/`.
- The libraries the staged binaries link (`readelf -d`), and the names
  the Arch packages owning them provide (`pacman -Qi`).
- A trial on 2026-12-25, outside the repository: a PKGBUILD like the one
  below packed the existing `stage/` tree, moved to `/usr`, in 9 s into
  25 MiB. The files are owned by root, and pacman reads the library
  dependencies as `libdisplay-info.so=4-64`, `libinput.so=10-64` and so
  on.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where it compiles | In the dev container, through `make stage`; `makepkg` on the host only packs | `cargo` never runs on the host. The container is Debian and has no `makepkg`; an Arch host has it |
| Which `locus` it holds | The same as `make stage`: your `~/.config/locus` build when it exists, else the default. `make arch-package CONFIG=` packs the default | The package replaces `sudo make install`, and the login screen draws with the installed `locus`. A package for somebody else is built with `CONFIG=` |
| Prefix | `/usr`, set by the target | Packages do not own files in `/usr/local` |
| Version | `pkgver` read from the root `Cargo.toml` and passed in; `pkgrel=1` | One place for the version. `pacman -U` reinstalls an equal version, so a rebuild after a config edit needs no new number |
| Library dependencies | By library name (`libdisplay-info.so`, `libinput.so`, `libpam.so`, `libpipewire-0.3.so`, `libseat.so`, `libudev.so`, `libxkbcommon.so`); `makepkg` adds the version the binaries link | pacman then refuses an upgrade that would stop Locus from starting, as `libdisplay-info` 0.4 did (change 068), until Locus is rebuilt |
| Other dependencies | `glibc`, `libgcc`, `mesa` (`libgbm`), `libglvnd` (EGL and GLES, loaded at run time), `polkit` (the helper `locus-polkit` runs) | Needed by a default session, but with no versioned library name to use, or loaded at run time |
| Optional dependencies | `greetd`, `xwayland-satellite`, `xdg-desktop-portal-wlr`, `xdg-desktop-portal-gtk`, `swayidle`, `ttf-jetbrains-mono-nerd`, `rust` (compiling a config crate) | Locus runs without each of them |
| `makepkg` options | `!strip`, `!debug`; `--force --nodeps` | The packed binaries are the ones that were built, with the symbols crash logs use. Nothing is compiled, so the building machine does not need the runtime dependencies |
| Output | `dist-bin/`, with `makepkg`'s work directory inside it | Already ignored by git and removed by `make clean` |
| `/etc` | Nothing installed there, no install script | As `make install` today. The sample greetd config stays in `/usr/share/locus` |
| Old `/usr/local` files | README lists the exact files to remove; the target does not touch them | `/usr/local/bin` comes first in `PATH`, so old clients would be started by a new compositor. Removing files as root is the user's step |
| Version bump | patch, `0.8.0` → `0.8.1` (untagged) | Tooling, backwards compatible. The tag already due for 0.8.0 stays due |

## Files created / modified

- `dist/arch/PKGBUILD` (new)
- `Makefile`: `arch-package`, `.PHONY`
- `xtask/src/install.rs`: the PKGBUILD in the `shellcheck` list of
  `lint_dist`; `xtask/src/main.rs`: the `lint` usage text
- `Cargo.toml`, `Cargo.lock` (version), `CHANGELOG.md`
- `README.md`, `docs/architecture/workspace.md`, `docs/roadmap.md`

## Phase A — Package

The PKGBUILD takes `LOCUS_VERSION` and `LOCUS_STAGE` from the
environment and stops with a message when either is missing. `package()`
copies the staged tree into `$pkgdir`.

`make arch-package`:

1. stops before the build when `makepkg` is missing or it runs as root
   (which `makepkg` refuses);
2. runs `$(MAKE) stage PREFIX=/usr`;
3. runs `makepkg` with `PKGDEST` and `BUILDDIR` under `dist-bin/`;
4. prints the package path and the `sudo pacman -U` command.

It leaves `stage/` with the `/usr` tree. `sudo make install` then says to
run `make stage` first, as it does today for any other prefix.

## Phase B — Lint and docs

`shellcheck` for the PKGBUILD, with the directives it needs (`bash`,
variables only `makepkg` reads) in the file. README section "Arch
package": build, install, remove, `CONFIG=`, and the move from
`/usr/local`, whose paths also change in the login screen steps
(`/usr/share/locus/greetd.toml`). `workspace.md` records how the package
is built and why its library dependencies are versioned.

## Tests

- `cargo test -p xtask` and `cargo clippy -p xtask` in the dev container;
  `shellcheck dist/arch/PKGBUILD` there too.
- The PKGBUILD on a copy of the staged tree laid out under `/usr`:
  `pacman -Qlp` lists the files `install_lays_out_the_tree_with_modes`
  expects and nothing else, all owned by root; `pacman -Qip` shows every
  library dependency with a version.
- Every library in `readelf -d` of the packed binaries belongs to a
  listed dependency.
- Without `LOCUS_VERSION` or `LOCUS_STAGE`, `makepkg` fails with the
  message.
- By hand, by the maintainer: `make arch-package`, remove the old
  `/usr/local` files, `sudo pacman -U`, log in from a TTY, lock and
  unlock, `pacman -Qkk locus`.

## Definition of done

- Phases A and B landed; the tests above pass, the full check is left to
  CI.
- `Cargo.toml` at `0.8.1`; `CHANGELOG.md` has its `(untagged)` section:
  Added, `make arch-package`.
- README and `workspace.md` updated; roadmap row and Status filled. The
  row is `done` after the hand check.

## Open risks to watch during implementation

- **Mixed installs.** With files left in `/usr/local`, the session
  starts the old clients and they refuse to run or behave as the old
  version. README has one command for both steps.
- **A private config in a shared package.** The default packs the
  maintainer's config, and `.BUILDINFO` lists the packages installed on
  the building machine and its paths. README says to use `CONFIG=` for a
  package that leaves the machine, and names `.BUILDINFO`.
- **A new linked library** has to be added to `depends` by hand; nothing
  checks it after this change.
- **Debian build, Arch libraries.** The binaries need the same library
  major versions as the host. This is so today with `make install`; the
  package makes pacman check it.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| README: remove the old files before the install | One command that installs, then removes them | A failed install leaves the old Locus in place |

## Status

Implemented in 0.8.1 (untagged). In the dev container the xtask tests (82)
and clippy pass, and `shellcheck` accepts the PKGBUILD; the full check is
left to CI. On a copy of the staged tree under `/usr` the package holds the
14 expected files, owned by root, all seven library dependencies have a
version, and every linked library belongs to a listed dependency. A missing
version or staged tree stops `makepkg` with the message. The target's own
recipe ran with the build step stubbed out.

Not checked yet: a whole `make arch-package` with its release build, and
the rest of the by-hand list under Tests. The roadmap row is `done` after
that.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| AUR package built from source | Runs `cargo` on the user's machine and needs a tagged version with a source checksum | Own change, after the next tag |
| Package attached to GitHub releases | Needs `CONFIG=`, a clean `.BUILDINFO` and a decision on signing | Own change in `make release` |
| Signing, pacman repository | One machine uses the package today | With the release package |
| Check that `depends` covers the linked libraries | Needs the staged release binaries, which CI does not build | With the release package |
| deb, rpm, Nix | Not asked for | Own changes |
