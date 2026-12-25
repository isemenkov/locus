# Change 075 Implementation Plan — Login screen on by default

Change request: the login screen is enabled by default. Today it takes
four manual steps after installing Locus: install greetd, copy a config
to `/etc/greetd`, disable any other display manager, enable the service.
With this change, installing the Arch package turns it on for the next
boot, unless another display manager is enabled. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[greeter.md](../../architecture/greeter.md) (change 069) and
[workspace.md](../../architecture/workspace.md#arch-package) (change
073).

## Scope recap

In scope:

- `greetd` becomes a dependency of the Arch package.
- The package ships `locus-greeter.service`, which runs greetd with
  Locus's config, and an install script that enables it on the first
  install.
- README: the login screen is on by default with the package; how to try
  it before the first reboot, turn it off and turn it on again.

Out of scope, in the deferral table: `sudo make install`, other
distributions, replacing an enabled display manager.

It replaces two decisions of change 073 ("nothing installed in `/etc`, no
install script" and greetd as an optional dependency). The package still
owns no file in `/etc`; the enabled service is a link there.

## Sources of truth

- Arch `greetd` 0.10.3-2, unpacked on 2026-12-25: `greetd.service` (alias
  `display-manager.service`, conflicts with `getty@tty1`, restarts
  always, at most 5 times in 30 s), `/etc/greetd/config.toml` as a backup
  file of that package, `/etc/pam.d/greetd`, the `greeter` user from
  `sysusers.d`, `greetd-agreety` as a dependency.
- `PKGBUILD(5)` (install scripts), `systemctl(1)`, `systemd.unit(5)`.
- `graphical.target`, which wants `display-manager.service`.
- `dist/greetd.toml`, `dist/locus-greeter-session`, `dist/arch/PKGBUILD`.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Where it is on by default | The Arch package only | It has an install step that runs as root, and a removal step that undoes it. `make install` only copies files, on systems where greetd may be missing |
| How greetd gets Locus's config | Own unit, `locus-greeter.service`, with `ExecStart=/usr/bin/greetd --config /usr/share/locus/greetd.toml` | `/etc/greetd/config.toml` belongs to the greetd package. Editing it from an install script would overwrite the user's file and leave `.pacnew` files behind |
| Unit contents | Those of `greetd.service`, plus `Conflicts=greetd.service`; alias `display-manager.service` | Same VT and restart behaviour. The shared alias lets systemd enable only one display manager |
| When it is enabled | In `post_install`, so on the first install only. Skipped, with a message, when `/etc/systemd/system/display-manager.service` exists | An upgrade must not turn it back on after the user disabled it, nor may an install replace GDM or SDDM |
| Starting | Not started; the message says it shows from the next boot, how to try it first and how to disable it | Starting it would take VT 1 from the session pacman runs in |
| Removal | `pre_remove` disables the unit | No dangling link; the console login is back at the next boot |
| `greetd` | From `optdepends` to `depends` | A service enabled by default cannot rely on an optional package |
| Default target | Not changed; the message names it when it is not `graphical.target` | The service starts only there. Arch's default is `graphical.target` |
| Version | patch, `0.8.1` → `0.8.2` (untagged) | New behaviour of a package that no tagged version has; no config, command or wire format changes. The tag already due stays due |

## Files created / modified

- `dist/arch/locus-greeter.service`, `dist/arch/locus.install` (new)
- `dist/arch/PKGBUILD`: `depends`, `install`, the unit in `package()`
- `xtask/src/install.rs`: `locus.install` in the `shellcheck` list;
  `xtask/src/main.rs`: the `lint` usage text
- `Cargo.toml`, `Cargo.lock` (version), `CHANGELOG.md`
- `README.md`, `config-template/README.md`,
  `docs/architecture/greeter.md`, `docs/architecture/workspace.md`,
  `docs/architecture/scope.md`, `docs/roadmap.md`

## Phase A — Package

The unit, the install script and the PKGBUILD changes. The unit goes to
`/usr/lib/systemd/system/`. `make arch-package` itself does not change.

## Phase B — Lint and docs

`shellcheck` for the install script. README "Login screen" starts with
the package: on by default, try it from a root console before the first
reboot, `systemctl disable locus-greeter` to go back. The manual steps
stay for `make install`. The note about `~/.bash_profile` moves up, since
it now applies to everyone who installs the package.

## Tests

- `cargo test -p xtask` and `cargo clippy -p xtask` in the dev container;
  `shellcheck` on both `dist/arch` scripts there.
- `systemd-analyze verify` on the unit.
- The install script's functions with a stand-in `systemctl` and root
  directory: fresh install enables; an enabled display manager is left
  alone with a message; there is no upgrade function; removal disables.
- The package built from a staged tree: `pacman -Qlp` shows the unit and
  nothing under `/etc`; `pacman -Qip` shows `greetd` as a dependency.
- By hand, by the maintainer: `make arch-package`, `sudo pacman -U`, try
  the login screen on VT 7, reboot into it, log in and out,
  `systemctl disable locus-greeter`, reinstall and see it stay disabled,
  `pacman -R locus`.

## Definition of done

- Phases A and B landed; the tests above pass, the full check is left to
  CI.
- `Cargo.toml` at `0.8.2`; `CHANGELOG.md` has its `(untagged)` section.
  Changed: the Arch package depends on greetd and enables the login
  screen on the first install.
- Architecture docs and README updated; roadmap row and Status filled.
  The row is `done` after the hand check.

## Open risks to watch during implementation

- **Untested login screen.** The hand check of change 069 has not been
  done: greetd itself, the GPU hand-over and Mesa without a home
  directory were never seen working. A failing screen falls back to
  `agreety`, and the consoles on VT 2 and up keep their login, but a
  screen that hangs without exiting has no fallback on VT 1. Do that hand
  check before the first reboot with this package.
- **Variables in `~/.bash_profile`** no longer reach the session, because
  greetd reads only `/etc/profile` and `~/.profile`. The install message
  and README say so.
- **Unit drift.** A later greetd may change its own unit; ours is a copy.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Version `0.8.1` → `0.8.2` | `0.9.0` → `0.9.1` (untagged), still a patch | Change 074 landed first as `0.9.0` |
| `dist/greetd.toml` unchanged | Its comment names the unit that reads it | It told everyone to copy the file to `/etc/greetd` |
| The unit is a plain copy of `greetd.service` | The start limit is in `[Unit]` as `StartLimitIntervalSec` | Its documented place; the original uses the old spelling in `[Service]` |
| Install script tested with a stand-in `systemctl` | Real `systemctl --root` on scratch directories | Also checks the alias links |
| Package built from a staged tree | Staged tree with a stub binary | The release binaries do not affect what is checked; the hand check runs `make arch-package` |

## Status

Implemented on 2026-12-25 (`0.9.1`). The listed automatic tests pass; the
full check is left to CI. The hand check by the maintainer is pending.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| `sudo make install` enabling it | It would write to `/etc` and has no uninstall | Own change, if the Arch package does not cover it |
| Replacing an enabled display manager | The user's choice; one command each way | README names the commands |
| Other distributions | No packages for them yet | With their packages |
