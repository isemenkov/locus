#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::unnecessary_wraps,
    reason = "test fixtures"
)]

use locus_bar::engine::layout::{Gaps, Placement, Slot, Span, place};
use proptest::prelude::*;

const GAPS: Gaps = Gaps {
    spacing: 4.0,
    margin: 10.0,
};

fn span(x: f32, width: f32) -> Option<Span> {
    Some(Span { x, width })
}

fn fixed(widths: &[f32]) -> Vec<Slot> {
    widths.iter().copied().map(Slot::fixed).collect()
}

#[test]
fn groups_sit_at_their_edges_and_the_middle() {
    let p = place(
        1000.0,
        GAPS,
        &fixed(&[50.0, 30.0]),
        &fixed(&[100.0]),
        &fixed(&[40.0, 60.0]),
    );
    assert_eq!(p.left, [span(10.0, 50.0), span(64.0, 30.0)]);
    assert_eq!(p.center, [span(450.0, 100.0)]);
    assert_eq!(p.right, [span(886.0, 40.0), span(930.0, 60.0)]);
}

#[test]
fn center_moves_right_of_a_wide_left_group() {
    let p = place(1000.0, GAPS, &fixed(&[480.0]), &fixed(&[100.0]), &[]);
    assert_eq!(p.left, [span(10.0, 480.0)]);
    assert_eq!(p.center, [span(494.0, 100.0)]);
    let p = place(1000.0, GAPS, &[], &fixed(&[100.0]), &fixed(&[480.0]));
    assert_eq!(p.center, [span(406.0, 100.0)]);
}

#[test]
fn the_shrinkable_widget_absorbs_the_overflow() {
    let left = [Slot::fixed(100.0), Slot::shrinkable(800.0)];
    let p = place(1000.0, GAPS, &left, &fixed(&[50.0]), &fixed(&[100.0]));
    assert_eq!(p.left[0], span(10.0, 100.0));
    let title = p.left[1].unwrap();
    assert_eq!(title.x, 114.0);
    let center = p.center[0].unwrap();
    assert_eq!(center.x, title.end() + 4.0);
    assert_eq!(center.end() + 4.0, p.right[0].unwrap().x);
    assert_eq!(p.right[0], span(890.0, 100.0));
}

#[test]
fn without_a_shrinkable_widget_the_last_left_one_shrinks() {
    let p = place(300.0, GAPS, &fixed(&[100.0, 200.0]), &[], &fixed(&[50.0]));
    assert_eq!(p.left[0], span(10.0, 100.0));
    assert_eq!(p.left[1], span(114.0, 122.0));
    assert_eq!(p.right[0], span(240.0, 50.0));
}

#[test]
fn widgets_that_cannot_fit_are_hidden() {
    let p = place(
        100.0,
        GAPS,
        &fixed(&[30.0]),
        &fixed(&[30.0, 30.0]),
        &fixed(&[30.0, 30.0]),
    );
    let visible = |p: &Placement| {
        p.left
            .iter()
            .chain(&p.center)
            .chain(&p.right)
            .flatten()
            .count()
    };
    assert!(visible(&p) < 5);
    assert_eq!(p.left[0], None, "the left group shrinks first");
}

#[test]
fn zero_widths_take_no_room() {
    let p = place(500.0, GAPS, &fixed(&[0.0, 50.0]), &fixed(&[0.0]), &[]);
    assert_eq!(p.left, [None, span(10.0, 50.0)]);
    assert_eq!(p.center, [None]);
}

fn slots() -> impl Strategy<Value = Vec<Slot>> {
    prop::collection::vec(
        (
            prop_oneof![0.0_f32..400.0, Just(0.0), Just(f32::NAN)],
            any::<bool>(),
        )
            .prop_map(|(width, shrinkable)| Slot { width, shrinkable }),
        0..4,
    )
}

proptest! {
    #[test]
    fn spans_never_overlap_and_stay_inside(
        width in 0.0_f32..2000.0,
        spacing in 0.0_f32..12.0,
        margin in 0.0_f32..12.0,
        left in slots(),
        center in slots(),
        right in slots(),
    ) {
        let p = place(width, Gaps { spacing, margin }, &left, &center, &right);
        prop_assert_eq!(p.left.len(), left.len());
        prop_assert_eq!(p.center.len(), center.len());
        prop_assert_eq!(p.right.len(), right.len());
        let mut spans: Vec<Span> = p.left.iter().chain(&p.center).chain(&p.right).flatten().copied().collect();
        let eps = 1e-3;
        for s in &spans {
            prop_assert!(s.width > 0.0);
            prop_assert!(s.x >= margin - eps, "{:?} before the margin", s);
            prop_assert!(s.end() <= width - margin + eps, "{:?} past the edge of {}", s, width);
        }
        spans.sort_by(|a, b| a.x.total_cmp(&b.x));
        for pair in spans.windows(2) {
            prop_assert!(pair[0].end() <= pair[1].x + eps, "{:?} overlaps {:?}", pair[0], pair[1]);
        }
    }
}
