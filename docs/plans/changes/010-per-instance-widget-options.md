# Change 010 Implementation Plan — Per-instance widget options

Change request: a bar's widget options live apart from its widget list,
in `bar.widgets.<kind>`, so a config sets them field by field
(`w.network.style = …; w.network.icons = …;` for every kind) and can
have only one set of options per kind (`date` exists only to get a
second clock). Move the options into the widget list: each entry of
`left`, `center` and `right` carries its own options, and a kind may
appear any number of times with different options. Listed in
[roadmap.md](../../roadmap.md#change-requests). Builds on
[bar.md](../../architecture/bar.md) (widgets, providers, model) and
[config.md](../../architecture/config.md) (`BarConfig`, validation).

## Scope recap

The config template's bar becomes:

```rust
right: vec![
    WidgetConfig::Network(NetworkOptions {
        style: right(GRAY1),
        icons: vec!["\u{f1eb}".into()],
        format_wifi: "{icon}".into(),
        ..Default::default()
    }),
    WidgetConfig::Cpu(CpuOptions {
        style: right(GRAY4),
        format: "\u{f0ee0} {usage} %".into(),
        ..Default::default()
    }),
    WidgetConfig::Clock(ClockOptions {
        style: right(GRAY4),
        format: "\u{f0e18} %a, %d %b %y".into(),
        ..Default::default()
    }),
    WidgetConfig::Clock(ClockOptions {
        style: right(GRAY5),
        format: "\u{f0150} %H:%M:%S".into(),
        ..Default::default()
    }),
],
```

- Every `WidgetConfig` kind except `custom_script` and `ipc_text` (which
  already carry their fields) becomes a newtype variant over its options
  struct: `Workspaces(WorkspacesOptions)`, `Layout(LayoutOptions)`,
  `Title(TitleOptions)`, `Clock(ClockOptions)`, `Battery(BatteryOptions)`,
  `Volume(VolumeOptions)`, `Microphone(VolumeOptions)`,
  `Network(NetworkOptions)`, `NetSpeed(NetSpeedOptions)`,
  `Bluetooth(BluetoothOptions)`, `Temperature(TemperatureOptions)`,
  `Cpu(CpuOptions)`, `Memory(MemoryOptions)`, `Tray(TrayOptions)`,
  `Mpris(MprisOptions)`.
- `BarConfig::widgets` and `WidgetOptions` are removed.
- `date` is removed: it is a `clock` with a date format.
- Every widget instance reads its own options. Instances whose provider
  takes options get their own provider: each `clock` its time zone and
  tick unit, each `battery` its device, each `temperature` its sensors,
  each `net_speed` its interface, each `cpu` / `memory` its interval.
- `WorkspacesOptions`, `LayoutOptions` and `TitleOptions` join
  `locus::prelude`.
- Constructors for the short form: `WidgetConfig::clock()`,
  `::network()`, … are not added; `WidgetConfig::Clock(Default::default())`
  is the spelling.

Out of scope: more than one `tray` (one `StatusNotifierWatcher` host per
bar) and more than one `mpris` (its `ignore` list filters the provider's
player choice); both stay at most one instance, enforced by validation.
Sharing one provider between instances with equal options (two `cpu`
widgets with the same interval read `/proc/stat` twice). Builder methods
on the option structs.

## Sources of truth

- `crates/locus-config/src/bar.rs`: today's `WidgetConfig`,
  `WidgetOptions`, option structs and their defaults
  (`VolumeOptions::microphone()`, `ClockOptions::date()`).
- `crates/locus-bar/src/widgets/mod.rs`: `AnyWidget::new`, `Instances`,
  `scripts()`, the per-instance pattern `custom_script` and `clock`
  already use.
- `crates/locus-bar/src/transport/layer_shell.rs`: `Kinds`,
  `start_providers`, `start_stats`, `start_dbus`.
- `crates/locus-bar/src/model.rs`: `SystemState`, `SystemUpdate`.
- `crates/locus-config/src/validate.rs`: `bar_widgets`, `text_options`,
  `stats_options`, `bar_style`, `bar_widget_list`.
- serde's externally tagged enum representation and `deserialize_with`
  on variants.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Where options live | In the widget's `WidgetConfig` variant, a newtype over the existing options struct | One place per widget; struct literals with `..Default::default()` read as one block; the options structs and their defaults are reused unchanged. |
| Wire form | Externally tagged: `{"network": {"format_wifi": "{icon}"}}`. A bare string (`"network"`) still deserializes to the kind with default options; serialization always writes the map form | Short form keeps hand-written JSON and the bar's tests readable; one form out keeps round trips simple. |
| `microphone` defaults | The variant deserializes its payload with `VolumeOptions::microphone()` as the base (`deserialize_with`), not `VolumeOptions::default()` | Keeps today's microphone icons and format when fields are left out. |
| `date` | Removed; `WidgetConfig::Clock(ClockOptions::date())` gives the same widget. `ClockOptions::date()` stays as a preset | Per-instance clocks make the kind redundant. |
| Per-instance state | Widgets of a kind with provider options get an instance index of that kind (as `Instances` counts clocks and scripts today). `SystemState` holds `BTreeMap<usize, T>` for `clock`, `battery`, `temperature`, `net_speed`, `cpu`, `memory`; `SystemUpdate` variants carry the index. Single-source kinds (`volume`, `microphone`, `network`, `bluetooth`, `tray`, `mpris`) keep one state; their instances differ only in display options | Matches the `scripts` pattern; each provider writes its own slot. |
| Providers | One provider per instance for the kinds above, started from that instance's options; D-Bus and `PipeWire` providers start once if any instance of their kind is listed | Simple and correct; deduplication is deferred. |
| `tray`, `mpris` count | Validation error on a second instance | Their provider options are per bar, not per widget. |
| Error paths | Validation errors name the instance: `bar.right[3].cpu.format` instead of `bar.widgets.cpu.format` | Points at the entry to fix when a kind appears twice. |
| Prelude | Adds `WorkspacesOptions`, `LayoutOptions`, `TitleOptions` | Needed to write their variants. |
| Wire version | `locus_ipc::PROTOCOL_VERSION` 1 → 2. The bar hand-off changes shape; a bar from another release otherwise ignores the old `widgets` key silently or fails on the map form. The bar already refuses a hand-off with another protocol | A clear error instead of a wrongly styled bar. Event log `VERSION` unchanged. |
| Version | `0.2.0`, minor: breaking (config builder API, `BarConfig` fields and `WidgetConfig` variants change, `date` removed, IPC protocol bump). Tagged; the template moves to `v0.2.0` and the section states `IPC protocol version 2` | Process rules for a breaking change before 1.0. |

## Files created / modified

- `crates/locus-config/src/bar.rs`: `WidgetConfig` variants, custom
  `Deserialize` accepting the bare-string form, `kind()`; remove
  `WidgetOptions`, `BarConfig::widgets`, `Date`; default `left`/`center`/
  `right` lists with default options.
- `crates/locus-config/src/validate.rs`: walk the widget lists and
  validate each instance's options with its path; at most one `tray` and
  one `mpris`.
- `crates/locus-config/src/lib.rs`: drop `WidgetOptions` export.
- `crates/locus/src/prelude.rs`: export changes.
- `crates/locus-ipc/src/lib.rs`: `PROTOCOL_VERSION = 2`.
- `crates/locus-bar/src/widgets/*.rs`: widgets hold their options (or an
  instance index plus options) instead of reading `handoff.bar.widgets`.
- `crates/locus-bar/src/model.rs`: per-instance state and updates.
- `crates/locus-bar/src/transport/layer_shell.rs`: `Kinds` from the
  lists, providers per instance.
- `crates/locus-bar/src/providers/{clock,stats,sysfs}.rs`: take the
  instance index for their updates.
- Tests: `crates/locus-config/tests/{serde,validate}.rs`,
  `crates/locus-bar/tests/{paint,system,session,dbus}.rs`,
  `crates/locus-bar/tests/common/mod.rs`; snapshots unchanged.
- `config-template/src/main.rs`: options inline in the lists, `date`
  becomes a `clock`; `config-template/Cargo.toml` tag `v0.2.0`;
  `config-template/README.md` bar section.
- `README.md`, `docs/architecture/{bar,config,scope}.md`,
  `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml` (version).

## Phase A — Config schema

`WidgetConfig` newtype variants, deserializer with the bare-string form
and the microphone base, removal of `WidgetOptions` and `date`,
validation per instance with indexed paths, prelude. `locus-config`
tests green; `locus-bar` not yet compiling is expected within the phase
only.

## Phase B — Bar per instance

Widgets carry their options; `SystemState`/`SystemUpdate` per instance
for clock, battery, temperature, net speed, cpu, memory; providers
started per instance. `PROTOCOL_VERSION` bump. All `locus-bar` tests
green with unchanged snapshots.

## Phase C — Template and docs

Template rewritten in the new form with the same rendered bar; docs,
changelog, version, template tag.

## Tests

- `serde.rs`: map form round-trips for every kind; bare string gives
  default options; `"microphone"` and `{"microphone": {}}` give
  `VolumeOptions::microphone()`; `"date"` and a top-level `widgets` key
  are rejected (unknown variant / field: decide by `deny_unknown_fields`
  on `BarConfig`, see risks); proptest `widget()` strategy covers
  options.
- `validate.rs`: a bad format in the second `cpu` reports
  `bar.right[1].cpu.format`; two `tray` or two `mpris` are rejected;
  every existing per-kind check still fires from a list entry.
- `locus-bar` `system.rs`: two `temperature` widgets with different
  sensors show their own values; two clocks with different time zones
  and formats; `ToggleClock` flips one instance only.
- `locus-bar` `paint.rs`: existing snapshots unchanged after moving
  options into the lists; one new snapshot with two `cpu` widgets in
  different styles.
- `config_is_valid` in the template.
- `make ci`.

## Definition of done

- Phases A–C merged; `make ci` green.
- Template bar renders as before (manual check in a session).
- `Cargo.toml` version `0.2.0`; `CHANGELOG.md` `## [0.2.0] - <date>`
  with `IPC protocol version 2; event log format version 1.`,
  **Breaking:** entries for the widget list form, `bar.widgets` and
  `date` removal and the protocol bump, and a migration example;
  template tag `v0.2.0`.
- Roadmap row and this plan's status filled; `bar.md`, `config.md`
  updated.

## Open risks to watch during implementation

- `BarConfig` is `#[serde(default)]` without `deny_unknown_fields`: an
  old config's `widgets` key would be ignored silently. Rust configs
  fail to compile instead, so this only bites hand-written JSON; add
  `deny_unknown_fields` to `BarConfig` only if it does not break other
  loading paths.
- Clock providers share one timer today (the finer unit of clock and
  date); per instance they become one timer each. Several clocks must
  still tick on the same second boundary.
- `#[non_exhaustive]` on `WidgetConfig` plus newtype variants: the
  bar's catch-all arm for unknown kinds stays.
- Paint snapshots depend on widget order and styles; any diff there
  means the move changed behaviour.

## Deviations

| Planned | Implemented | Why |
|---|---|---|
| `locus_ipc::PROTOCOL_VERSION` 1 → 2; changelog states `IPC protocol version 2` | Stays 1; the changelog says `locus-bar` must come from the same release | Wire format versions stay put before 1.0 (decided during implementation); the bump is still minor for the workspace. |
| Error paths `bar.right[3].cpu.format` | `bar widget right[1] (cpu): \`format\`` | Fits the existing `bar_widget` message shape, which already names the field after the colon. |
| Variant deserializer via `deserialize_with` only | `#[serde(remote = "Self")]` derive plus a hand-written `Deserialize` that takes a bare string through `WidgetConfig::with_defaults` and a map through the derived one; `microphone` reads its map through a remote `MicrophoneOptions` with `VolumeOptions::microphone` as default | serde has no attribute for "string or map" on an externally tagged enum. |
| `"date"` and a top-level `widgets` key rejected | `"date"` fails as an unknown variant; `widgets` is ignored, `deny_unknown_fields` not added | `BarConfig` is `#[serde(default)]` and older hand-offs carry other keys; Rust configs using `widgets` or `Date` fail to compile, which is where users meet the change. |
| `README.md`, `docs/architecture/scope.md` updated | Left as they are | Neither names `date` or `bar.widgets`. |
| `system.rs`: two clocks with different time zones | Per-instance state covered for `temperature` and `cpu`; clocks through per-instance toggles (`toggle_indexes_count_every_clock`) | Not written; time zone resolution itself is unchanged, only called once per instance. |

## Status

Planned 2026-10-13. Done 2026-10-13: phases A–C landed with the
deviations above, version `0.2.0` (tagged, template on `v0.2.0`, IPC
protocol version 1); `make ci` green, 886 tests. Existing paint
snapshots unchanged; one new (`two_instances_of_a_kind_keep_their_own_options`).
The default wire-format snapshots (`serde__default_bar_wire_format`,
`default_config__default_config_wire_format`) changed to the map form
as expected. Manual check of the template bar in a session pending.

Manual checks run by the maintainer 2026-10-31, nested and on hardware: all passed.

| Deferred | Why | Where it would go |
|---|---|---|
| One provider shared by instances with equal options | Correct without it; costs one extra `/proc` read per duplicate | `layer_shell.rs` provider start, keyed by options |
| Several `tray` / `mpris` instances | Provider options are per bar | Move `icon_theme` / `ignore` to bar level, then lift the limit |
| Rejecting an old `widgets` key in hand-written JSON | `deny_unknown_fields` on `BarConfig` needs every loading path checked | `crates/locus-config/src/bar.rs` `BarConfig` serde attributes |
| Test for clocks in different time zones | Zone resolution unchanged; per-instance clock state covered by toggle tests | `crates/locus-bar/tests/system.rs` with fixed-offset zones |
