# Bar (`locus-bar`)

**Decision:** a first-party separate process, spawned and supervised by the
compositor, drawing on a `zwlr_layer_shell_v1` surface. This reconciles the
two source documents. The design chat wants an *integrated* bar with native
core widgets; the crate research wants an *external* layer-shell client for
crash isolation. It is integrated in product terms (same workspace, same
config, native Rust widgets, minimap fed by the compositor's IPC event
stream) and external in process terms (a bar crash never takes the session
down; the supervisor restarts it with backoff).

```
locus-bar/src/
  main.rs           reads the BarHandoff JSON from stdin (or --config FILE) → run → exit code
  lib.rs            read_handoff / parse_handoff (protocol check), run
  error.rs          BarError + code(): bar_config, bar_incompatible, wayland, font, io
  model.rs          BarModel (hand-off + last StateSnapshot + SystemState), OutputView
                    per output, View { output, system }, SystemUpdate
  engine/
    layout.rs       horizontal widget layout: left/center/right groups, padding, margins
    decor.rs        decorations: powerline arrows, pills, rounded boxes (tiny-skia paths)
    text.rs         cosmic-text: font stacks, fallbacks, per-widget font, rich spans
    format.rs       {placeholder} rendering, icon bands, H:MM, clipping
    paint.rs        Engine: Widget → tiny-skia Pixmap; Button, Click and its commands
    menu.rs         tray menu levels: layout, paint, MenuNav (keys and pointer)
  widgets/          workspaces (+ minimap + scratchpad zone), layout, title (step 11);
                    clock, system (battery, volume, microphone, network,
                    net_speed, bluetooth, temperature, cpu, memory, mpris, script,
                    ipc_text), tray (step 12)
  providers/        data sources:
                    locus_ipc (event stream, bar texts), clock (wall-clock timer),
                    sysfs (battery: timer + uevent socket), stats (cpu, memory,
                    temperature, net_speed: /proc and /sys on timers),
                    script (children, LineSplitter),
                    backoff, volume (cube-root arithmetic), pipewire (feature `pipewire`),
                    dbus/ (feature `dbus`: NetworkManager, BlueZ, MPRIS, SNI tray, icons,
                    dbusmenu;
                    zbus on its own thread)
  transport/
    layer_shell.rs  smithay-client-toolkit layer surface per output, input → widget hit-test
    layer_shell/menu.rs  tray menus as xdg_popups of the bar surface, raw wl_keyboard
```

- **Config skeleton** (`locus_config::BarConfig`, step 7): `enabled`,
  `position` (top/bottom), `height`, `font` (stack), and `left`/`center`/
  `right` lists of `WidgetConfig`, a `#[non_exhaustive]` enum with a
  variant per widget above plus `CustomScript { command, interval_ms,
  style, commands }` and `IpcText { name, style, commands }`. Steps 11–12
  add widget options and decorations behind `#[serde(default)]`, never by
  renaming; `"clock"` and `{"custom_script": {"command": …}}` still parse.
- **Hand-off.** The supervisor writes `BarHandoff { locus, protocol,
  bar, workspaces, appearance, scratchpads }` to stdin. A `protocol`
  other than the bar's `locus_ipc::PROTOCOL_VERSION` exits 3
  (`bar_incompatible`, not restarted); another `locus` version only warns.
  Exit 0 on Wayland EOF, 1 on any other error.
- **Model.** IPC events are triggers only: subscribe `all`, then `state`;
  each read that brought events asks for one more `state` once the last is
  answered, and the reply replaces the snapshot. `WorkspaceSnapshot.track`
  carries resolved widths for shown workspaces. `OutputView` is per
  output: its workspaces, active track and layout, the title of the
  focused window (focused output) or of the active workspace's remembered
  focus, unpinned scratchpads plus pinned ones open there. Next to it,
  `SystemState` (the time of each clock, clock instances showing their
  alternate format, battery, network speed, temperatures, CPU usage and
  memory by instance, volume, microphone, network, Bluetooth, tray items,
  MPRIS, script lines by instance, bar texts) is the same on every output; providers change it only
  through `SystemState::apply(SystemUpdate) -> bool`, which bumps
  `generation` on a real change. A surface records `(OutputView, width,
  scale, generation, hovered part)` of its committed buffer and redraws
  when any differs: an idle session commits only on clock ticks.
