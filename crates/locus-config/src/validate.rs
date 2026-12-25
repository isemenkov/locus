use std::collections::{HashMap, HashSet};
use std::time::Duration;

use locus_core::{
    Action, Command, PresetName, SCALE_DENOMINATOR, SCALE_RANGE, ScaleChange, ScratchpadName,
    WorkspaceNumber, WorkspaceRef, round_scale,
};
use locus_wm::WmConfig;

use crate::builder::BuildError;
use crate::config::{Loc, origin, origin_list};
use crate::format::{self, FormatError};
use crate::rules::{RuleError, RuleName, RuleSet};
use crate::{
    Appearance, BackdropConfig, BarConfig, BatteryOptions, Binding, BluetoothOptions,
    ClickCommands, ClockOptions, Config, ConfigError, ConfigErrorKind, ConfigErrors, CpuOptions,
    Decoration, InputConfig, KeyboardConfig, KeyboardLayoutOptions, LayoutOptions, MemoryOptions,
    MprisOptions, NetSpeedOptions, NetworkOptions, OutputConfig, PolkitConfig, SecretsConfig,
    TemperatureOptions, VolumeOptions, WallpaperConfig, WallpaperImage, WheelBinding, WidgetConfig,
    WorkspaceDef, XwaylandConfig,
};

pub(crate) const MAX_ANIMATION: Duration = Duration::from_millis(1000);
pub(crate) const MAX_SCRATCHPAD_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const MAX_PRESET_TIMEOUT: Duration = Duration::from_secs(60);

/// A [`Config`] that passed [`Config::validate`], with its rules compiled.
/// The only way to obtain one is through validation.
#[derive(Debug)]
pub struct ValidConfig {
    pub(crate) config: Config,
    pub(crate) rules: RuleSet,
    pub(crate) greeter: bool,
}

/// Everything in a [`ValidConfig`] besides the window-management core's
/// own [`WmConfig`] and [`RuleSet`].
#[derive(Clone, Debug, PartialEq)]
pub struct ShellConfig {
    pub bindings: Vec<Binding>,
    pub wheel_bindings: Vec<WheelBinding>,
    pub workspaces: Vec<WorkspaceDef>,
    pub appearance: Appearance,
    pub keyboard: KeyboardConfig,
    pub autostart: Vec<Command>,
    pub bar: BarConfig,
    pub outputs: Vec<OutputConfig>,
    pub input: InputConfig,
    pub xwayland: XwaylandConfig,
    pub wallpaper: WallpaperConfig,
}

impl ValidConfig {
    #[must_use]
    pub fn wm(&self) -> &WmConfig {
        &self.config.wm
    }

    #[must_use]
    pub fn rules(&self) -> &RuleSet {
        &self.rules
    }

    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.config.bindings
    }

    #[must_use]
    pub fn wheel_bindings(&self) -> &[WheelBinding] {
        &self.config.wheel_bindings
    }

    #[must_use]
    pub fn workspaces(&self) -> &[WorkspaceDef] {
        &self.config.workspaces
    }

    #[must_use]
    pub fn appearance(&self) -> &Appearance {
        &self.config.appearance
    }

    #[must_use]
    pub fn keyboard(&self) -> &KeyboardConfig {
        &self.config.keyboard
    }

    #[must_use]
    pub fn autostart(&self) -> &[Command] {
        &self.config.autostart
    }

    #[must_use]
    pub fn bar(&self) -> &BarConfig {
        &self.config.bar
    }

    #[must_use]
    pub fn outputs(&self) -> &[OutputConfig] {
        &self.config.outputs
    }

    #[must_use]
    pub fn input(&self) -> &InputConfig {
        &self.config.input
    }

    #[must_use]
    pub fn xwayland(&self) -> &XwaylandConfig {
        &self.config.xwayland
    }

    #[must_use]
    pub fn wallpaper(&self) -> &WallpaperConfig {
        &self.config.wallpaper
    }

    #[must_use]
    pub fn polkit(&self) -> &PolkitConfig {
        &self.config.polkit
    }

    #[must_use]
    pub fn secrets(&self) -> &SecretsConfig {
        &self.config.secrets
    }

    #[must_use]
    pub fn backdrop(&self) -> &BackdropConfig {
        &self.config.backdrop
    }

    /// Splits into what `locus_wm::State::new` takes and the rest.
    #[must_use]
    pub fn into_parts(self) -> (WmConfig, RuleSet, ShellConfig) {
        let c = self.config;
        let shell = ShellConfig {
            bindings: c.bindings,
            wheel_bindings: c.wheel_bindings,
            workspaces: c.workspaces,
            appearance: c.appearance,
            keyboard: c.keyboard,
            autostart: c.autostart,
            bar: c.bar,
            outputs: c.outputs,
            input: c.input,
            xwayland: c.xwayland,
            wallpaper: c.wallpaper,
        };
        (c.wm, self.rules, shell)
    }
}

