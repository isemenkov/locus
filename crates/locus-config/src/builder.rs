use std::num::{NonZeroU8, NonZeroU32};
use std::panic::Location;
use std::time::Duration;

use locus_core::{
    Action, ColumnWidth, Command, CoreError, LayoutKind, OutputName, PresetName, Proportion,
    ScratchpadName, WindowProps, WindowRole, WorkspaceNumber,
};
use locus_wm::{PresetApp, PresetDef, ScratchpadDef};

use crate::anim::AnimationConfig;
use crate::config::Loc;
use crate::layout::{LayoutError, LayoutStyle};
use crate::rules::{Matcher, Pattern, Rule, RuleEffects, RuleError, RuleExample, RuleName};
use crate::{
    Appearance, Backdrop, BarConfig, Binding, ColorError, Config, ConfigErrorKind, InputConfig,
    Key, KeyboardConfig, Modifiers, Output, Polkit, Secrets, Wallpaper, Wheel, WheelBinding,
    WorkspaceDef,
};

/// A builder input that could not be turned into config data. Recorded
/// where the builder method was called and reported by `validate`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BuildError {
    NoWorkspaces,
    WorkspaceNumber,
    ScratchpadName(String),
    PresetName(String),
    PresetAppMatcher { preset: PresetName, app: usize },
    OutputName,
    Proportion(f32),
    Width,
    Gap(f64),
    RuleName(String),
    Color(ColorError),
}

impl From<BuildError> for ConfigErrorKind {
    fn from(e: BuildError) -> Self {
        match e {
            BuildError::NoWorkspaces => Self::NoWorkspaces,
            BuildError::WorkspaceNumber => Self::InvalidWorkspaceNumber,
            BuildError::ScratchpadName(s) => Self::Core(CoreError::InvalidScratchpadName(s)),
            BuildError::PresetName(s) => Self::Core(CoreError::InvalidPresetName(s)),
            BuildError::PresetAppMatcher { preset, app } => {
                Self::PresetAppWithoutMatcher { preset, app }
            }
            BuildError::OutputName => Self::Core(CoreError::EmptyOutputName),
            BuildError::Proportion(p) => Self::Core(CoreError::InvalidProportion(p)),
            BuildError::Width => Self::InvalidWidth,
            BuildError::Gap(g) => Self::Layout(LayoutError::InvalidGap(g)),
            BuildError::RuleName(s) => Self::Rule(RuleError::InvalidName(s)),
            BuildError::Color(e) => Self::Color(e),
        }
    }
}

type Pending = Vec<(BuildError, Loc)>;

/// Builds a [`Command`] from a program and its arguments.
///
/// An empty `argv` yields a command with an empty program, which
/// [`Config::validate`] rejects as `empty_command`.
#[must_use]
#[expect(
    clippy::missing_panics_doc,
    reason = "argv is made non-empty, Command::new's only error"
)]
pub fn cmd<I, S>(argv: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut argv: Vec<String> = argv.into_iter().map(Into::into).collect();
    if argv.is_empty() {
        argv.push(String::new());
    }
    #[expect(clippy::expect_used, reason = "argv is non-empty")]
    Command::new(argv).expect("non-empty argv")
}

/// Column width input: a bare `f32` is a proportion of the output's usable
/// width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Proportion(f32),
    /// Logical pixels.
    Fixed(u32),
}

impl From<f32> for Width {
    fn from(p: f32) -> Self {
        Self::Proportion(p)
    }
}

impl From<ColumnWidth> for Width {
    fn from(w: ColumnWidth) -> Self {
        match w {
            ColumnWidth::Proportion(p) => Self::Proportion(p.get()),
            ColumnWidth::Fixed(px) => Self::Fixed(px.get()),
        }
    }
}

impl Width {
    fn resolve(self) -> Result<ColumnWidth, BuildError> {
        match self {
            Self::Proportion(p) => Proportion::new(p)
                .map(ColumnWidth::Proportion)
                .map_err(|_| BuildError::Proportion(p)),
            Self::Fixed(px) => NonZeroU32::new(px)
                .map(ColumnWidth::Fixed)
                .ok_or(BuildError::Width),
        }
    }
}

fn workspace_number(n: u8) -> Result<WorkspaceNumber, BuildError> {
    WorkspaceNumber::new(n).ok_or(BuildError::WorkspaceNumber)
}

