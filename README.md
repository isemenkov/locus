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
- **Login screen** (`locus-greeter`): the same password card at boot,
  under [greetd](https://git.sr.ht/~kennylevinsen/greetd); on by
  default with the Arch package.
- **Lock screen** (`locus-lock`): clock and password field, checked by
  PAM, started by a key or `locusctl lock`.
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

This installs `locus`, `locus-bar`, `locus-wallpaper`, `locus-polkit`, `locus-secrets`, `locus-greeter`, `locus-lock`, `locusctl`,
`locus-session`, `locus-greeter-session`, `share/wayland-sessions/locus.desktop`, the portal
config and a sample greetd config. `locus-session` starts your compiled config
(`~/.config/locus/target/release/my-locus`) when it exists, else `locus`.

### Arch package

On Arch, `make arch-package` does the same build and packs it for pacman
into `dist-bin/`. It needs `makepkg` (`pacman -S base-devel`) and prints
the install command:

```sh
make arch-package
sudo pacman -U dist-bin/locus-<version>-1-x86_64.pkg.tar.zst
```

After editing your config or updating the checkout, run both again. The
first install also turns on the [login screen](#login-screen) for the next
boot. `sudo pacman -R locus` removes it. When an upgrade is refused because
`locus` needs a library's old version, rebuild the package against the
new one: the dev container has to have that version too.

If you installed with `sudo make install` before, remove those files in
the same step: `/usr/local/bin` comes first in `PATH`, so the old programs
would be started by the new compositor. As one command, which removes them
only once the package is installed:

```sh
sudo sh -c 'pacman -U dist-bin/locus-<version>-1-x86_64.pkg.tar.zst &&
    cd /usr/local &&
    rm -rf bin/locus bin/locus-bar bin/locus-wallpaper bin/locus-polkit \
        bin/locus-secrets bin/locus-greeter bin/locus-lock bin/locusctl \
        bin/locus-session bin/locus-greeter-session \
        share/locus share/licenses/locus \
        share/wayland-sessions/locus.desktop \
        share/xdg-desktop-portal/locus-portals.conf'
```

The package holds your `~/.config/locus` build when there is one. To give
it to somebody else, build it with `make arch-package CONFIG=`, which
packs the default config. Its `.BUILDINFO` still lists the packages
installed on your machine and the path of the checkout.

## Login screen

Locus has its own login screen in place of the text console login. greetd
checks the password and starts the session; Locus draws the screen.

greetd reads only `/etc/profile` and `~/.profile`: move variables your
session needs from `~/.bash_profile` to `~/.profile`.

### With the Arch package

It is on by default: the first install enables `locus-greeter.service`,
and the login screen shows from the next boot. When another display
manager is enabled, the install leaves it alone and says so. An upgrade
changes nothing, so if you installed the package before it did this, turn
the login screen on yourself:

```sh
systemctl disable gdm              # the display manager you have, if any
systemctl enable locus-greeter     # on
systemctl disable locus-greeter    # off: back to the console login
```

Try it before the first reboot, on a spare VT, from a root console
(Ctrl+Alt+F3, log in, become root) that stays open:

```sh
sed 's/^vt = .*/vt = 7/' /usr/share/locus/greetd.toml > /root/greetd-try.toml
greetd --config /root/greetd-try.toml
```

The login screen shows on VT 7. Log in, log out, then return with
Ctrl+Alt+F3 and stop greetd with Ctrl+C.

The service runs greetd with `/usr/share/locus/greetd.toml`;
`/etc/greetd/config.toml` is not read. It needs the default target to be
`graphical.target`, as it is on Arch (`systemctl get-default`).

### With `make install`

`make install` does not touch `/etc`, so the login screen is off until you
set it up. Go in this order, so a mistake cannot lock you out:

1. Install greetd, its text login `agreety` and a `greeter` user (Arch:
   `pacman -S greetd` brings all three), and Locus as above.
2. Try it as [above](#with-the-arch-package), with
   `/usr/local/share/locus/greetd.toml`.
3. Enable it:

   ```sh
   cp /etc/greetd/config.toml /etc/greetd/config.toml.orig
   cp /usr/local/share/locus/greetd.toml /etc/greetd/config.toml
   systemctl enable greetd
   ```

   If another display manager is enabled, disable it first. To go back to
   the console login: `systemctl disable greetd`.

### When it fails

When the login screen cannot run, `agreety` asks on the console instead;
the reason is in `journalctl -t locus-greeter`. The other consoles
(Ctrl+Alt+F2 and up) keep their text login.

The screen uses the installed `locus`, so run `make stage` and
`sudo make install` (or build and install the Arch package) after changing
your config's outputs, keyboard or colours. Tab picks another user, Esc clears the field, F2 hides the
[moving background](#moving-background).

## Lock screen

Bind it in your config:

```rust
.bind(SUPER, Key::slash, Action::Lock)
```

`locusctl lock` locks too and returns once every display shows the lock
screen, so the machine never sleeps with the desktop on screen. With
`swayidle`:

```sh
swayidle -w \
    timeout 300 'locusctl lock' \
    before-sleep 'locusctl lock'
```

Your login password unlocks, checked with the PAM rules of `login`; to
use others write `/etc/pam.d/locus-lock`. When the password check cannot
start, the screen is not locked and the log says why. Other lockers for
`ext-session-lock-v1` (`swaylock`, `gtklock`) keep working.

Try it the first time with a root console open on another VT
(Ctrl+Alt+F3). If the lock screen ever does not open, log in there and
run `loginctl terminate-session` with the session's number from
`loginctl`; this ends the session and its programs. After several wrong
passwords in a row PAM may refuse the right one for a while: `faillock`
shows the count, `faillock --reset` clears it.

## Moving background

Behind the text of the login screen and the lock screen a maze grows, is
solved and starts again. `F2` switches between it and the plain
background, on every display, until that screen goes away. After five
minutes without a key the maze stands still.

To turn it off for good, or to choose another key:

```rust
.backdrop(
    Backdrop::new()
        .login(BackdropMode::Hidden)
        .lock(BackdropMode::Hidden)
        .toggle(CTRL, Key::b),
)
```

The key must be one the password field does not use, so a letter needs
Ctrl, Alt or Super; it then works only in keyboard layouts that have that
letter. The login screen follows the installed `locus`, as
[above](#when-it-fails).

## Configure

Your config is a small Rust crate built from
[config-template/](config-template/README.md):

```sh
cp -r config-template ~/.config/locus
cd ~/.config/locus
cargo test             # validates the config
cargo build --release  # target/release/my-locus is your compositor
```

### Display scale

Set it per display in the config, as a multiple of 1/120 from 0.25 to 8:

```rust
.output(Output::new("eDP-1").scale(1.5))
```

To try another value in the running session, without a rebuild:

```sh
locusctl action scale-output 1.5
locusctl action scale-output +0.25
locusctl action scale-output 2 --output DP-1
locusctl action scale-output reset
```

Without `--output` this is the focused display; `locusctl state` lists the
names. The scale lasts until the session ends, also when the display is
unplugged in between; `reset` goes back to the configured one. To keep a
value, copy it into the config: the log of Locus shows it as `output scale`.
Displays without a configured `position` move so they still touch.

No key does this by default. To bind a pair:

```rust
.bind(SUPER | CTRL, Key::equal, Action::ScaleOutput { output: None, change: ScaleChange::By(0.25) })
.bind(SUPER | CTRL, Key::minus, Action::ScaleOutput { output: None, change: ScaleChange::By(-0.25) })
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