impl Config {
    /// Checks everything the types cannot and compiles the rules.
    ///
    /// Checks run in this order, and every problem is reported:
    ///
    /// 1. builder inputs that could not become config data;
    /// 2. `wm`: animation duration at most 1 s, scratchpad and preset
    ///    timeouts in 1 ms ..= 60 s;
    /// 3. workspace definitions: numbers within `wm.workspaces`, each
    ///    defined once;
    /// 4. bindings: no two with the same [`chord`](Binding::chord),
    ///    workspace numbers in range, scratchpads and presets defined,
    ///    non-empty spawn commands; wheel bindings the same, on modifiers and wheel
    ///    direction;
    /// 5. autostart: non-empty commands;
    /// 6. scratchpads: unique names, non-empty commands, each named by some
    ///    rule's `scratchpad` effect; presets: unique names, at least one
    ///    app, each app with a matcher, a non-empty command, a rule that
    ///    [`RuleSet::compile`] accepts on its own and workspace numbers in
    ///    range;
    /// 7. rules: everything [`RuleSet::compile`] checks, then workspace
    ///    numbers in range and scratchpads defined;
    /// 8. appearance: border width and corner radius finite and `>= 0`;
    ///    the valid config's [`WmConfig::border_width`] is then the border
    ///    width;
    /// 9. bar: height at least 1, a non-empty font stack when enabled,
    ///    non-empty script and click commands, style paddings, workspaces
    ///    `item_padding`, minimap `bottom` and `label_gap`, spacing, margin
    ///    and decoration radii finite and `>= 0`, workspaces
    ///    `underline_width` and minimap `height` finite and `> 0`, icon
    ///    sizes finite,
    ///    `> 0` and at most the height, title and mpris
    ///    `max_chars` at least 1; then widget options: formats parse and
    ///    use only their widget's placeholders, clock formats format a
    ///    date, a clock time zone is non-empty and a valid offset when it
    ///    starts with `+`/`-` (names are checked by the bar), icon lists
    ///    are non-empty, battery `warning >= critical`, temperature
    ///    `warning <= critical`, volume and microphone `step >= 1` and
    ///    `max >= step`, a `net_speed` interface is a name, script and
    ///    polled widget `interval_ms >= 1`, `ipc_text` names
    ///    are `[a-z0-9_-]{1,64}` and unique within the bar;
    /// 10. outputs: names unique, scale finite, in `0.25..=8` and a
    ///     multiple of 1/120, mode size non-zero, `refresh_mhz` non-zero,
    ///     no two outputs at the same position;
    /// 11. input: touchpad and mouse `accel_speed` finite and in `-1..=1`;
    /// 12. wallpaper: paths non-empty and absolute or starting with `~/`,
    ///     workspace numbers in range;
    /// 13. polkit: `dim` finite and in `0..=1`, a set font stack non-empty;
    /// 14. backdrop: the switch key is not one the password field uses.
    ///
    /// Not checked: rule and output `name`s (machine-specific), whether a
    /// configured mode is offered (known only when the monitor is plugged
    /// in), xkb names (checked when the keymap is built), the presence of a
    /// `Quit` binding, whether a wallpaper file exists (the client warns).
    ///
    /// # Errors
    ///
    /// [`ConfigErrors`] with every problem found, in the order above.
    pub fn validate(mut self) -> Result<ValidConfig, ConfigErrors> {
        let mut v = Validator {
            config: &self,
            errors: Vec::new(),
        };
        v.builder();
        v.wm();
        v.workspaces();
        v.bindings();
        v.autostart();
        v.scratchpads();
        v.presets();
        let rules = v.rules();
        v.appearance();
        v.bar();
        v.outputs();
        v.input();
        v.wallpaper();
        v.polkit();
        v.backdrop();
        let errors = v.errors;
        match rules {
            Some(rules) if errors.is_empty() => {
                self.wm.border_width = self.appearance.border.width;
                Ok(ValidConfig {
                    config: self,
                    rules,
                    greeter: false,
                })
            }
            _ => Err(ConfigErrors(errors)),
        }
    }
}

fn scale_range() -> String {
    format!(
        "a number in {}..={}",
        SCALE_RANGE.start(),
        SCALE_RANGE.end()
    )
}

struct Validator<'a> {
    config: &'a Config,
    errors: Vec<ConfigError>,
}

