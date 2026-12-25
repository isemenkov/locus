# Configuration (`locus-config` + user crate)

The dwl model, made a proper Rust library: the user's config is a small
binary crate that depends on `locus` and calls `run`.

```
~/.config/locus/
  Cargo.toml        [dependencies] locus = { git = "...", tag = "v0.x" }
  src/main.rs
```

```rust
use locus::prelude::*;

fn main() -> std::process::ExitCode {
    locus::run(config())
}

fn config() -> Config {
    Config::builder()
        .workspaces(9)
        .label(1, "web")
        .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
        .bind(SUPER, Key::l, Action::FocusNext)
        .scratchpad(
            Scratchpad::new("term", cmd(["foot", "--app-id", "scratch-term"]))
                .app_id("scratch-term")
                .key(SUPER, Key::grave),
        )
        .rule(Rule::app_id("firefox").workspace(1).example_match("firefox"))
        .bar(BarConfig::default())
        .build()
}

#[test]
fn config_is_valid() {
    if let Err(errors) = config().validate() {
        panic!("{errors}");
    }
}
```

- `locus-config` owns the schema types and the builder. `Config::validate`
  returns `ValidConfig`, a newtype that can only come from validation (parse,
  don't validate). `run` accepts only `ValidConfig` internally, so an
  unvalidated config cannot reach the compositor.
- **Type safety where it is free:** keys are `xkeysym` constants, modifiers
  are `bitflags`, layouts/actions are enums. A typo is a compile error. Only
  things the type system cannot check (regexes, duplicate bindings,
  scratchpad names referenced by rules but never defined, rule examples) are
  checked by `validate`, and the template's `#[test]` runs that before any
  rebuild.
- **Schema.** `Config { wm: WmConfig, rules, bindings, wheel_bindings, workspaces (labels/
  icons, same on every output), appearance (border width + active/
  inactive/urgent colours, corner radius, background), keyboard (xkb
  RMLVO names, repeat, Num Lock at start), autostart, bar, outputs, input, xwayland,
  wallpaper, polkit, secrets, backdrop }`, all `Serialize + Deserialize`
  with `#[serde(default)]`. Scratchpad definitions stay in
  `WmConfig::scratchpads`; a pad key is an ordinary `ToggleScratchpad`
  binding. Wire forms: keys as raw keysym `u32`, modifiers as bitflags
  text (`"SUPER | SHIFT"`), colours as `"#rrggbb[aa]"`, durations as `_ms`
  integers. `Rule` in the prelude is `locus_config::RuleBuilder`; its name
  defaults to the matcher (`app_id=firefox`). `Scratchpad::app_id(..)`
  adds a rule `scratchpad:<name>` claiming that app id.
  `Scratchpad::icon(..)` and `label(..)` (`ScratchpadDef.icon` /
  `.label`, `None` by default) are what the bar shows for the pad
  instead of its name's first letter; the icon wins.
- **Presets** (change 052). `WmConfig::presets: Vec<PresetDef { name:
  PresetName, at_start, apps: Vec<PresetApp { command, rule: Rule }> }>`
  and `preset_timeout` (`preset_timeout_ms`, default 10 s: how long an
  app waits for its window before the next one launches; a window it
  shows within a minute after that still lands where the preset says).
  Builder
  `.preset(Preset::new("claude").at_start(true).key(mods, key)
  .app(App::new(cmd([..])).app_id("firefox").workspace(6).slot(1)))` and
  `.preset_timeout(Duration)`. `App` takes a matcher (`.app_id(..)`, or
  `.when(..)` with `.example_match` / `.example_reject`) and placement
  (`.workspace`, `.output`, `.width`, `.layout`, `.slot`, `.focus`); each
  app becomes a rule `preset:<name>/<n>` (from 1) kept in the preset, not
  in `Config::rules`, and an exact `.app_id` with no positive example is
  its own example. The key is an ordinary `RunPreset` binding; at start
  the compositor spawns the autostart commands, then runs every
  `at_start` preset in config order. How the WM claims windows:
  [wm](wm.md).
- **Wheel bindings.** `wheel_bindings: Vec<WheelBinding { mods, wheel:
  Wheel (up, down, left, right), action }>`, builder
  `.bind_wheel(SUPER, Wheel::Down, Action::FocusNext)`, a list beside the
  key bindings so `Binding` and `.bind` are unchanged. The direction is
  libinput's after `natural_scroll` (what the content does, as sway's
  `button4`..`button7`). Only mouse wheels and tilt wheels trigger them,
  one action per 120 `v120` units; touchpad scroll never does. The
  built-in defaults and the template bind `SUPER+wheel` up/down to
  `FocusPrev`/`FocusNext`.
