#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::fmt::Write;

use locus_anim::{CubicBezier, Easing};

#[test]
fn sampled_curves() {
    let curves = [
        ("linear", Easing::Linear),
        ("ease_out_cubic", Easing::EaseOutCubic),
        ("ease", Easing::CubicBezier(CubicBezier::EASE)),
        (
            "back(0.3,-0.5,0.7,1.5)",
            Easing::CubicBezier(CubicBezier::new(0.3, -0.5, 0.7, 1.5).unwrap()),
        ),
    ];
    let mut table = format!("{:>5}", "t");
    for (name, _) in &curves {
        write!(table, " {name:>24}").unwrap();
    }
    table.push('\n');
    for i in 0..=10 {
        let t = f64::from(i) / 10.0;
        write!(table, "{t:>5.1}").unwrap();
        for (_, curve) in &curves {
            write!(table, " {:>24.4}", curve.apply(t)).unwrap();
        }
        table.push('\n');
    }
    insta::assert_snapshot!(table);
}