impl Validator<'_> {
    fn push(&mut self, kind: ConfigErrorKind, at: Option<Loc>) {
        self.errors.push(ConfigError::new(kind, at));
    }

    fn builder(&mut self) {
        for (e, at) in &self.config.pending {
            self.push(e.clone().into(), Some(at));
        }
    }

    fn wm(&mut self) {
        let wm = &self.config.wm;
        if wm.animation.duration > MAX_ANIMATION {
            self.push(
                ConfigErrorKind::AnimationDuration {
                    ms: wm.animation.duration.as_millis(),
                },
                None,
            );
        }
        if wm.scratchpad_timeout.is_zero() || wm.scratchpad_timeout > MAX_SCRATCHPAD_TIMEOUT {
            self.push(
                ConfigErrorKind::ScratchpadTimeout {
                    ms: wm.scratchpad_timeout.as_millis(),
                },
                None,
            );
        }
        if wm.preset_timeout.is_zero() || wm.preset_timeout > MAX_PRESET_TIMEOUT {
            self.push(
                ConfigErrorKind::PresetTimeout {
                    ms: wm.preset_timeout.as_millis(),
                },
                None,
            );
        }
    }

    fn check_workspace(
        &mut self,
        number: WorkspaceNumber,
        context: impl FnOnce() -> String,
        at: Option<Loc>,
    ) {
        let count = self.config.wm.workspaces;
        if number.get() > count {
            self.push(
                ConfigErrorKind::WorkspaceOutOfRange {
                    number,
                    count,
                    context: context(),
                },
                at,
            );
        }
    }

    fn check_pad(
        &mut self,
        name: &ScratchpadName,
        context: impl FnOnce() -> String,
        at: Option<Loc>,
    ) {
        if !self.config.wm.scratchpads.iter().any(|d| d.name == *name) {
            self.push(
                ConfigErrorKind::UndefinedScratchpad {
                    name: name.clone(),
                    context: context(),
                },
                at,
            );
        }
    }

    fn check_preset(
        &mut self,
        name: &PresetName,
        context: impl FnOnce() -> String,
        at: Option<Loc>,
    ) {
        if !self.config.wm.presets.iter().any(|d| d.name == *name) {
            self.push(
                ConfigErrorKind::UndefinedPreset {
                    name: name.clone(),
                    context: context(),
                },
                at,
            );
        }
    }

    fn check_command(
        &mut self,
        command: &Command,
        context: impl FnOnce() -> String,
        at: Option<Loc>,
    ) {
        if command.program().is_empty() {
            self.push(ConfigErrorKind::EmptyCommand { context: context() }, at);
        }
    }

    fn workspaces(&mut self) {
        let c = self.config;
        let defs = &c.workspaces;
        let mut seen = HashSet::new();
        for (i, def) in defs.iter().enumerate() {
            let at = origin(&c.origins.workspaces, defs.len(), i);
            if !seen.insert(def.number) {
                self.push(
                    ConfigErrorKind::DuplicateWorkspaceDef { number: def.number },
                    at,
                );
            }
            self.check_workspace(def.number, || format!("workspace definition {i}"), at);
        }
    }

    fn bindings(&mut self) {
        let c = self.config;
        let bindings = &c.bindings;
        let at = |i| origin(&c.origins.bindings, bindings.len(), i);
        let mut seen = HashMap::new();
        for (i, b) in bindings.iter().enumerate() {
            if let Some(&first) = seen.get(&b.chord()) {
                self.push(
                    ConfigErrorKind::DuplicateBinding {
                        binding: b.to_string(),
                        index: i,
                        first,
                        first_location: at(first),
                    },
                    at(i),
                );
            } else {
                seen.insert(b.chord(), i);
            }
            self.check_action(&b.action, || format!("binding {i} `{b}`"), at(i));
        }
        let wheels = &c.wheel_bindings;
        let at = |i| origin(&c.origins.wheel_bindings, wheels.len(), i);
        let mut seen = HashMap::new();
        for (i, b) in wheels.iter().enumerate() {
            if let Some(&first) = seen.get(&b.chord()) {
                self.push(
                    ConfigErrorKind::DuplicateWheelBinding {
                        binding: b.to_string(),
                        index: i,
                        first,
                        first_location: at(first),
                    },
                    at(i),
                );
            } else {
                seen.insert(b.chord(), i);
            }
            self.check_action(&b.action, || format!("wheel binding {i} `{b}`"), at(i));
        }
    }

    fn check_action(&mut self, action: &Action, context: impl FnOnce() -> String, at: Option<Loc>) {
        match action {
            Action::FocusWorkspace(WorkspaceRef::Number(n))
            | Action::SendToWorkspace {
                target: WorkspaceRef::Number(n),
                ..
            } => self.check_workspace(*n, context, at),
            Action::ToggleScratchpad(name) => self.check_pad(name, context, at),
            Action::RunPreset(name) => self.check_preset(name, context, at),
            Action::Spawn(command) => self.check_command(command, context, at),
            Action::ScaleOutput {
                change: ScaleChange::Set(scale),
                ..
            } if !SCALE_RANGE.contains(scale) => self.push(
                ConfigErrorKind::InvalidScale {
                    context: context(),
                    value: *scale,
                    expected: scale_range(),
                },
                at,
            ),
            Action::ScaleOutput {
                change: ScaleChange::By(step),
                ..
            } if !step.is_finite() => self.push(
                ConfigErrorKind::InvalidScale {
                    context: context(),
                    value: *step,
                    expected: "a finite step".to_owned(),
                },
                at,
            ),
            _ => {}
        }
    }

    fn autostart(&mut self) {
        let c = self.config;
        let commands = &c.autostart;
        for (i, command) in commands.iter().enumerate() {
            let at = origin(&c.origins.autostart, commands.len(), i);
            self.check_command(command, || format!("autostart {i}"), at);
        }
    }

    fn scratchpads(&mut self) {
        let c = self.config;
        let pads = &c.wm.scratchpads;
        let mut seen = HashSet::new();
        for (i, pad) in pads.iter().enumerate() {
            let at = origin(&c.origins.scratchpads, pads.len(), i);
            if !seen.insert(&pad.name) {
                self.push(
                    ConfigErrorKind::DuplicateScratchpad {
                        name: pad.name.clone(),
                    },
                    at,
                );
                continue;
            }
            self.check_command(&pad.command, || format!("scratchpad `{}`", pad.name), at);
            let claimed = c
                .rules
                .iter()
                .any(|r| r.then.scratchpad.as_ref() == Some(&pad.name));
            if !claimed {
                self.push(
                    ConfigErrorKind::UnclaimedScratchpad {
                        name: pad.name.clone(),
                    },
                    at,
                );
            }
        }
    }

    fn presets(&mut self) {
        let c = self.config;
        let presets = &c.wm.presets;
        let mut seen = HashSet::new();
        for (i, preset) in presets.iter().enumerate() {
            let at = origin(&c.origins.presets, presets.len(), i);
            let app_origins = origin_list(&c.origins.preset_apps, presets.len(), i);
            if !seen.insert(&preset.name) {
                self.push(
                    ConfigErrorKind::DuplicatePreset {
                        name: preset.name.clone(),
                    },
                    at,
                );
                continue;
            }
            let pending_apps = c.pending.iter().any(|(e, _)| {
                matches!(e, BuildError::PresetAppMatcher { preset: p, .. } if *p == preset.name)
            });
            if preset.apps.is_empty() && !pending_apps {
                self.push(
                    ConfigErrorKind::EmptyPreset {
                        name: preset.name.clone(),
                    },
                    at,
                );
            }
            for (j, app) in preset.apps.iter().enumerate() {
                let app_at = app_origins
                    .and_then(|list| origin(list, preset.apps.len(), j))
                    .or(at);
                let context = || format!("preset `{}` rule `{}`", preset.name, app.rule.name);
                self.check_command(&app.command, context, app_at);
                if let Err(errors) = RuleSet::compile(vec![app.rule.clone()]) {
                    for e in errors.into_vec() {
                        self.push(ConfigErrorKind::Rule(e), app_at);
                    }
                }
                if let Some(n) = app.rule.then.workspace {
                    self.check_workspace(n, context, app_at);
                }
            }
        }
    }

    fn rules(&mut self) -> Option<RuleSet> {
        let c = self.config;
        let rules = &c.rules;
        let at = |i| origin(&c.origins.rules, rules.len(), i);
        let compiled = match RuleSet::compile(rules.clone()) {
            Ok(set) => Some(set),
            Err(errors) => {
                let mut cursor = 0;
                for e in errors.into_vec() {
                    let repeat = matches!(e, RuleError::DuplicateName(_));
                    let index = rule_of(&e).and_then(|name| {
                        let i = (cursor..rules.len()).find(|&i| {
                            rules[i].name == *name
                                && (!repeat || rules[..i].iter().any(|r| r.name == *name))
                        })?;
                        cursor = i;
                        Some(i)
                    });
                    self.push(ConfigErrorKind::Rule(e), index.and_then(at));
                }
                None
            }
        };
        for (i, rule) in rules.iter().enumerate() {
            let context = || format!("rule `{}`", rule.name);
            if let Some(n) = rule.then.workspace {
                self.check_workspace(n, context, at(i));
            }
            if let Some(pad) = &rule.then.scratchpad {
                self.check_pad(pad, context, at(i));
            }
        }
        compiled
    }

    fn appearance(&mut self) {
        let a = &self.config.appearance;
        for (field, value) in [
            ("border.width", a.border.width),
            ("corner_radius", a.corner_radius),
        ] {
            if !(value.is_finite() && value >= 0.0) {
                self.push(ConfigErrorKind::InvalidAppearance { field, value }, None);
            }
        }
    }

    fn outputs(&mut self) {
        let outputs = &self.config.outputs;
        let at = |i: usize| origin(&self.config.origins.outputs, outputs.len(), i);
        for (i, output) in outputs.iter().enumerate() {
            let mut error = |field: &'static str, value: String, expected: String| {
                self.errors.push(ConfigError::new(
                    ConfigErrorKind::InvalidOutput {
                        output: output.name.to_string(),
                        field,
                        value,
                        expected,
                    },
                    at(i),
                ));
            };
            if outputs[..i].iter().any(|o| o.name == output.name) {
                error(
                    "name",
                    output.name.to_string(),
                    "each output configured once".into(),
                );
            }
            if let Some(scale) = output.scale {
                if !(scale.is_finite() && SCALE_RANGE.contains(&scale)) {
                    error("scale", scale.to_string(), scale_range());
                } else if (scale * SCALE_DENOMINATOR - (scale * SCALE_DENOMINATOR).round()).abs()
                    > 1e-6
                {
                    let near = round_scale(scale);
                    error(
                        "scale",
                        scale.to_string(),
                        format!("a multiple of 1/120, such as {near}"),
                    );
                }
            }
            if let Some(mode) = output.mode {
                if mode.width == 0 || mode.height == 0 {
                    error(
                        "mode",
                        format!("{}x{}", mode.width, mode.height),
                        "a non-zero width and height".into(),
                    );
                }
                if mode.refresh_mhz == Some(0) {
                    error(
                        "mode.refresh_mhz",
                        "0".into(),
                        "millihertz above 0, such as 60000".into(),
                    );
                }
            }
            if let Some(position) = output.position
                && let Some(other) = outputs[..i].iter().find(|o| o.position == Some(position))
            {
                error(
                    "position",
                    format!("{position:?}"),
                    format!("a position {} does not have", other.name),
                );
            }
        }
    }

    fn polkit(&mut self) {
        let polkit = &self.config.polkit;
        let at = self.config.origins.polkit;
        let dim = polkit.dim;
        if !(dim.is_finite() && (0.0..=1.0).contains(&dim)) {
            self.push(
                ConfigErrorKind::InvalidPolkit {
                    field: "dim",
                    value: dim.to_string(),
                    expected: "a number in 0..=1",
                },
                at,
            );
        }
        if polkit.font.as_ref().is_some_and(Vec::is_empty) {
            self.push(
                ConfigErrorKind::InvalidPolkit {
                    field: "font",
                    value: "an empty list".to_owned(),
                    expected: "at least one family",
                },
                at,
            );
        }
    }

    fn backdrop(&mut self) {
        let backdrop = &self.config.backdrop;
        if backdrop.takes_a_field_key() {
            let key = crate::backdrop::chord(backdrop.toggle_mods, backdrop.toggle_key);
            let at = self.config.origins.backdrop;
            self.push(ConfigErrorKind::BackdropKey { key }, at);
        }
    }

    fn input(&mut self) {
        let input = &self.config.input;
        for (field, value) in [
            ("touchpad.accel_speed", input.touchpad.accel_speed),
            ("mouse.accel_speed", input.mouse.accel_speed),
        ] {
            if !(value.is_finite() && (-1.0..=1.0).contains(&value)) {
                self.push(
                    ConfigErrorKind::InvalidInput {
                        field,
                        value,
                        expected: "a number in -1..=1",
                    },
                    None,
                );
            }
        }
    }

    fn wallpaper(&mut self) {
        let c = self.config;
        let wallpaper = &c.wallpaper;
        if let Some(image) = &wallpaper.default {
            self.check_wallpaper(image, "default wallpaper", c.origins.wallpaper_default);
        }
        for (&number, image) in &wallpaper.workspaces {
            let at = c.origins.wallpaper_workspaces.get(&number).copied();
            self.check_workspace(number, || "wallpaper".to_owned(), at);
            self.check_wallpaper(image, &format!("wallpaper of workspace {number}"), at);
        }
    }

    fn check_wallpaper(&mut self, image: &WallpaperImage, context: &str, at: Option<Loc>) {
        let expected = if image.path.is_empty() {
            "non-empty"
        } else if !(image.path.starts_with('/') || image.path.starts_with("~/")) {
            "absolute or start with `~/`"
        } else {
            return;
        };
        self.push(
            ConfigErrorKind::InvalidWallpaper {
                context: context.to_owned(),
                path: image.path.clone(),
                expected,
            },
            at,
        );
    }

    fn bar(&mut self) {
        let bar = &self.config.bar;
        if bar.height == 0 {
            self.push(ConfigErrorKind::BarHeight, None);
        }
        if bar.enabled && bar.font.is_empty() {
            self.push(ConfigErrorKind::EmptyFontStack, None);
        }
        self.bar_style();
        self.bar_widgets();
    }

    fn check_clicks(&mut self, commands: &ClickCommands, context: &str) {
        for (button, command) in commands.iter() {
            self.check_command(command, || format!("{context} `{button}` command"), None);
        }
    }

    fn widget_error(&mut self, widget: &str, field: &str, value: String, expected: String) {
        self.push(
            ConfigErrorKind::InvalidWidget {
                widget: widget.to_owned(),
                field: field.to_owned(),
                value,
                expected,
            },
            None,
        );
    }

    fn check_format(&mut self, widget: &str, field: &str, template: &str, allowed: &[&str]) {
        if let Err(err) = format::check(template, allowed) {
            let expected = match err {
                FormatError::Unknown { .. } => {
                    let names: Vec<String> = allowed.iter().map(|n| format!("{{{n}}}")).collect();
                    format!("{err}; placeholders are {}", names.join(" "))
                }
                _ => format!("{err}; write `{{{{` and `}}}}` for literal braces"),
            };
            self.widget_error(widget, field, format!("{template:?}"), expected);
        }
    }

    fn check_icons(&mut self, widget: &str, icons: &[String]) {
        if icons.is_empty() {
            self.widget_error(
                widget,
                "icons",
                "[]".to_owned(),
                "at least one icon".to_owned(),
            );
        }
    }

    fn check_at_least_one(&mut self, widget: &str, field: &str, value: u32) {
        if value == 0 {
            self.widget_error(widget, field, "0".to_owned(), "at least 1".to_owned());
        }
    }

    fn bar_widgets(&mut self) {
        let bar = self.config.bar.clone();
        let mut names = HashSet::new();
        let mut singles = HashSet::new();
        for (group, widgets) in [
            ("left", &bar.left),
            ("center", &bar.center),
            ("right", &bar.right),
        ] {
            for (i, widget) in widgets.iter().enumerate() {
                let at = format!("{group}[{i}] ({})", widget.kind());
                if let Some(commands) = widget.commands() {
                    self.check_clicks(commands, &format!("bar widget {group}[{i}]"));
                }
                if matches!(widget, WidgetConfig::Tray(_) | WidgetConfig::Mpris(_))
                    && !singles.insert(widget.kind())
                {
                    self.widget_error(
                        &at,
                        widget.kind(),
                        "listed twice".to_owned(),
                        format!("at most one {} widget per bar", widget.kind()),
                    );
                }
                self.widget_options(&at, widget, &mut names);
            }
        }
    }

    fn widget_options<'a>(
        &mut self,
        at: &str,
        widget: &'a WidgetConfig,
        names: &mut HashSet<&'a str>,
    ) {
        match widget {
            WidgetConfig::Layout(layout) => {
                self.check_format(at, "format", &layout.format, &LayoutOptions::PLACEHOLDERS);
            }
            WidgetConfig::KeyboardLayout(keyboard) => self.check_format(
                at,
                "format",
                &keyboard.format,
                &KeyboardLayoutOptions::PLACEHOLDERS,
            ),
            WidgetConfig::Title(title) => self.check_at_least_one(at, "max_chars", title.max_chars),
            WidgetConfig::Clock(clock) => self.clock_options(at, clock),
            WidgetConfig::Battery(battery) => self.battery_options(at, battery),
            WidgetConfig::Volume(volume) | WidgetConfig::Microphone(volume) => {
                self.volume_options(at, volume);
            }
            WidgetConfig::Network(network) => self.network_options(at, network),
            WidgetConfig::NetSpeed(net_speed) => {
                self.check_format(
                    at,
                    "format",
                    &net_speed.format,
                    &NetSpeedOptions::PLACEHOLDERS,
                );
                if let Some(interface) = &net_speed.interface
                    && (interface.is_empty() || interface.contains('/'))
                {
                    self.widget_error(
                        at,
                        "interface",
                        format!("{interface:?}"),
                        "a network interface name".to_owned(),
                    );
                }
                self.check_at_least_one(at, "interval_ms", net_speed.interval_ms);
            }
            WidgetConfig::Bluetooth(bluetooth) => {
                for (field, template) in [
                    ("format", &bluetooth.format),
                    ("format_none", &bluetooth.format_none),
                    ("format_off", &bluetooth.format_off),
                ] {
                    self.check_format(at, field, template, &BluetoothOptions::PLACEHOLDERS);
                }
                self.check_icons(at, &bluetooth.icons);
            }
            WidgetConfig::Temperature(temperature) => self.temperature_options(at, temperature),
            WidgetConfig::Cpu(cpu) => {
                self.check_format(at, "format", &cpu.format, &CpuOptions::PLACEHOLDERS);
                self.check_icons(at, &cpu.icons);
                self.check_at_least_one(at, "interval_ms", cpu.interval_ms);
            }
            WidgetConfig::Memory(memory) => {
                self.check_format(at, "format", &memory.format, &MemoryOptions::PLACEHOLDERS);
                self.check_icons(at, &memory.icons);
                self.check_at_least_one(at, "interval_ms", memory.interval_ms);
            }
            WidgetConfig::Mpris(mpris) => {
                self.check_format(at, "format", &mpris.format, &MprisOptions::PLACEHOLDERS);
                self.check_at_least_one(at, "max_chars", mpris.max_chars);
            }
            WidgetConfig::CustomScript {
                command,
                interval_ms,
                ..
            } => {
                self.check_command(command, || format!("bar widget {at}"), None);
                if *interval_ms == Some(0) {
                    self.widget_error(
                        at,
                        "interval_ms",
                        "0".to_owned(),
                        "at least 1, or none to run the script once".to_owned(),
                    );
                }
            }
            WidgetConfig::IpcText { name, .. } => {
                if !is_bar_text_name(name) {
                    self.widget_error(
                        at,
                        "name",
                        format!("{name:?}"),
                        "1 to 64 of a-z, 0-9, `_` and `-`".to_owned(),
                    );
                } else if !names.insert(name.as_str()) {
                    self.widget_error(
                        at,
                        "name",
                        format!("{name:?}"),
                        "a name no other ipc_text widget of the bar uses".to_owned(),
                    );
                }
            }
            _ => {}
        }
    }

    fn clock_options(&mut self, widget: &str, clock: &ClockOptions) {
        for (field, value) in [
            ("format", Some(&clock.format)),
            ("alt_format", clock.alt_format.as_ref()),
        ] {
            if let Some(value) = value
                && let Err(err) = check_strftime(value)
            {
                self.widget_error(
                    widget,
                    field,
                    format!("{value:?}"),
                    format!("a strftime format ({err})"),
                );
            }
        }
        if let Some(zone) = &clock.timezone
            && !time_zone_plausible(zone)
        {
            self.widget_error(
                widget,
                "timezone",
                format!("{zone:?}"),
                "an IANA time zone name or an offset like +05:30".to_owned(),
            );
        }
    }

    fn network_options(&mut self, widget: &str, network: &NetworkOptions) {
        for (field, template) in [
            ("format_wifi", &network.format_wifi),
            ("format_ethernet", &network.format_ethernet),
            ("format_other", &network.format_other),
            ("format_disconnected", &network.format_disconnected),
        ] {
            self.check_format(widget, field, template, &NetworkOptions::PLACEHOLDERS);
        }
        self.check_icons(widget, &network.icons);
    }

    fn battery_options(&mut self, widget: &str, battery: &BatteryOptions) {
        for (field, template) in [
            ("format", &battery.format),
            ("format_charging", &battery.format_charging),
            ("format_full", &battery.format_full),
        ] {
            self.check_format(widget, field, template, &BatteryOptions::PLACEHOLDERS);
        }
        self.check_icons(widget, &battery.icons);
        if battery.warning < battery.critical {
            self.widget_error(
                widget,
                "warning",
                battery.warning.to_string(),
                format!("at least `critical` ({})", battery.critical),
            );
        }
    }

    fn volume_options(&mut self, widget: &str, volume: &VolumeOptions) {
        for (field, template) in [
            ("format", &volume.format),
            ("format_muted", &volume.format_muted),
        ] {
            self.check_format(widget, field, template, &VolumeOptions::PLACEHOLDERS);
        }
        self.check_icons(widget, &volume.icons);
        if volume.step == 0 {
            self.widget_error(widget, "step", "0".to_owned(), "at least 1".to_owned());
        } else if volume.max < volume.step {
            self.widget_error(
                widget,
                "max",
                volume.max.to_string(),
                format!("at least `step` ({})", volume.step),
            );
        }
    }

    fn temperature_options(&mut self, widget: &str, temperature: &TemperatureOptions) {
        self.check_format(
            widget,
            "format",
            &temperature.format,
            &TemperatureOptions::PLACEHOLDERS,
        );
        self.check_icons(widget, &temperature.icons);
        if temperature.warning > temperature.critical {
            self.widget_error(
                widget,
                "warning",
                temperature.warning.to_string(),
                format!("at most `critical` ({})", temperature.critical),
            );
        }
        self.check_at_least_one(widget, "interval_ms", temperature.interval_ms);
    }

    fn bar_style(&mut self) {
        let bar = &self.config.bar;
        let style = &bar.style;
        let mut lengths = vec![
            ("style.padding".to_owned(), style.padding),
            ("style.spacing".to_owned(), style.spacing),
            ("style.margin".to_owned(), style.margin),
            ("style.icon_gap".to_owned(), style.icon_gap),
        ];
        let mut decorations = vec![("style.decoration".to_owned(), Some(style.decoration))];
        let mut icon_sizes = vec![("style.icon_size".to_owned(), style.icon_size)];
        for (group, list) in [
            ("left", &bar.left),
            ("center", &bar.center),
            ("right", &bar.right),
        ] {
            for (i, widget) in list.iter().enumerate() {
                decorations.push((
                    format!("{group}[{i}].style.decoration"),
                    widget.style().decoration,
                ));
                icon_sizes.push((
                    format!("{group}[{i}].style.icon_size"),
                    widget.style().icon_size,
                ));
                for (field, size) in widget.state_icon_sizes() {
                    icon_sizes.push((format!("{group}[{i}].{field}"), Some(size)));
                }
                if let Some(gap) = widget.style().icon_gap {
                    lengths.push((format!("{group}[{i}].style.icon_gap"), gap));
                }
                if let Some(padding) = widget.style().padding {
                    lengths.push((format!("{group}[{i}].style.padding"), padding));
                }
                if let WidgetConfig::Workspaces(o) = widget {
                    if let Some(padding) = o.item_padding {
                        lengths.push((format!("{group}[{i}].item_padding"), padding));
                    }
                    let minimap = &o.minimap_style;
                    lengths.push((format!("{group}[{i}].minimap_style.bottom"), minimap.bottom));
                    if let Some(gap) = minimap.label_gap {
                        lengths.push((format!("{group}[{i}].minimap_style.label_gap"), gap));
                    }
                    for (field, value) in [
                        ("underline_width", o.underline_width),
                        ("minimap_style.height", minimap.height),
                    ] {
                        if !(value.is_finite() && value > 0.0) {
                            self.push(
                                ConfigErrorKind::InvalidBarStyle {
                                    field: format!("{group}[{i}].{field}"),
                                    value: f64::from(value),
                                    expected: "finite and > 0",
                                },
                                None,
                            );
                        }
                    }
                }
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "bar heights are small")]
        let height = bar.height as f32;
        for (field, size) in icon_sizes {
            if let Some(size) = size
                && !(size.is_finite() && size > 0.0 && size <= height)
            {
                self.push(
                    ConfigErrorKind::InvalidBarStyle {
                        field,
                        value: f64::from(size),
                        expected: "finite, > 0 and at most the bar height",
                    },
                    None,
                );
            }
        }
        for (field, decoration) in decorations {
            if let Some(Decoration::Pill { radius } | Decoration::Box { radius }) = decoration {
                lengths.push((format!("{field}.radius"), radius));
            }
        }
        for (field, value) in lengths {
            if !(value.is_finite() && value >= 0.0) {
                self.push(
                    ConfigErrorKind::InvalidBarStyle {
                        field,
                        value: f64::from(value),
                        expected: "finite and >= 0",
                    },
                    None,
                );
            }
        }
    }
}