- **Widget = pure view.** `trait Widget { measure; paint; hit(view, x,
  button) -> Vec<Click>; scroll(view, x, steps) -> Vec<Click>; hover(view,
  x) -> Option<part>; shrinkable; style }` over `View { output, system }`, enum-dispatched (`AnyWidget`).
  The one-line system widgets implement `Label` (text and colour, click
  commands, built-in click and wheel) and get `Widget` from it. `Click =
  Wm(Action) | Volume(ToggleMute | Adjust {delta, max}) | Microphone(same)
  | Mpris {player,
  PlayPause | Next | Previous} | Tray {item, Activate | SecondaryActivate
  | ContextMenu {x, y} | Scroll(steps)} | TrayMenu {item, x, width} |
  ToggleClock(instance)`. A left click
  on workspace → `FocusWorkspace(n)`, minimap segment → `FocusWindow(id)`,
  scratchpad → `ToggleScratchpad`, layout → `CycleLayout`, volume and
  microphone → mute, MPRIS → play/pause, clock → its
  alternate format, tray item →
  `Activate` (middle `SecondaryActivate`); the right button, or the left
  on `ItemIsMenu`, opens the item's menu: `TrayMenu` when it exports a
  `dbusmenu`, else `ContextMenu` at the item's bar-surface position. The wheel walks workspaces, the track over the
  minimap, the volume or microphone by `step` up to `max`, MPRIS tracks,
  or scrolls a
  tray item (smooth scrolling: one step per 15 px). A configured
  `ClickCommands` entry replaces a button's built-in action with
  `Wm(Spawn(cmd))`, so programs open on the clicked output with the
  compositor's environment. When the clicks hold a `Wm` and the bar's
  output is not focused, `FocusOutput(name)` comes first. Compositor
  actions go over IPC one request at a time, in order; the rest go to
  their provider.
- **Tray menus.** `TrayMenu` asks the D-Bus thread to follow the item's
  `com.canonical.dbusmenu` (`providers/dbus/menu.rs`): `AboutToShow(0)`,
  `GetLayout(0, -1)` parsed into `Menu { items: [MenuItem { id, label
  (mnemonic `_` removed), enabled, visible, toggle: None | Check(on) |
  Radio(on), separator, children }] }`, re-read on `LayoutUpdated` and
  `ItemsPropertiesUpdated` until closed, sent back as
  `SystemUpdate::Menu`. The transport (`transport/layer_shell/menu.rs`)
  opens the first level as an `xdg_popup` of the bar's layer surface
  (`get_popup`), anchored under the item, with a grab on the click's
  serial, and each open submenu as a child popup beside its row. The
  engine measures and paints a level (`engine/menu.rs`: rows of the bar's
  height, thin separators, check/radio marks, a `>` for submenus, dim
  disabled rows, the selection tinted with the accent) and `MenuNav`
  moves through it: Up/Down skip separators, disabled and hidden rows and
  wrap, Right/Enter open a submenu, Enter or a click chooses a leaf
  (`Event(id, "clicked")`, the menu closes), Left/Esc close one level,
  Esc on the root or the compositor's `popup_done` close it all; the
  pointer selects on hover. Keys arrive on a raw `wl_keyboard` (evdev
  codes, no xkb).
- **Formats.** Every system text widget takes `{placeholder}` formats
  (`{{`/`}}` escape; one parser in `locus_config::format`, rendering in
  `engine/format.rs`); validation rejects unknown placeholders. Icon
  placeholders pick from `icons` lists in equal bands of the level
  (charge, volume over `0..=max`, wifi strength, CPU and memory percent,
  the hottest sensor over `0..=critical`, connected Bluetooth devices;
  muted volume and microphone from `icons_muted` unless it is empty);
  defaults are ASCII (`BAT`, `VOL`, `MUTE`, `MIC`, `WIFI`, `ETH`, `OFF`,
  `BT`, `TEMP`, `CPU`, `MEM`). Network speeds read `kB/s` below 1 MiB/s,
  then `MB/s`, then `GB/s`; temperatures `52°C`. Clock formats
  are `jiff` strftime with an optional time zone (offset or IANA name;
  names are resolved at bar start, `bar_config` when unknown). `layout`
  takes `{name}` and `{icon}` (`LayoutIcons` per layout kind);
  `keyboard_layout` takes `{short}`, `{name}` and `{icon}` (its `icons`
  map by short name, else `{short}`) and switches layouts on a left click
  and the wheel.
