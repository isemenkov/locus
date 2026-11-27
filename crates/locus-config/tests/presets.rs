#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::time::Duration;

use locus_config::rules::{Matcher, Pattern, RuleEffects, RuleExample, RuleName};
use locus_config::{App, Config, ConfigErrors, Key, Modifiers, Preset, cmd};
use locus_core::{Action, PresetName, WindowProps, WorkspaceNumber};

fn errors(config: Config) -> ConfigErrors {
    config.validate().unwrap_err()
}

fn claude() -> Preset {
    Preset::new("claude")
        .at_start(true)
        .key(Modifiers::SUPER, Key::c)
        .app(
            App::new(cmd(["firefox", "--new-window", "https://claude.ai/new"]))
                .app_id("firefox")
                .workspace(6)
                .slot(1),
        )
        .app(
            App::new(cmd([
                "firefox",
                "--private-window",
                "https://claude.ai/new",
            ]))
            .app_id("firefox")
            .workspace(6)
            .slot(2),
        )
}

#[test]
fn a_preset_builds_rules_examples_and_its_key() {
    let config = Config::builder()
        .preset(claude())
        .preset_timeout(Duration::from_secs(20))
        .build();
    assert_eq!(config.wm.preset_timeout, Duration::from_secs(20));
    let preset = &config.wm.presets[0];
    assert_eq!(preset.name.as_str(), "claude");
    assert!(preset.at_start);
    assert_eq!(preset.apps.len(), 2);
    let rule = &preset.apps[1].rule;
    assert_eq!(rule.name, RuleName::new("preset:claude/2").unwrap());
    assert_eq!(rule.when, Matcher::app_id("firefox"));
    assert_eq!(
        rule.then,
        RuleEffects::default()
            .with_workspace(WorkspaceNumber::new(6).unwrap())
            .with_slot(2)
    );
    assert_eq!(
        rule.examples,
        [RuleExample::matches(WindowProps::toplevel("firefox"))]
    );
    assert_eq!(preset.apps[0].command.args()[0], "--new-window");
    assert_eq!(
        config.bindings[0].action,
        Action::RunPreset(PresetName::new("claude").unwrap())
    );
    assert_eq!(config.rules.len(), 0);
    let valid = config.validate().unwrap();
    assert_eq!(valid.wm().presets.len(), 1);
}

#[test]
fn a_when_matcher_keeps_its_own_examples() {
    let config = Config::builder()
        .preset(
            Preset::new("web").app(
                App::new(cmd(["firefox"]))
                    .when(Matcher::title(Pattern::glob("*Jira*")))
                    .example_match(WindowProps::toplevel("firefox").with_title("Jira board"))
                    .example_reject("firefox")
                    .workspace(2),
            ),
        )
        .build();
    let rule = &config.wm.presets[0].apps[0].rule;
    assert_eq!(rule.examples.len(), 2);
    config.validate().unwrap();
}

#[test]
fn preset_errors_point_at_the_call() {
    let line = line!() + 4;
    let config = Config::builder()
        .preset(
            Preset::new("web").app(
                App::new(cmd(["firefox"]))
                    .when(Matcher::title("x"))
                    .workspace(2),
            ),
        )
        .build();
    let errors = errors(config);
    assert_eq!(errors.codes(), ["no_positive_example"]);
    let at = errors.errors()[0].location().unwrap();
    assert_eq!((at.file(), at.line()), (file!(), line));
    assert!(errors.to_string().contains("preset:web/1"), "{errors}");
}

#[test]
fn preset_checks() {
    let firefox = || App::new(cmd(["firefox"])).app_id("firefox").workspace(2);
    let cases: Vec<(Config, &[&str])> = vec![
        (
            Config::builder()
                .preset(Preset::new("web").app(firefox()))
                .preset(Preset::new("web").app(firefox()))
                .build(),
            &["duplicate_preset"],
        ),
        (
            Config::builder().preset(Preset::new("web")).build(),
            &["empty_preset"],
        ),
        (
            Config::builder()
                .preset(Preset::new("web").app(App::new(cmd(["firefox"])).workspace(2)))
                .build(),
            &["preset_app_without_matcher"],
        ),
        (
            Config::builder()
                .preset(Preset::new("web").app(App::new(cmd(["firefox"])).app_id("firefox")))
                .build(),
            &["no_effects"],
        ),
        (
            Config::builder()
                .preset(
                    Preset::new("web")
                        .app(App::new(cmd(Vec::<String>::new())).app_id("x").workspace(1)),
                )
                .build(),
            &["empty_command"],
        ),
        (
            Config::builder()
                .preset(Preset::new("web").app(App::new(cmd(["x"])).app_id("x").workspace(12)))
                .build(),
            &["workspace_out_of_range"],
        ),
        (
            Config::builder().preset(Preset::new("two words")).build(),
            &["invalid_preset_name"],
        ),
        (
            Config::builder()
                .bind(
                    Modifiers::SUPER,
                    Key::p,
                    Action::RunPreset(PresetName::new("ghost").unwrap()),
                )
                .build(),
            &["undefined_preset"],
        ),
        (
            Config::builder().preset_timeout(Duration::ZERO).build(),
            &["preset_timeout"],
        ),
        (
            Config::builder()
                .preset_timeout(Duration::from_millis(60_001))
                .build(),
            &["preset_timeout"],
        ),
    ];
    for (config, codes) in cases {
        assert_eq!(errors(config).codes(), codes);
    }
    Config::builder()
        .preset_timeout(Duration::from_secs(60))
        .build()
        .validate()
        .unwrap();
}