- **Outputs and input.** `outputs: Vec<OutputConfig { name, enabled,
  mode: Option<ModeConfig { width, height, refresh_mhz }>, scale,
  position }>` matched by connector name (`eDP-1`, `DP-2`, `HDMI-A-1`);
  builder `.output(Output::new("eDP-1").scale(1.5).position(0, 0))`
  (`.mode`, `.mode_at`, `.off`). udev applies all of it; headless and
  winit outputs take the configured scale (physical size kept) and
  position. `Action::ScaleOutput` changes the scale of a running session
  ([compositor](compositor.md)). `input: InputConfig { touchpad: TouchpadConfig { tap,
  natural_scroll, disable_while_typing, accel_speed, accel_profile,
  middle_emulation, click_method }, mouse: MouseConfig { natural_scroll,
  accel_speed, accel_profile }, cursor: CursorConfig { hide_after_ms },
  focus_follows_mouse, input_method }`, touchpad and mouse applied best-effort by libinput capability (a
  device that taps is a touchpad). Defaults: tap and natural scroll on
  touchpads, neither on mice. `cursor.hide_after_ms` hides the cursor
  after that long without pointer input (sway's `hide_cursor`); `0`, the
  default, never hides it. `focus_follows_mouse` (sway's `yes`, default
  `false`, the template turns it on) focuses the window the pointer
  moves onto. `input_method` (default `false`) offers text-input v3,
  input-method v2 and virtual keyboard v1 for input methods such as
  fcitx5; off because the input method sees every text field.
- **Wallpaper.** `wallpaper: WallpaperConfig { default:
  Option<WallpaperImage>, workspaces: BTreeMap<WorkspaceNumber,
  WallpaperImage> }`, `WallpaperImage { path, mode: WallpaperMode (fill,
  fit, stretch, center, tile), color: Option<Color> }`; map keys are
  strings on the wire (`"3"`). Builder `.wallpaper(path)`,
  `.wallpaper_with(Wallpaper::new(path).mode(..).color(..))`,
  `.workspace_wallpaper(n, path)`, `.workspace_wallpaper_with(n, ..)`;
  the last call for a number wins. Empty by default: no wallpaper client
  runs and `appearance.background` shows. Handed to `locus-wallpaper` as
  `WallpaperHandoff { locus, protocol, wallpaper, background }` ([wallpaper](wallpaper.md)).
- **Polkit.** `polkit: PolkitConfig { enabled (default `true`), font:
  Option<Vec<String>>, dim: f32 (default `0.6`), background, text,
  accent, error: Option<Color> }`. Builder
  `.polkit(Polkit::new().enabled(..).font(..).dim(..).background(..)
  .text(..).accent(..).error(..))`, colours as `#rrggbb[aa]` recorded
  like other builder colours. Handed to `locus-polkit` as
  `PolkitHandoff { locus, protocol, enabled, font, dim, background, text,
  accent, error, corner_radius }` with fallbacks resolved: the bar's
  font, `appearance.background`, the bar's foreground, the active and
  urgent border colours ([polkit](polkit.md)). `PolkitHandoff::style()`
  gives the resolved look as a `PromptStyle { font, dim, background,
  text, accent, error, corner_radius }`, the one prompt theme.
- **Secrets.** `secrets: SecretsConfig { mode: SecretsMode (default
  `Auto`), lock_on_session_lock: bool (default `true`) }`. `SecretsMode`:
  `Auto` runs unless another keyring owns `org.freedesktop.secrets` or
  D-Bus can start one; `Always` gives way only to a running owner; `Off`
  does not start it (for KeePassXC). Builder
  `.secrets(Secrets::new().mode(..).lock_on_session_lock(..))`. Nothing
  in it can be invalid, so there is no validation code. Handed to
  `locus-secrets` as `SecretsHandoff { locus, protocol, mode,
  lock_on_session_lock, style }`, `style` the polkit settings'
  `PromptStyle`: one look for both cards ([secrets](secrets.md)).
- **Login screen.** `ValidConfig::for_greeter()` keeps appearance,
  keyboard, input, outputs, backdrop and the keyboard layout bindings and turns
  everything else off, naming each field so that a new one needs a
  decision; `is_greeter()` tells the compositor. Handed to
  `locus-greeter` as `GreeterHandoff { locus, protocol, style,
  backdrop }` ([login screen](greeter.md)).
- **Lock screen.** Handed to `locus-lock` as `LockHandoff { locus,
  protocol, style, backdrop }`, `style` the polkit settings'
  `PromptStyle` ([lock screen](lock.md)).
- **Backdrop.** `backdrop: BackdropConfig { login, lock: BackdropMode
  (`Animated`, the default, or `Hidden`), toggle_mods, toggle_key
  (default `F2`) }`. Builder
  `.backdrop(Backdrop::new().login(..).lock(..).toggle(mods, key))`.
  Each screen's hand-off gets a `BackdropHandoff { mode, mods, key }`
  ([lock screen](lock.md#backdrop)).
- **Builder errors.** Builder methods take plain inputs and never fail or
  panic. Bad input (a pad name with a space, workspace `0`, proportion
  `1.5`, a malformed colour, an invalid rule name) is recorded with the
  builder call's `#[track_caller]` location and reported first by
  `validate`. `cmd([])` yields an empty program that `validate` rejects.
- **Validation** collects every problem, in this order: builder inputs;
  animation duration ≤ 1 s, scratchpad and preset timeouts in
  1 ms..=60 s;
  workspace definitions in range and unique; bindings (duplicate chord,
  workspace numbers in range, pads and presets defined, non-empty spawn
  commands, and for `ScaleOutput` (`invalid_scale`) a `Set` in
  `0.25..=8` and a finite `By`;
  then wheel bindings the same, `duplicate_wheel_binding` on the same
  modifiers and direction);
  autostart commands; scratchpads (unique, non-empty command, claimed by
  some rule's `scratchpad` effect); presets (`duplicate_preset`,
  `empty_preset`, `preset_app_without_matcher`, non-empty commands,
  each app's rule through `RuleSet::compile` alone, so placement must
  set a field, and workspace range; errors point at `App::new`); rules (`RuleSet::compile`, then
  workspace range and pads defined); appearance (finite, ≥ 0); bar
  (height ≥ 1, fonts when enabled, script commands; each listed
  widget's options, errors naming it as `right[3] (cpu)`; at most one
  `tray` and one `mpris`); outputs (`output`:
  duplicate names, scale non-finite, outside `0.25..=8` or not a
  multiple of 1/120 with the nearest one suggested, zero mode size or
  refresh, two outputs at one position); input (`input`: `accel_speed`
  outside `-1..=1`); wallpaper (`wallpaper`: an empty path or one neither
  absolute nor starting with `~/`; `workspace_out_of_range` for a
  workspace image above the count); polkit (`polkit`: `dim` non-finite
  or outside `0..=1`, a set font stack that is empty); backdrop (`backdrop_key`: a switch key
  the password field uses: one that types text without Ctrl, Alt or
  Super, Enter, Esc, Tab, Backspace, Ctrl+U, or a modifier alone). Not errors: a wallpaper file that
  does not exist (the client warns), no `Quit` binding, rule and output names
  (machine-specific), a configured mode the monitor does not offer
  (`warn!` naming the offered modes, then the size at its highest
  refresh, else the preferred mode), unknown xkb names (startup fails with
  `error[keymap]` naming layout, variant, options and model). Errors render as `error[code]: message` plus
  `  --> file:line:col` when the builder call is known.
- **Key binding contract.** A binding's identity is `(mods, keysym folded
  to lower case)`; `SHIFT` lives in `mods`, so `SUPER+SHIFT+a` and
  `SUPER+SHIFT+A` collide. The compositor looks up the pressed key the
  same way: every held modifier (`SUPER`, `CTRL`, `ALT`, `SHIFT` from
  xkb's effective state; Lock and NumLock ignored) plus the key's
  unshifted (level 1) keysym in the active layout, lowercased, so
  `SUPER+SHIFT+1` matches although xkb reports `exclam`. With a layout
  that has no Latin letters active (e.g. Cyrillic) letter bindings do not
  match; niri's "first Latin layout" fallback is the fix if it bites.
- `ValidConfig::into_parts() -> (WmConfig, RuleSet, ShellConfig)` hands the
  compiled rules to `wm::State::new` exactly once. `locus::run(Config)`
  validates and prints the errors, then installs a `tracing` subscriber,
  builds the compositor (`LOCUS_BACKEND=winit|udev|headless`; without it
  winit when `WAYLAND_DISPLAY` or `DISPLAY` is set, else udev; a backend
  not compiled in falls back to the other GPU backend, then headless; a
  winit `backend` failure adds a note suggesting `LOCUS_BACKEND=udev`),
  spawns autostart and runs until quit; a compositor failure prints
  `error[code]: message` and exits with failure.
- **No macros at first.** The builder is plain functions. A declarative
  `macro_rules!` sugar layer can come later on top of the same builder;
  proc-macros only if a measured ergonomics problem appears.
- **Deferred:** KDL/TOML hot-reload (the crate research recommends a hybrid).
  Schema types derive `serde::Deserialize` from day one, so a runtime file
  loader can be added without changing the schema. It is not built until the
  rebuild loop proves painful.
- The workspace's own `locus` binary uses `locus::default_config()`, so the
  project runs without a user crate.