/// Fluent construction of a [`Config`].
///
/// Methods never fail or panic: an input that cannot become config data is
/// recorded with the caller's location and reported first by
/// [`Config::validate`].
#[derive(Debug, Default)]
#[must_use]
pub struct ConfigBuilder {
    config: Config,
}

impl Config {
    pub fn builder() -> ConfigBuilder {
        ConfigBuilder::default()
    }
}

impl ConfigBuilder {
    #[track_caller]
    fn record<T>(&mut self, result: Result<T, BuildError>) -> Option<T> {
        let at = Location::caller();
        result.map_err(|e| self.config.pending.push((e, at))).ok()
    }

    /// Workspaces per output, numbered from 1.
    #[track_caller]
    pub fn workspaces(mut self, count: u8) -> Self {
        if let Some(n) = self.record(NonZeroU8::new(count).ok_or(BuildError::NoWorkspaces)) {
            self.config.wm.workspaces = n;
        }
        self
    }

    #[track_caller]
    pub fn label(mut self, workspace: u8, label: impl Into<String>) -> Self {
        if let Some(def) = self.workspace_def(workspace) {
            def.label = Some(label.into());
        }
        self
    }

    #[track_caller]
    pub fn icon(mut self, workspace: u8, icon: impl Into<String>) -> Self {
        if let Some(def) = self.workspace_def(workspace) {
            def.icon = Some(icon.into());
        }
        self
    }

    #[track_caller]
    fn workspace_def(&mut self, workspace: u8) -> Option<&mut WorkspaceDef> {
        let number = self.record(workspace_number(workspace))?;
        let defs = &mut self.config.workspaces;
        let i = if let Some(i) = defs.iter().position(|d| d.number == number) {
            i
        } else {
            defs.push(WorkspaceDef {
                number,
                label: None,
                icon: None,
            });
            self.config.origins.workspaces.push(Location::caller());
            defs.len() - 1
        };
        defs.get_mut(i)
    }

    /// Layout of every workspace until changed.
    pub fn layout(mut self, kind: LayoutKind) -> Self {
        self.config.wm.default_layout = kind;
        self
    }

    /// Width of a new column unless a rule sets one.
    #[track_caller]
    pub fn default_width(mut self, width: impl Into<Width>) -> Self {
        if let Some(w) = self.record(width.into().resolve()) {
            self.config.wm.default_width = w;
        }
        self
    }

    /// Whether a new window takes focus unless a rule says otherwise.
    pub fn focus_new(mut self, focus: bool) -> Self {
        self.config.wm.focus_new = focus;
        self
    }

    /// Logical pixels between tiles and between tiles and the output edge.
    #[track_caller]
    pub fn gaps(mut self, inner: f64, outer: f64) -> Self {
        let style = LayoutStyle::new(inner, outer).map_err(|e| match e {
            LayoutError::InvalidGap(g) => BuildError::Gap(g),
        });
        if let Some(style) = self.record(style) {
            self.config.wm.style = style;
        }
        self
    }

    pub fn animation(mut self, animation: AnimationConfig) -> Self {
        self.config.wm.animation = animation;
        self
    }

    #[track_caller]
    pub fn bind(mut self, mods: Modifiers, key: Key, action: Action) -> Self {
        self.push_binding(Binding::new(mods, key, action), Location::caller());
        self
    }

    /// Runs `action` once per wheel step in direction `wheel` while
    /// exactly `mods` are held; those steps do not reach the window.
    #[track_caller]
    pub fn bind_wheel(mut self, mods: Modifiers, wheel: Wheel, action: Action) -> Self {
        self.config
            .wheel_bindings
            .push(WheelBinding::new(mods, wheel, action));
        self.config.origins.wheel_bindings.push(Location::caller());
        self
    }

    fn push_binding(&mut self, binding: Binding, at: Loc) {
        self.config.bindings.push(binding);
        self.config.origins.bindings.push(at);
    }

