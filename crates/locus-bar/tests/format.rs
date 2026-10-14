#![allow(clippy::unwrap_used, reason = "test fixtures")]

use locus_bar::engine::format::{clip, duration, icon, rate, render};
use proptest::prelude::*;

fn icons(names: &[&str]) -> Vec<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}

#[test]
fn placeholders_are_filled_and_escapes_kept() {
    let value = |name: &str| match name {
        "icon" => "BAT".to_owned(),
        "percent" => "42".to_owned(),
        _ => "?".to_owned(),
    };
    assert_eq!(render("{icon} {percent}%", value).to_string(), "BAT 42%");
    assert_eq!(
        render("{{percent}} {percent}", value).to_string(),
        "{percent} 42"
    );
    assert_eq!(render("{other}", value).to_string(), "?");
    assert_eq!(render("plain", value).to_string(), "plain");
    assert_eq!(render("", value).to_string(), "");
    assert_eq!(render("broken {", value).to_string(), "broken {");
}

#[test]
fn icon_placeholders_are_icon_pieces() {
    let value = |name: &str| match name {
        "icon" => "BAT".to_owned(),
        _ => "\u{2193} 42".to_owned(),
    };
    let line = render("{icon} {percent}% \u{f028}", value);
    assert_eq!(
        line.pieces().collect::<Vec<_>>(),
        [("BAT", true), (" \u{2193} 42% ", false), ("\u{f028}", true)]
    );
}

#[test]
fn icon_bands_split_the_range_equally() {
    let five = icons(&["0", "1", "2", "3", "4"]);
    let at = |level| icon(&five, level, 100);
    assert_eq!(at(0), "0");
    assert_eq!(at(20), "0");
    assert_eq!(at(21), "1");
    assert_eq!(at(40), "1");
    assert_eq!(at(41), "2");
    assert_eq!(at(80), "3");
    assert_eq!(at(81), "4");
    assert_eq!(at(100), "4");
    assert_eq!(at(150), "4");
    let two = icons(&["low", "high"]);
    assert_eq!(icon(&two, 0, 150), "low");
    assert_eq!(icon(&two, 75, 150), "low");
    assert_eq!(icon(&two, 76, 150), "high");
    assert_eq!(icon(&icons(&["only"]), 37, 100), "only");
    assert_eq!(icon(&[], 37, 100), "");
    assert_eq!(icon(&two, 0, 0), "low");
}

#[test]
fn durations_and_clipping() {
    assert_eq!(duration(0), "0:00");
    assert_eq!(duration(65), "1:05");
    assert_eq!(duration(600), "10:00");
    assert_eq!(clip("abcdef", 4), "abc…");
    assert_eq!(clip("abcd", 4), "abcd");
    assert_eq!(clip("ééé", 2), "é…");
}

#[test]
fn rates_switch_units_at_each_mebi() {
    assert_eq!(rate(0.0), "0.00 kB/s");
    assert_eq!(rate(1536.0), "1.50 kB/s");
    assert_eq!(rate(1_048_575.0), "1024.00 kB/s");
    assert_eq!(rate(1_048_576.0), "1.00 MB/s");
    assert_eq!(rate(1_572_864.0), "1.50 MB/s");
    assert_eq!(rate(1_073_741_824.0), "1.00 GB/s");
}

fn template() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        "[a-z %:-]{0,6}",
        Just("{{".to_owned()),
        Just("}}".to_owned()),
        prop::sample::select(vec!["{icon}", "{percent}", "{time}", "{status}"])
            .prop_map(str::to_owned),
    ];
    prop::collection::vec(piece, 0..8).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn valid_templates_leave_no_placeholder(template in template(), value in "[a-z0-9]{0,4}") {
        locus_config::format::check(&template, &["icon", "percent", "time", "status"]).unwrap();
        let out = render(&template, |_| value.clone()).to_string();
        let escaped = template.matches("{{").count() + template.matches("}}").count();
        let braces = out.matches(['{', '}']).count();
        prop_assert_eq!(braces, escaped);
    }

    #[test]
    fn rendering_never_panics(template in "\\PC{0,24}", level in any::<u32>(), max in any::<u32>()) {
        let _ = render(&template, ToOwned::to_owned);
        let _ = icon(&icons(&["a", "b", "c"]), level, max);
    }
}