- **Icon size.** Widgets draw a `text::Line`: text and icon pieces in
  order. `{icon}` values and workspace and scratchpad icons are icon pieces whatever
  their characters; other text is cut into icons (Private Use Area and
  emoji characters, `text::pieces`) and the rest. `Cx::measure` and
  `Cx::draw` shape each piece as its own run, icons at `icon_size` (the
  line's own `Line::icon_size`, else the widget's `WidgetStyle`, else
  `BarStyle`, else the text size), each run centred on the bar's middle.
  A label sets the line's size from the option of the state it draws:
  `icon_size_<state>` beside each `format_<state>` (`volume` /
  `microphone` `icon_size_muted`, `battery` `icon_size_charging` and
  `icon_size_full`, `network` `icon_size_wifi`, `_ethernet`, `_other`
  and `_disconnected`, `bluetooth` `icon_size_none` and `icon_size_off`;
  the base `format` keeps the style chain), `layout.icon_sizes`
  (`LayoutIconSizes` per layout kind) and `keyboard_layout.icon_sizes`
  (by short name). Validation holds every one to the `style.icon_size`
  rule: finite, > 0 and at most the bar height. `icon_gap` (same chain, default 0) adds
  logical pixels between each icon and the text next to it, on top of
  the format's own spacing. A width limit cuts the run it falls in with
  `…` and drops the rest; widths within 0.01 px of the room count as
  fitting (`Cx::limit`), since rooms are rebuilt from measured widths
  through padding and decoration and float round-off would otherwise
  cut a widget given exactly its width. Tray icons take the same
  `icon_size` chain, else bar height − 2 × the tray's padding.
- **Hiding.** A widget is hidden while its source is absent or its
  format renders empty. `hide_<state>` options (default `false`) hide it
  in a state that has a format: `bluetooth.hide_disconnected`
  (`format_none`) and `hide_off` (`format_off`), `battery.hide_full`
  (`Full` or `NotCharging`), `network.hide_disconnected`,
  `volume`/`microphone` `hide_muted`, `mpris.hide_paused` (paused or
  stopped).
- **Layout and style.** Left from the left edge, right from the right,
  center centred and shifted clear of both; on overflow the title (else
  the last left widget) shrinks with `…`, then widgets are hidden.
  `BarConfig.style: BarStyle` (colours, padding, spacing, margin,
  `Decoration { None, Pill, Box, Powerline }`; accent and urgent default
  to the border colours; a powerline's ends follow its neighbours in the
  group: flat at the screen edge, a tip toward anything else at the
  front, a notch around the tip of a same-way powerline at the back,
  flat otherwise), all `#[serde(default)]`. Each `WidgetConfig` in
  `left`, `center` and `right` carries its own options and `WidgetStyle`
  overrides (`Cpu(CpuOptions)`, …; font, colours, decoration,
  `icon_size`, `icon_gap`, `padding` left and right inside the widget),
  resolved once into `Look` by `Cx::resolve`, so one kind may be listed several
  times with different options; a bare kind name on the wire reads as
  that kind with default options. At most one `tray` and one `mpris`. Fonts:
  the first installed family of a stack, missing ones warned once, none
  at all → `font`; `LOCUS_BAR_FONTS` replaces system fonts (tests).
- **Rendering is transport-agnostic:** the engine paints into a CPU
  `Pixmap`. Moving the bar in-process later would only mean a new transport
  that hands the pixmap to `locus-render`, with no widget changes.