    /// Defines the pad, binds its key to
    /// [`ToggleScratchpad`](Action::ToggleScratchpad) and, with
    /// [`Scratchpad::app_id`], adds a rule `scratchpad:<name>` assigning
    /// windows with that app id to it.
    #[track_caller]
    pub fn scratchpad(mut self, pad: Scratchpad) -> Self {
        let at = Location::caller();
        self.config.pending.extend(pad.pending);
        let Some(name) = pad.name else {
            return self;
        };
        let first = !self.config.wm.scratchpads.iter().any(|d| d.name == name);
        self.config.wm.scratchpads.push(ScratchpadDef {
            name: name.clone(),
            command: pad.command,
            output: pad.output,
            icon: pad.icon,
            label: pad.label,
        });
        self.config.origins.scratchpads.push(at);
        if let Some((mods, key, key_at)) = pad.key {
            let action = Action::ToggleScratchpad(name.clone());
            self.push_binding(Binding::new(mods, key, action), key_at);
        }
        if let Some(app_id) = pad.app_id.filter(|_| first) {
            let rule_name = format!("scratchpad:{name}");
            if let Some(rule_name) = self.record(
                RuleName::new(rule_name.as_str()).map_err(|_| BuildError::RuleName(rule_name)),
            ) {
                let rule = Rule::new(
                    rule_name,
                    Matcher::app_id(app_id.as_str()),
                    RuleEffects::default().with_scratchpad(name),
                )
                .example(RuleExample::matches(WindowProps::toplevel(app_id)));
                self.push_rule(rule, at);
            }
        }
        self
    }

    /// Defines the preset, binds its key to
    /// [`RunPreset`](Action::RunPreset) and makes each app's rule
    /// `preset:<name>/<n>`, numbered from 1. An exact
    /// [`App::app_id`] without an [`App::example_match`] is its own
    /// example.
    #[track_caller]
    pub fn preset(mut self, preset: Preset) -> Self {
        let at = Location::caller();
        self.config.pending.extend(preset.pending);
        let Some(name) = preset.name else {
            for app in preset.apps {
                self.config.pending.extend(app.rule.pending);
            }
            return self;
        };
        let mut apps = Vec::new();
        let mut origins = Vec::new();
        for (i, app) in preset.apps.into_iter().enumerate() {
            self.config.pending.extend(app.rule.pending);
            let number = i + 1;
            let Some(when) = app.when else {
                self.config.pending.push((
                    BuildError::PresetAppMatcher {
                        preset: name.clone(),
                        app: number,
                    },
                    app.at,
                ));
                continue;
            };
            let mut examples = app.rule.examples;
            if let Matcher::AppId(Pattern::Exact(id)) = &when
                && !examples.iter().any(|e| e.should_match)
            {
                examples.push(RuleExample::matches(WindowProps::toplevel(id.as_str())));
            }
            let rule_name = format!("preset:{name}/{number}");
            let Ok(rule_name) = RuleName::new(rule_name.as_str()) else {
                self.config
                    .pending
                    .push((BuildError::RuleName(rule_name), app.at));
                continue;
            };
            apps.push(PresetApp {
                command: app.command,
                rule: Rule {
                    name: rule_name,
                    when,
                    then: app.rule.then,
                    examples,
                },
            });
            origins.push(app.at);
        }
        if let Some((mods, key, key_at)) = preset.key {
            let action = Action::RunPreset(name.clone());
            self.push_binding(Binding::new(mods, key, action), key_at);
        }
        self.config.wm.presets.push(PresetDef {
            name,
            at_start: preset.at_start,
            apps,
        });
        self.config.origins.presets.push(at);
        self.config.origins.preset_apps.push(origins);
        self
    }

    /// How long a launched preset app waits for its window before the
    /// next one is launched; 10 s by default.
    pub fn preset_timeout(mut self, timeout: Duration) -> Self {
        self.config.wm.preset_timeout = timeout;
        self
    }

    #[track_caller]
    pub fn rule(mut self, rule: RuleBuilder) -> Self {
        let at = Location::caller();
        self.config.pending.extend(rule.pending);
        let derived = describe(&rule.when);
        let name = if let Some(name) = rule.name {
            self.record(RuleName::new(name.as_str()).map_err(|_| BuildError::RuleName(name)))
                .or_else(|| RuleName::new(derived).ok())
        } else {
            self.record(RuleName::new(derived.as_str()).map_err(|_| BuildError::RuleName(derived)))
        };
        if let Some(name) = name {
            let rule = Rule {
                name,
                when: rule.when,
                then: rule.then,
                examples: rule.examples,
            };
            self.push_rule(rule, at);
        }
        self
    }