/// `[a-z0-9_-]{1,64}`, the rule `set_bar_text` also enforces.
#[must_use]
pub fn is_bar_text_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Formats a fixed date with `format`.
fn check_strftime(format: &str) -> Result<(), String> {
    let date = jiff::civil::date(2024, 3, 9)
        .at(13, 5, 7, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .map_err(|err| err.to_string())?;
    jiff::fmt::strtime::format(format, &date)
        .map(drop)
        .map_err(|err| err.to_string())
}

/// Offsets are parsed; names wait for the bar, which has the database.
fn time_zone_plausible(zone: &str) -> bool {
    if zone.is_empty() {
        return false;
    }
    if zone.starts_with(['+', '-']) {
        return jiff::fmt::temporal::DateTimeParser::new()
            .parse_time_zone(zone)
            .is_ok();
    }
    !zone.chars().any(char::is_whitespace)
}

fn rule_of(e: &RuleError) -> Option<&RuleName> {
    match e {
        RuleError::DuplicateName(rule)
        | RuleError::InvalidRegex { rule, .. }
        | RuleError::InvalidGlob { rule, .. }
        | RuleError::EmptyCombinator { rule }
        | RuleError::NoEffects { rule }
        | RuleError::ConflictingEffects { rule }
        | RuleError::NoPositiveExample { rule }
        | RuleError::ExampleMismatch { rule, .. } => Some(rule),
        RuleError::InvalidName(_) | RuleError::TooManyRules { .. } => None,
    }
}