- **Providers.** Started only for configured kinds (`Sources::of`).
  Clock, battery, temperature, CPU, memory and network speed run one
  provider per listed widget, indexed per kind in list order (left,
  center, right) as `AnyWidget::new` counts them in `Instances`; the
  D-Bus and `PipeWire` kinds share one provider. Clock: a calloop
  timer re-armed each tick to the next wall-clock boundary of the finest
  unit its formats show (second for `%S %T %s %r %X %c`, else minute).
  Battery: `/sys/class/power_supply` system batteries (`scope = Device`
  skipped, `device` selects one) combined by energy, re-read every 30 s
  and on `NETLINK_KOBJECT_UEVENT` datagrams of `SUBSYSTEM=power_supply`;
  a failed read keeps the last value; no battery hides it. Stats
  (`providers/stats.rs`), each instance on its own `interval_ms` timer, a
  failed read keeping the last value: CPU busy share between two
  `/proc/stat` samples (idle and iowait idle), memory `MemTotal −
  MemAvailable` and swap from `/proc/meminfo`, temperatures from
  `/sys/class/hwmon/*/temp*_input` picked in the configured order by
  `temp*_label` or chip `name` (none configured: the first sensor;
  never by `hwmonN`, which changes between boots), network speed from
  `/sys/class/net/<iface>/statistics/{rx,tx}_bytes` over the elapsed
  time, the interface set or the up default route with the lowest
  metric in `/proc/net/route`, re-read each tick; CPU and speed show
  from the second sample, a new interface or counters going back start
  over. Volume and microphone (feature `pipewire`): the PipeWire loop's
  fd is a calloop `Generic` source, each wakeup one `iterate(0)`; follows
  the `default` metadata's `default.audio.sink` and
  `default.audio.source` nodes' `Props` (`channelVolumes`, `mute`),
  binding only the endpoints shown (sources include `Audio/Source/Virtual`
  nodes), shown as the cube root of the loudest channel; commands write
  `Props` keeping the channel balance; daemon gone → hidden, reconnect
  after 1 s doubling to 30 s. Scripts: `std::process::Command` children (stdin
  null, stderr shared), each run in its own process group, stdout a calloop source read once per wakeup
  through a `LineSplitter` (1 KiB lines); continuous scripts show each
  line and restart on failure with `Backoff` (1 s doubling to 30 s, reset
  after 60 s alive), interval scripts show the last line of each run and
  skip ticks while a run is alive; a child whose stdout closed is reaped
  without blocking (killed after 2 s). `script::start` returns a `Script`
  guard holding the only strong reference to its runner (loop sources
  hold `Weak` and remove themselves once it is gone); `Bar` keeps the
  guards, so the scripts die when the bar exits. A kill sends `SIGKILL`
  to the run's group, so a shell script's own children go too, and only
  while the child is unreaped, so the group id cannot have been reused;
  std has no `killpg` and `unsafe_code` is denied, so this uses rustix's
  `process` feature (`kill_process_group`). A run that exits on its own
  keeps any background children it left. A bar killed by a signal does
  not stop its scripts.
  IPC text: the provider asks `bar_texts` after `state` and applies
  `bar_text_changed`; a disconnect clears the texts. Keyboard layout:
  the `state` reply's `keyboard` and each `keyboard_layout_changed` set
  `SystemState::keyboard`; a disconnect clears it.
- **No polling shell-outs** for core widgets: battery reads sysfs on uevent/
  timer, CPU, memory, temperature and network speed read `/proc` and
  `/sys` on timers, volume and microphone listen to PipeWire, the tray,
  MPRIS, network and Bluetooth listen on D-Bus. Only `custom_script` spawns processes, from the bar itself so
  they inherit its environment; click commands go through the compositor.