    fn push_rule(&mut self, rule: Rule, at: Loc) {
        self.config.rules.push(rule);
        self.config.origins.rules.push(at);
    }

    /// Spawned once at startup, in call order.
    #[track_caller]
    pub fn autostart(mut self, command: Command) -> Self {
        self.config.autostart.push(command);
        self.config.origins.autostart.push(Location::caller());
        self
    }

    pub fn appearance(mut self, appearance: Appearance) -> Self {
        self.config.appearance = appearance;
        self
    }

    /// Border width and the `#rrggbb[aa]` colours of the focused, other and
    /// urgent windows.
    #[track_caller]
    pub fn border(mut self, width: f64, active: &str, inactive: &str, urgent: &str) -> Self {
        self.config.appearance.border.width = width;
        if let Some(c) = self.color(active) {
            self.config.appearance.border.active = c;
        }
        if let Some(c) = self.color(inactive) {
            self.config.appearance.border.inactive = c;
        }
        if let Some(c) = self.color(urgent) {
            self.config.appearance.border.urgent = c;
        }
        self
    }

    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.config.appearance.corner_radius = radius;
        self
    }

    #[track_caller]
    pub fn background(mut self, colour: &str) -> Self {
        if let Some(c) = self.color(colour) {
            self.config.appearance.background = c;
        }
        self
    }

    /// The `#rrggbb[aa]` colour laid over everything below a dialog;
    /// `#00000000` disables it.
    #[track_caller]
    pub fn scrim(mut self, colour: &str) -> Self {
        if let Some(c) = self.color(colour) {
            self.config.appearance.scrim = c;
        }
        self
    }

    #[track_caller]
    fn color(&mut self, s: &str) -> Option<crate::Color> {
        self.record(crate::Color::hex(s).map_err(BuildError::Color))
    }

    pub fn keyboard(mut self, keyboard: KeyboardConfig) -> Self {
        self.config.keyboard = keyboard;
        self
    }

    pub fn bar(mut self, bar: BarConfig) -> Self {
        self.config.bar = bar;
        self
    }

    /// Settings for one connector; see [`Output`].
    #[track_caller]
    pub fn output(mut self, output: Output) -> Self {
        self.config.pending.extend(output.pending);
        if let Some(config) = output.config {
            self.config.outputs.push(config);
            self.config.origins.outputs.push(Location::caller());
        }
        self
    }

    pub fn input(mut self, input: InputConfig) -> Self {
        self.config.input = input;
        self
    }

    /// The polkit agent's settings; it runs by default.
    #[track_caller]
    pub fn polkit(mut self, polkit: Polkit) -> Self {
        self.config.pending.extend(polkit.pending);
        self.config.polkit = polkit.config;
        self.config.origins.polkit = Some(Location::caller());
        self
    }

    /// `locus-secrets`, the Secret Service: runs by default unless
    /// another keyring is there.
    pub fn secrets(mut self, secrets: Secrets) -> Self {
        self.config.secrets = secrets.config;
        self
    }

    /// The moving background of the login and the lock screen, and the
    /// key that hides it.
    #[track_caller]
    pub fn backdrop(mut self, backdrop: Backdrop) -> Self {
        self.config.backdrop = backdrop.config;
        self.config.origins.backdrop = Some(Location::caller());
        self
    }

    /// X11 apps on (the default) or off.
    pub fn xwayland(mut self, enabled: bool) -> Self {
        self.config.xwayland.enabled = enabled;
        self
    }

    /// The image of every workspace without its own, scaled with
    /// [`WallpaperMode::Fill`](crate::WallpaperMode::Fill). `path` is
    /// absolute or starts with `~/`.
    #[track_caller]
    pub fn wallpaper(self, path: impl Into<String>) -> Self {
        self.wallpaper_with(Wallpaper::new(path))
    }

    /// [`ConfigBuilder::wallpaper`] with a mode or colour.
    #[track_caller]
    pub fn wallpaper_with(mut self, wallpaper: Wallpaper) -> Self {
        self.config.pending.extend(wallpaper.pending);
        self.config.wallpaper.default = Some(wallpaper.image);
        self.config.origins.wallpaper_default = Some(Location::caller());
        self
    }

    /// The image of output workspaces numbered `workspace`; the last call
    /// for a number wins.
    #[track_caller]
    pub fn workspace_wallpaper(self, workspace: u8, path: impl Into<String>) -> Self {
        self.workspace_wallpaper_with(workspace, Wallpaper::new(path))
    }

    /// [`ConfigBuilder::workspace_wallpaper`] with a mode or colour.
    #[track_caller]
    pub fn workspace_wallpaper_with(mut self, workspace: u8, wallpaper: Wallpaper) -> Self {
        self.config.pending.extend(wallpaper.pending);
        if let Some(number) = self.record(workspace_number(workspace)) {
            self.config
                .wallpaper
                .workspaces
                .insert(number, wallpaper.image);
            self.config
                .origins
                .wallpaper_workspaces
                .insert(number, Location::caller());
        }
        self
    }

    #[must_use]
    pub fn build(self) -> Config {
        self.config
    }
}

