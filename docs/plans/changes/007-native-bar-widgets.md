# Change 007 Implementation Plan — Native bar widgets

Change request: the config template builds half of its bar from
`custom_script` widgets (`sh -c` with `awk`, `ip`, `bluetoothctl`,
`pactl`, `sensors`, `vmstat`, `free`, `date`). Replace each with a
first-party widget that reads its data directly, so the template has no
scripts left. Listed in [roadmap.md](../../roadmap.md#change-requests).
Builds on [bar.md](../../architecture/bar.md) (widgets, providers) and
[config.md](../../architecture/config.md) (`BarConfig`, validation).

## Scope recap

Seven new widget kinds, one per script in `config-template/src/main.rs`:

| Script | Widget | Source | Placeholders |
|---|---|---|---|
| `NET_SPEED` | `net_speed` | `/sys/class/net/<iface>/statistics/{rx,tx}_bytes`; interface of the default route from `/proc/net/route` unless `interface` is set | `{down}`, `{up}` (human units, `kB`/`MB`/`GB` per second) |
| `BLUETOOTH` | `bluetooth` | BlueZ on the system bus: `ObjectManager` of `org.bluez`, `Adapter1.Powered`, `Device1.{Connected,Alias}`, live via `InterfacesAdded/Removed` and `PropertiesChanged` | `{icon}`, `{devices}` (aliases joined by `separator`), `{count}`; `format_off` when no adapter is powered, `format_none` when nothing is connected |
| `MICROPHONE` | `microphone` | `PipeWire` default source (`default.audio.source`, `Audio/Source` nodes), same `Props` handling as the sink | `{icon}`, `{percent}`; `format_muted`; left click mutes, wheel moves by `step` up to `max` |
| `TEMPERATURE` | `temperature` | `/sys/class/hwmon/hwmon*/temp*_{input,label}`; `sensors` picks by label or hwmon `name` (`"Package id 0"`, `"Composite"`), empty takes the first `temp1_input` | `{icon}`, `{temp}` (hottest, °C), `{temps}` (each picked sensor joined by `separator`); `warning`/`critical` °C colour like battery |
| `CPU` | `cpu` | `/proc/stat` aggregate line, delta between ticks | `{icon}`, `{usage}` (percent, one decimal) |
| `MEMORY` | `memory` | `/proc/meminfo` `MemTotal`, `MemAvailable`, `SwapTotal`, `SwapFree` | `{icon}`, `{used}`, `{swap}` (percent, one decimal), `{used_gib}`, `{total_gib}` |
| `DATE` | `date` | the clock provider with its own `ClockOptions` (`widgets.date`, default `%a, %d %b %y`) | strftime, as `clock` |

The polled kinds (`net_speed`, `temperature`, `cpu`, `memory`) take
`interval_ms` (defaults 1000, 2000, 2000, 2000). Every kind has
`format`, `commands` and `style` like the existing system widgets.

The template then drops `sh`, `script()` and the seven script constants
and lists the new widgets with the same segment colours and icons.

Out of scope: per-instance options (two `cpu` widgets with different
formats), per-core CPU, GPU temperature through vendor tools, a
Bluetooth menu or connect-on-click (the template already binds
`bzmenu`), removing `custom_script` itself (it stays for user scripts).

## Sources of truth

- `proc(5)`: `/proc/stat`, `/proc/meminfo`, `/proc/net/route`.
- Kernel `Documentation/hwmon/sysfs-interface.rst`: `temp*_input` in
  millidegrees, `temp*_label`, `name`.
- Kernel `Documentation/ABI/testing/sysfs-class-net-statistics`.
- BlueZ `doc/org.bluez.Adapter.rst`, `doc/org.bluez.Device.rst`.
- `PipeWire` `default.audio.source` metadata key, as
  `default.audio.sink` in `providers/pipewire.rs`.
- Existing code it copies: `providers/sysfs.rs` (reader keeping the last
  good value, timer), `providers/dbus/network.rs` (system-bus watch,
  retry), `widgets/system.rs` (`Label` widgets), `validate.rs`
  (`check_format`, style decorations).
- The scripts in `config-template/src/main.rs` for today's output.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Widget per script, not a generic "sysinfo" widget | One kind per data source, each with its own options and placeholders | What was asked; matches `battery`/`volume`/`network`. |
| Options shape | New `WidgetOptions` fields `net_speed`, `bluetooth`, `microphone`, `temperature`, `cpu`, `memory`, `date`, all `#[serde(default)]` | Same per-kind model as today; old configs load unchanged. |
| `date` vs a second `clock` | Separate kind sharing `ClockOptions` and the clock provider (one timer at the finer unit of both) | Clock options are per kind; a second kind is the smallest way to get two formats in two segments. |
| Polling | One `providers/stats.rs` with a timer per configured polled kind; readers are pure functions over a root path | Testable against a temp dir like `sysfs.rs`; no thread. |
| First CPU / net sample | Hidden until the second sample | Usage and speed need a delta; showing `0` is wrong. |
| Microphone | Generalise the `PipeWire` session to track a default sink and a default source, each its own `Bound` and `Props`; `VolumeCommand` gains a target (`Sink`/`Source`) | One connection; the props code is already endpoint-agnostic. |
| Bluetooth | New `providers/dbus/bluetooth.rs` on the system bus, enabled through `DbusConfig::bluetooth` | Same thread and retry as `NetworkManager`; no `bluetoothctl` process every 5 s. |
| Wire format | `WidgetConfig` gains seven unit variants (snake_case names above); `BarHandoff` carries them | `WidgetConfig` is `#[non_exhaustive]`; the bar and compositor come from one release. IPC `PROTOCOL_VERSION` and event log `VERSION` unchanged. |
| Version | `0.1.4`, patch: backwards-compatible feature. Tagged (section has `### Added`), so the template moves to `v0.1.4` and the section states `IPC protocol version` (unchanged) | Process rules. |

## Files created / modified

- `crates/locus-config/src/bar.rs`: variants, `kind()`, option structs
  with `PLACEHOLDERS`, wire-form test.
- `crates/locus-config/src/validate.rs`: formats, intervals (> 0),
  style decorations, `warning <= critical` check for temperature.
- `crates/locus-bar/src/model.rs`: `SystemState` fields and
  `SystemUpdate` variants (`NetSpeed`, `Bluetooth`, `Microphone`,
  `Temperature`, `Cpu`, `Memory`, `Date`).
- `crates/locus-bar/src/providers/stats.rs` (new): cpu, memory,
  temperature, net speed readers and timers.
- `crates/locus-bar/src/providers/clock.rs`: drive `date` too.
- `crates/locus-bar/src/providers/pipewire.rs`, `volume.rs`,
  `engine` (`VolumeCommand` target): default source.
- `crates/locus-bar/src/providers/dbus/{mod.rs,bluetooth.rs}` (new).
- `crates/locus-bar/src/widgets/{mod.rs,system.rs}`: the seven widgets.
- `crates/locus-bar/src/transport/layer_shell.rs`: `Kinds`, provider
  start.
- `crates/locus/tests/snapshots/default_config__*.snap` if the default
  wire format changes (new `widgets.*` fields).
- `config-template/src/main.rs`, `config-template/Cargo.toml` (tag),
  `config-template/README.md` if it lists widgets.
- `docs/architecture/bar.md`, `docs/architecture/config.md`,
  `CHANGELOG.md`, `docs/roadmap.md`, `Cargo.toml` version, this plan.

## Phase A — Config schema

Variants, option structs, validation, wire-form and validation tests.
No bar code yet; unknown kinds are already hidden by the bar.

## Phase B — Polled widgets

`stats.rs` readers and timers; `cpu`, `memory`, `temperature`,
`net_speed` widgets; `date` on the clock provider.

## Phase C — Microphone

`PipeWire` default source, `VolumeCommand` target, `microphone` widget
with click and wheel.

## Phase D — Bluetooth

BlueZ watcher on the D-Bus thread, `bluetooth` widget.

## Phase E — Template, docs, version

Template without scripts, version `0.1.4`, changelog, architecture docs,
roadmap row.

## Tests

- Readers against fixture files in a temp dir: `/proc/stat` delta →
  usage; `/proc/meminfo` with and without swap; hwmon dirs with labels,
  without labels, picked by label and by `name`; `/proc/net/route`
  default interface and byte deltas; unreadable files keep the last
  value.
- Unit formatting: `kB`/`MB`/`GB` boundaries match the script's output.
- Widget labels (`widgets/system.rs` tests): each placeholder, hidden
  without state, temperature and colour thresholds, microphone muted.
- Microphone click/wheel map to `VolumeCommand` with `Source`;
  `volume::apply` unchanged for the sink.
- BlueZ: parsing `GetManagedObjects` output into state (pure function);
  `format_off` / `format_none` selection.
- Config: wire forms of the new variants, defaults load from `{}`,
  invalid placeholders and `interval_ms = 0` rejected.
- Template `config_is_valid` test passes.
- Manual: the template bar on hardware shows the same values as the
  scripts did (`vmstat`, `free`, `sensors`, `pactl`, `bluetoothctl`).
- `make ci` green.

## Definition of done

- The seven widgets work as above; the template has no `custom_script`.
- Tests above pass; `make ci` green.
- Version `0.1.4`, tagged; changelog `## [0.1.4]` with Added lines per
  widget and `IPC protocol version` line; template on `v0.1.4`.
- `bar.md`, `config.md` and the roadmap row updated.

## Open risks to watch during implementation

- hwmon numbering (`hwmon0`, …) changes between boots; match by `name`
  and label only, never by index.
- `PipeWire` source list includes monitor sources of sinks; only bind the
  node the `default.audio.source` metadata names.
- BlueZ may be absent; the widget must stay hidden without errors in the
  log beyond one `info`.
- The default-route interface can change (wifi ↔ ethernet); re-read it
  every tick and reset the delta on a change.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `VolumeCommand` gains a `Sink`/`Source` target | `VolumeCommand` unchanged; new `Click::Microphone(VolumeCommand)`, and `pipewire::command` takes an `Endpoint` | Keeps `volume::apply` and its tests untouched; the click already says which widget it came from. |
| BlueZ watcher beside `NetworkManager` | Both share one system-bus connection (`dbus::system`), `network::run` became `network::watch` | One connection and one retry loop instead of two. |
| Scripts' output reproduced | CPU counts iowait as idle (the `vmstat` script counted it busy); temperatures show whole degrees (`52°C`, the script `52.0°C`); speeds end in `/s` | Conventional CPU usage; the rest as the plan's placeholders describe them. |
| — | The template's microphone gets icons (`\u{f036c}`, muted `\u{f036d}`); the script showed none | The widget has an `{icon}` like volume. |

## Status

Done, version `0.1.4` (tagged by CI once `master` is green); manual
checks on hardware pending. CI tagging was removed in
[019](019-local-ci.md) before it ran, so `v0.1.4` was never tagged.

- Phases A–E implemented. `make ci` green: 869 tests, `cargo deny`,
  the template's `config_is_valid`.
- New tests: `locus-config` validation of every new option and the
  wire forms; `locus-bar` `tests/stats.rs` (readers against fixture
  trees), label and click tests in `tests/system.rs`, BlueZ against a
  fake service and as a pure parse in `tests/dbus.rs`, `rate` in
  `tests/format.rs`, two paint snapshots (`native_widgets`,
  `stats_widgets`), `Endpoint` unit test in `pipewire.rs`.
- Seen while testing: `script.rs::a_failing_continuous_script_is_restarted`
  times out now and then on `master` too (1 in 30 runs of the untouched
  `HEAD`); it failed the first `make ci` run here and passed the second.

| Deferred | Why | Where it would go |
|---|---|---|
| Manual check against `sensors`, `free`, `pactl`, `bluetoothctl` on hardware | Needs a real session | Before the next release notes |
| Per-instance options (two `cpu` widgets with different formats) | Out of scope | A later change to `WidgetConfig` |
| Bluetooth connect on click | Out of scope; the template binds `bzmenu` | A later change |
| Flaky `a_failing_continuous_script_is_restarted` | Exists on `master`, not touched here | Its own change request |