- **D-Bus thread** (feature `dbus`, started only for network, Bluetooth,
  MPRIS or tray): `zbus` 6 on its own runtime, zruntime. The thread body
  runs under `zbus::block_on`, so this thread drives the thread's
  zruntime runtime: connection I/O, zbus's tasks and the timers (30 s
  retry, 100 ms tray restart, `SharedRuntime::sleep`) all run here, and
  zruntime starts its `zruntime` helper thread only for work left after
  the call returns (shutdown). The services share `Rc<Ctx>`, so they run
  as local tasks of an `async-executor` `LocalExecutor` nested in that
  call: zruntime's `spawn_local` needs a `LocalRuntime`, which would
  leave zbus's shared runtime to the helper. `zruntime` is a direct
  dependency (features `runtime`, `helper`) for the timer only; `zbus`
  takes `default-rt`, `proxy`, `service`, plus `object-manager` in tests
  for the fake BlueZ. A test checks the bar adds no thread but
  `locus-bar-dbus`. Updates go out over `calloop::channel`, commands come in
  over `async-channel`. Addresses come from `DbusAddresses::from_env` in
  the bar (tests pass a private bus). A bus that cannot be reached hides
  its widgets, is warned about once and retried every 30 s. Every call on
  the bar's connections gives up after 25 s (`METHOD_TIMEOUT`, libdbus's
  default reply timeout), so a peer that never answers fails that call.
  `DbusThread::stop(limit)` sends `Stop` and waits up to `limit` for the
  thread, then leaves it to end with the process; dropping the thread
  (the bar's exit) waits `STOP_LIMIT`, 2 s, and warns when it is still
  running. Network: any
  `PropertiesChanged` from NetworkManager or its name changing hands
  re-reads `PrimaryConnection` → `Type`, `Id`, wifi access point `Ssid`
  and `Strength`. Bluetooth shares that system-bus connection: any
  signal from `org.bluez` (`InterfacesAdded`/`Removed`,
  `PropertiesChanged`) or its name changing hands re-reads
  `GetManagedObjects`; shown are whether any `Adapter1` is `Powered` and
  the `Device1`s `Connected` by `Alias` (else `Name`, else `Address`),
  sorted; no `BlueZ` or no adapter hides it. MPRIS: players from `ListNames` and `NameOwnerChanged`
  (`ignore` by short name), refreshed on their `PropertiesChanged`; shown
  is the last to switch to `Playing` among those playing, else the last
  to play, else the newest. Tray: owns `org.kde.StatusNotifierWatcher`
  when free and serves it (the object is served before the name is
  requested, so no registration finds the name without it), else follows
  the running watcher (and starts over when it changes hands); registers
  `StatusNotifierHost-<pid>`. Registrations come from the bar's own
  watcher over a channel, or from the running watcher's signals, never
  both. Items are read (`GetAll`, including their `Menu` path) on
  registration and refetched on their signals, each read a task of its
  own (one per item: a newer read replaces the older, a read of an item
  that went away is cancelled), so an item that never answers holds up
  only itself; items are dropped with their bus name. Icons are resolved on this thread: `IconPixmap` ARGB32 (the
  smallest size at least the icon's, else the largest) to premultiplied
  RGBA; `IconName` in `IconThemePath`, then the `tray.icon_theme` through
  `freedesktop-icons`, PNG by `tiny-skia`, SVG by `resvg`; attention
  icons while `NeedsAttention`; by-name cache cleared past 128 entries.
  Icon size: `widgets::tray_icon_size` at the largest output scale.
  Tokio stays out of this crate too.
- **Features.** `pipewire` and `dbus`, both default. Without one its
  widgets are hidden and the bar says so once at `info`. `make ci` lints
  `--all-features` and `locus-bar --no-default-features`.
- **Minimap:** the workspaces widget draws, for the active workspace, a thin
  second line split into one segment per column. Segment widths are
  proportional to the column widths; the viewport is highlighted and the
  focused column marked. It comes from the snapshot's `track`, so the
  first state already has it. The strip is 3 px high, 2 px above the
  bar's bottom edge, with a 1 px viewport outline on whole pixels
  around it. The item that carries the strip draws no bottom line
  (neither its state's nor its `hover` look's `underline`), so the
  strip keeps that `bottom` gap; Stack, Grid, empty workspaces and
  `minimap: false` keep their line.
- **Workspace items.** A workspace item's text is its icon, else its
  label, else its number; a scratchpad item's is its icon, else its
  label, else its name's first letter uppercased (`Scratchpad::icon` /
  `label`, read from the handoff's `scratchpads`). Each item is its text
  plus `item_padding` (else the widget's `style.padding`, else the
  bar's) on both sides; the widget's outer edges keep its padding. `workspace` (`occupied`, `empty`,
  `active`, `urgent`, `hover`) and `scratchpad` (`closed`, `pending`,
  `open`, `urgent`, `hover`) set an `ItemStyle { foreground, background,
  underline }` per state. Workspace states layer field by field: base
  `occupied` or `empty`, `active` over it, `urgent` over both; text
  colour falls back to the built-in widget foreground, `dim`, `accent`,
  `urgent`. Scratchpad states are one per status; `pending` takes
  `open`'s unset fields. `hover` goes over the item under the pointer.
  Paint per item: background (full item rectangle, not anti-aliased so
  neighbours meet without a seam), underline (`underline_width`, on the
  bottom edge; skipped on the item with a minimap), text, minimap. `minimap_style`
  sets the strip's `background` (fill behind it, none by default),
  `column` (unfocused, default `dim`), `focused` (default accent),
  `viewport` outline (default widget foreground), `height` (3) and
  `bottom` (2, gap above the bottom line); `label_gap` centres the
  active item's text in the room above the strip less that gap,
  instead of on the bar.
- **Hover.** The transport keeps the pointer's logical x per surface
  (set on enter and motion, cleared on leave) and asks
  `Engine::hover` for the `HoverKey { group, widget, part }` under it;
  the key is part of the redraw key, so motion repaints only when the
  hovered part changes. `Engine::paint` passes the pointer to widgets as
  `Cx::pointer`. Only the workspaces widget has a hover look; the
  default `Widget::hover` is `None`.