/// A named drop-down window for [`ConfigBuilder::scratchpad`].
#[derive(Debug)]
#[must_use]
pub struct Scratchpad {
    name: Option<ScratchpadName>,
    command: Command,
    key: Option<(Modifiers, Key, Loc)>,
    output: Option<OutputName>,
    app_id: Option<String>,
    icon: Option<String>,
    label: Option<String>,
    pending: Pending,
}

impl Scratchpad {
    /// `name` must be non-empty without whitespace or control characters.
    #[track_caller]
    pub fn new(name: &str, command: Command) -> Self {
        let at = Location::caller();
        let mut pending = Vec::new();
        let name = ScratchpadName::new(name)
            .map_err(|_| pending.push((BuildError::ScratchpadName(name.to_owned()), at)))
            .ok();
        Self {
            name,
            command,
            key: None,
            output: None,
            app_id: None,
            icon: None,
            label: None,
            pending,
        }
    }

    #[track_caller]
    pub fn key(mut self, mods: Modifiers, key: Key) -> Self {
        self.key = Some((mods, key, Location::caller()));
        self
    }

    /// Pins the pad to this output while it is connected.
    #[track_caller]
    pub fn output(mut self, name: &str) -> Self {
        match OutputName::new(name) {
            Ok(n) => self.output = Some(n),
            Err(_) => self
                .pending
                .push((BuildError::OutputName, Location::caller())),
        }
        self
    }

    /// The app id `command`'s window opens with; adds a rule claiming such
    /// windows for this pad. Without it, some other rule must set
    /// `scratchpad` to this pad's name.
    pub fn app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = Some(app_id.into());
        self
    }

    /// Shown by the bar instead of the name's first letter, in the icon
    /// font; wins over [`Scratchpad::label`].
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Shown by the bar instead of the name's first letter.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// A named set of apps for [`ConfigBuilder::preset`], opened one at a
/// time by [`RunPreset`](Action::RunPreset): at start with
/// [`Preset::at_start`], by its key or by `locusctl action run-preset`.
#[derive(Debug)]
#[must_use]
pub struct Preset {
    name: Option<PresetName>,
    at_start: bool,
    apps: Vec<App>,
    key: Option<(Modifiers, Key, Loc)>,
    pending: Pending,
}

impl Preset {
    /// `name` must be non-empty without whitespace or control characters.
    #[track_caller]
    pub fn new(name: &str) -> Self {
        let at = Location::caller();
        let mut pending = Vec::new();
        let name = PresetName::new(name)
            .map_err(|_| pending.push((BuildError::PresetName(name.to_owned()), at)))
            .ok();
        Self {
            name,
            at_start: false,
            apps: Vec::new(),
            key: None,
            pending,
        }
    }

    /// Runs the preset once at startup, after the autostart commands.
    pub fn at_start(mut self, at_start: bool) -> Self {
        self.at_start = at_start;
        self
    }

    #[track_caller]
    pub fn key(mut self, mods: Modifiers, key: Key) -> Self {
        self.key = Some((mods, key, Location::caller()));
        self
    }

    /// Launched after the apps added before it, once their windows mapped
    /// or they gave up.
    pub fn app(mut self, app: App) -> Self {
        self.apps.push(app);
        self
    }
}

/// One app of a [`Preset`]: `command`, the window it is waited for by
/// ([`App::app_id`] or [`App::when`]) and where that window goes. The
/// first window that maps while the app waits, is no dialog and matches
/// is the app's own; the app is launched again only once that window
/// closed. Global rules place the window first, then the app's
/// placement overrides them; it always becomes a tile. The placement
/// must set at least one field.
#[derive(Debug)]
#[must_use]
pub struct App {
    command: Command,
    when: Option<Matcher>,
    rule: RuleBuilder,
    at: Loc,
}

