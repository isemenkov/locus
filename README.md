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
- **Polkit agent** (`locus-polkit`): a full-screen password prompt that
  never shows the typed characters.
- **Secret Service** (`locus-secrets`): encrypted keyrings for apps that
  keep logins through libsecret, unlocked on the same prompt; it gives
  way to gnome-keyring, KWallet or oo7-daemon when you have one
  (KeePassXC users turn it off, see the
  [config README](config-template/README.md#passwords-and-keyrings)).
- **IPC** over a Unix socket, driven by `locusctl`.
- **XWayland** through `xwayland-satellite`.

Status: `v0.1.0` is the first release; see [CHANGELOG.md](CHANGELOG.md)
and the [roadmap](docs/roadmap.md).

## Install

From a checkout, build the binaries and install them with the session
entry for display managers:

```sh
cargo xtask install --prefix /usr/local   # builds in release and installs
```

Or build in the dev container and install on the host:

```sh
make stage              # release build in docker, laid out under stage/;
                        # bin/locus is your ~/.config/locus build if it exists
sudo make install       # copies stage/ into PREFIX (default /usr/local)
```

With a config crate in `~/.config/locus`, the installed `locus` is your
config; without one it is the default. After editing it, run `make stage`
and `sudo make install` again.

This installs `locus`, `locus-bar`, `locus-wallpaper`, `locus-polkit`, `locus-secrets`, `locusctl`,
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

MIT ([LICENSE](LICENSE)). Versions before 0.6.7 were released as MIT or
Apache-2.0, at your option.
