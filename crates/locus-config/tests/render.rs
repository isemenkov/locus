use std::time::Duration;

use locus_config::{Config, Key, Modifiers, RuleBuilder, Scratchpad, cmd};
use locus_core::Action;

fn broken() -> Config {
    let mut config = Config::builder()
        .workspaces(4)
        .label(5, "five")
        .bind(Modifiers::SUPER, Key::q, Action::Close)
        .bind(Modifiers::SUPER, Key::Q, Action::Quit)
        .scratchpad(Scratchpad::new("my term", cmd(["foot"])))
        .scratchpad(Scratchpad::new("music", cmd(["ncspot"])).key(Modifiers::SUPER, Key::m))
        .rule(RuleBuilder::app_id("firefox").workspace(7))
        .rule(
            RuleBuilder::title(locus_config::rules::Pattern::regex("(unclosed"))
                .name("editor")
                .focus(false)
                .example_match("x"),
        )
        .build();
    config.wm.animation.duration = Duration::from_millis(1500);
    config
}

#[test]
fn errors_read_like_compiler_output() {
    insta::assert_snapshot!(broken().validate().unwrap_err().to_string());
}