impl App {
    #[track_caller]
    pub fn new(command: Command) -> Self {
        Self {
            command,
            when: None,
            rule: RuleBuilder::when(Matcher::all(Vec::new())),
            at: Location::caller(),
        }
    }

    /// A bare string is an exact match and needs no example; see
    /// [`Pattern`] for globs and regexes.
    pub fn app_id(self, pattern: impl Into<Pattern>) -> Self {
        self.when(Matcher::app_id(pattern))
    }

    /// Any matcher; it needs an [`App::example_match`] unless it is an
    /// exact app id.
    pub fn when(mut self, matcher: Matcher) -> Self {
        self.when = Some(matcher);
        self
    }

    /// A window the app's matcher must match.
    pub fn example_match(mut self, example: impl Into<Example>) -> Self {
        self.rule = self.rule.example_match(example);
        self
    }

    /// A window the app's matcher must not match.
    pub fn example_reject(mut self, example: impl Into<Example>) -> Self {
        self.rule = self.rule.example_reject(example);
        self
    }

    #[track_caller]
    pub fn workspace(mut self, workspace: u8) -> Self {
        self.rule = self.rule.workspace(workspace);
        self
    }

    #[track_caller]
    pub fn output(mut self, name: &str) -> Self {
        self.rule = self.rule.output(name);
        self
    }

    #[track_caller]
    pub fn width(mut self, width: impl Into<Width>) -> Self {
        self.rule = self.rule.width(width);
        self
    }

    pub fn layout(mut self, kind: LayoutKind) -> Self {
        self.rule = self.rule.layout(kind);
        self
    }

    /// The window's position in its track; see [`RuleBuilder::slot`].
    pub fn slot(mut self, slot: u8) -> Self {
        self.rule = self.rule.slot(slot);
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.rule = self.rule.focus(focus);
        self
    }
}

/// Window properties for a rule example; a bare string is a toplevel with
/// only that app id.
#[derive(Clone, Debug, PartialEq)]
pub struct Example(pub WindowProps);

impl From<&str> for Example {
    fn from(app_id: &str) -> Self {
        Self(WindowProps::toplevel(app_id))
    }
}

impl From<String> for Example {
    fn from(app_id: String) -> Self {
        Self(WindowProps::toplevel(app_id))
    }
}

impl From<WindowProps> for Example {
    fn from(props: WindowProps) -> Self {
        Self(props)
    }
}

/// Fluent construction of a [`Rule`] for [`ConfigBuilder::rule`]. Its name
/// defaults to a description of the matcher, e.g. `app_id=firefox`.
#[derive(Debug)]
#[must_use]
pub struct RuleBuilder {
    name: Option<String>,
    when: Matcher,
    then: RuleEffects,
    examples: Vec<RuleExample>,
    pending: Pending,
}

