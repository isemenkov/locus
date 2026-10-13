# Locus

A scrolling tiling Wayland compositor written in Rust, configured by a
Rust crate you compile.

- **Scroll track per workspace**: windows sit side by side at full
  height on a horizontal track; new windows append, the track scrolls to
  focus. `Stack` and `Grid` layouts per workspace, switching keeps order
  and focus.
- **Strict tiling**: regular windows never float; dialogs are centred
  overlays over their owner.
- **Named scratchpads**, global or pinned to an output.
- **Independent workspace pool per output**, hotplug never closes a window.
- **First-party bar** (`locus-bar`): workspaces with minimap, tray,
  volume, battery, network, clock, MPRIS, script and IPC widgets.
- **Per-workspace wallpaper** (`locus-wallpaper`).
- **IPC** over a Unix socket, driven by `locusctl`.
- **XWayland** through `xwayland-satellite`.

Status: `v0.1.0` is the first release; see [CHANGELOG.md](CHANGELOG.md)
and the [roadmap](docs/roadmap.md).

## Install

From a checkout, build the binaries and install them with the session
entry for display managers:

```sh
cargo build --release
cargo xtask install --prefix /usr/local   # or: make install PREFIX=...
```

This installs `locus`, `locus-bar`, `locus-wallpaper`, `locusctl`,
`locus-session`, `share/wayland-sessions/locus.desktop` and the portal
config. `locus-session` starts your compiled config
(`~/.config/locus/target/release/my-locus`) when it exists, else `locus`.

## Configure

Your config is a small Rust crate built from
[config-template/](config-template/README.md):

```sh
cp -r config-template ~/.config/locus
cd ~/.config/locus
cargo test             # validates the config
cargo build --release  # target/release/my-locus is your compositor
```

The [template README](config-template/README.md) covers the bar and
wallpaper programs, screen sharing, locking, X11 apps and starting Locus
from a display manager.

## Develop

All builds run in the dev container (`docker compose`); the `Makefile`
wraps it: `make build`, `make test`, `make lint`, `make ci`, and
`make nested` for a nested session. Before changing code read
[docs/process.md](docs/process.md): every change starts with a plan.

## Documentation

[docs/README.md](docs/README.md) lists everything:
[architecture](docs/architecture/README.md),
[roadmap](docs/roadmap.md), [process](docs/process.md),
[plans](docs/plans/) and [research](docs/research/).

## License

MIT or Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE)).
