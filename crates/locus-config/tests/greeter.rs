#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_config::{
    App, Backdrop, BackdropMode, BarConfig, Config, GreeterHandoff, Key, KeyboardConfig,
    LockHandoff, Modifiers, Output, Polkit, PolkitHandoff, Preset, RuleBuilder, Scratchpad,
    SecretsMode, ValidConfig, Wheel, cmd,
};
use locus_core::Action;

const SUPER: Modifiers = Modifiers::SUPER;

fn everything() -> ValidConfig {
    Config::builder()
        .workspaces(4)
        .label(1, "web")
        .gaps(3.0, 5.0)
        .border(2.0, "#112233", "#445566", "#778899")
        .corner_radius(7.0)
        .keyboard(KeyboardConfig {
            layout: "us,ua".into(),
            ..KeyboardConfig::default()
        })
        .bind(SUPER, Key::Return, Action::Spawn(cmd(["foot"])))
        .bind(SUPER, Key::q, Action::Quit)
        .bind(SUPER, Key::slash, Action::Lock)
        .bind(SUPER, Key::space, Action::NextKeyboardLayout)
        .bind(
            SUPER | Modifiers::SHIFT,
            Key::space,
            Action::PrevKeyboardLayout,
        )
        .bind_wheel(SUPER, Wheel::Up, Action::Spawn(cmd(["foot"])))
        .rule(
            RuleBuilder::app_id("firefox")
                .workspace(1)
                .example_match("firefox"),
        )
        .scratchpad(Scratchpad::new("term", cmd(["foot"])).app_id("pad"))
        .preset(
            Preset::new("work")
                .at_start(true)
                .app(App::new(cmd(["firefox"])).app_id("firefox").workspace(1)),
        )
        .autostart(cmd(["nm-applet"]))
        .bar(BarConfig {
            font: vec!["Bar Font".into()],
            ..BarConfig::default()
        })
        .output(Output::new("DP-1").scale(1.5))
        .wallpaper("/w.jpg")
        .polkit(Polkit::new().dim(0.3).accent("#abcdef"))
        .backdrop(
            Backdrop::new()
                .lock(BackdropMode::Hidden)
                .toggle(Modifiers::CTRL, Key::b),
        )
        .build()
        .validate()
        .unwrap()
}

#[test]
fn only_the_look_the_input_and_the_outputs_stay() {
    let user = everything();
    let (appearance, keyboard) = (*user.appearance(), user.keyboard().clone());
    let (outputs, input) = (user.outputs().to_vec(), user.input().clone());
    let backdrop = user.backdrop().clone();
    assert!(!user.is_greeter());

    let greeter = user.for_greeter();
    assert!(greeter.is_greeter());
    assert_eq!(greeter.appearance(), &appearance);
    assert_eq!(greeter.keyboard(), &keyboard);
    assert_eq!(greeter.outputs(), outputs);
    assert_eq!(greeter.input(), &input);
    assert_eq!(greeter.backdrop(), &backdrop);

    let actions: Vec<_> = greeter
        .bindings()
        .iter()
        .map(|b| b.action.clone())
        .collect();
    assert_eq!(
        actions,
        [Action::NextKeyboardLayout, Action::PrevKeyboardLayout]
    );
    assert_eq!(greeter.wheel_bindings(), []);
    assert_eq!(greeter.autostart(), []);
    assert_eq!(greeter.workspaces(), []);
    assert_eq!(greeter.wm().presets.len(), 0);
    assert_eq!(greeter.wm().scratchpads.len(), 0);
    assert!(greeter.rules().is_empty());
    assert!(!greeter.bar().enabled);
    assert!(!greeter.xwayland().enabled);
    assert!(!greeter.polkit().enabled);
    assert_eq!(greeter.secrets().mode, SecretsMode::Off);
    assert!(greeter.wallpaper().is_empty());
}

#[test]
fn the_card_looks_like_the_users_polkit_card() {
    let card = PolkitHandoff::new(&everything(), 7).style();
    assert_eq!(card.font, ["Bar Font"]);
    let handoff = GreeterHandoff::new(&everything().for_greeter(), 7);
    assert_eq!(handoff.style, card);
    assert_eq!(handoff.protocol, 7);
    let json = serde_json::to_string(&handoff).unwrap();
    assert_eq!(
        serde_json::from_str::<GreeterHandoff>(&json).unwrap(),
        handoff
    );
}

#[test]
fn each_screen_gets_its_own_backdrop_mode_and_the_same_key() {
    let login = GreeterHandoff::new(&everything().for_greeter(), 7).backdrop;
    let lock = LockHandoff::new(&everything(), 7).backdrop;
    assert_eq!(login.mode, BackdropMode::Animated);
    assert_eq!(lock.mode, BackdropMode::Hidden);
    for backdrop in [login, lock] {
        assert_eq!((backdrop.mods, backdrop.key), (Modifiers::CTRL, Key::b));
        assert_eq!(backdrop.key_name(), "CTRL+b");
    }
}

#[test]
fn the_lock_screen_looks_like_the_users_polkit_card() {
    let handoff = LockHandoff::new(&everything(), 7);
    assert_eq!(handoff.style, PolkitHandoff::new(&everything(), 7).style());
    assert_eq!(handoff.protocol, 7);
    let json = serde_json::to_string(&handoff).unwrap();
    assert_eq!(serde_json::from_str::<LockHandoff>(&json).unwrap(), handoff);
}