impl RuleBuilder {
    pub fn when(matcher: Matcher) -> Self {
        Self {
            name: None,
            when: matcher,
            then: RuleEffects::default(),
            examples: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// A bare string is an exact match; see [`Pattern`] for globs and
    /// regexes.
    pub fn app_id(pattern: impl Into<Pattern>) -> Self {
        Self::when(Matcher::app_id(pattern))
    }

    pub fn title(pattern: impl Into<Pattern>) -> Self {
        Self::when(Matcher::title(pattern))
    }

    pub fn role(role: WindowRole) -> Self {
        Self::when(Matcher::role(role))
    }

    pub fn all(matchers: impl IntoIterator<Item = Matcher>) -> Self {
        Self::when(Matcher::all(matchers.into_iter().collect()))
    }

    pub fn any(matchers: impl IntoIterator<Item = Matcher>) -> Self {
        Self::when(Matcher::any(matchers.into_iter().collect()))
    }

    pub fn not(matcher: Matcher) -> Self {
        Self::when(Matcher::not(matcher))
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[track_caller]
    fn record<T>(&mut self, result: Result<T, BuildError>) -> Option<T> {
        let at = Location::caller();
        result.map_err(|e| self.pending.push((e, at))).ok()
    }

    #[track_caller]
    pub fn workspace(mut self, workspace: u8) -> Self {
        if let Some(n) = self.record(workspace_number(workspace)) {
            self.then.workspace = Some(n);
        }
        self
    }

    #[track_caller]
    pub fn output(mut self, name: &str) -> Self {
        if let Some(n) = self.record(OutputName::new(name).map_err(|_| BuildError::OutputName)) {
            self.then.output = Some(n);
        }
        self
    }

    pub fn layout(mut self, kind: LayoutKind) -> Self {
        self.then.layout = Some(kind);
        self
    }

    #[track_caller]
    pub fn width(mut self, width: impl Into<Width>) -> Self {
        if let Some(w) = self.record(width.into().resolve()) {
            self.then.width = Some(w);
        }
        self
    }

    #[track_caller]
    pub fn scratchpad(mut self, name: &str) -> Self {
        let pad =
            ScratchpadName::new(name).map_err(|_| BuildError::ScratchpadName(name.to_owned()));
        if let Some(n) = self.record(pad) {
            self.then.scratchpad = Some(n);
        }
        self
    }

    pub fn as_dialog(mut self, as_dialog: bool) -> Self {
        self.then.as_dialog = Some(as_dialog);
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.then.focus = Some(focus);
        self
    }

    /// While the window is the focused tile of its workspace it is drawn
    /// above an open scratchpad and takes the keyboard from it.
    pub fn above_scratchpad(mut self, above: bool) -> Self {
        self.then.above_scratchpad = Some(above);
        self
    }

    /// The window's position in its track at map: before every column
    /// whose window has a higher slot, so slotted windows keep this order
    /// whatever order they open in.
    pub fn slot(mut self, slot: u8) -> Self {
        self.then.slot = Some(slot);
        self
    }

    /// A window the rule must match.
    pub fn example_match(mut self, example: impl Into<Example>) -> Self {
        self.examples.push(RuleExample::matches(example.into().0));
        self
    }

    /// A window the rule must not match.
    pub fn example_reject(mut self, example: impl Into<Example>) -> Self {
        self.examples.push(RuleExample::rejects(example.into().0));
        self
    }
}

fn describe(matcher: &Matcher) -> String {
    fn pattern(p: &Pattern) -> String {
        match p {
            Pattern::Exact(s) => s.clone(),
            Pattern::Glob(s) => format!("glob({s})"),
            Pattern::Regex(s) => format!("regex({s})"),
        }
    }
    fn list(xs: &[Matcher]) -> String {
        xs.iter().map(describe).collect::<Vec<_>>().join(", ")
    }
    match matcher {
        Matcher::AppId(p) => format!("app_id={}", pattern(p)),
        Matcher::Title(p) => format!("title={}", pattern(p)),
        Matcher::Role(WindowRole::Toplevel) => "role=toplevel".to_owned(),
        Matcher::Role(WindowRole::Dialog) => "role=dialog".to_owned(),
        Matcher::All(xs) => format!("all({})", list(xs)),
        Matcher::Any(xs) => format!("any({})", list(xs)),
        Matcher::Not(x) => format!("not({})", describe(x)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_with_empty_argv_has_empty_program() {
        assert_eq!(cmd(Vec::<String>::new()).program(), "");
        assert_eq!(cmd(["foot", "-e", "htop"]).args(), ["-e", "htop"]);
    }

    #[test]
    fn describe_names_matchers() {
        let m = Matcher::all(vec![
            Matcher::app_id("firefox"),
            Matcher::any(vec![
                Matcher::title(Pattern::glob("*PiP*")),
                Matcher::not(Matcher::role(WindowRole::Dialog)),
            ]),
            Matcher::title(Pattern::regex("^a$")),
        ]);
        assert_eq!(
            describe(&m),
            "all(app_id=firefox, any(title=glob(*PiP*), not(role=dialog)), title=regex(^a$))"
        );
    }

    #[test]
    fn width_inputs() {
        assert_eq!(
            Width::from(0.5).resolve(),
            Ok(ColumnWidth::Proportion(Proportion::new(0.5).unwrap()))
        );
        assert_eq!(Width::from(1.5).resolve(), Err(BuildError::Proportion(1.5)));
        assert_eq!(Width::Fixed(0).resolve(), Err(BuildError::Width));
        assert_eq!(
            Width::from(ColumnWidth::FULL).resolve(),
            Ok(ColumnWidth::FULL)
        );
    }
}
