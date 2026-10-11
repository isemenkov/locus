#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use common::{Case, EPS, approx_eq, area_strategy, case_strategy, prop, rect};
use locus_core::{LayoutKind, Logical, Rect, ScrollOffset, Size};
use locus_layout::{
    Arrangement, LayoutStyle, WorkspaceView, arrange, place_overlay, place_scratchpad,
    resolve_width,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

fn view(case: &Case) -> WorkspaceView<'_> {
    WorkspaceView {
        columns: &case.columns,
        focus: case.focus,
        scroll: case.scroll,
        style: &case.style,
    }
}

fn run(kind: LayoutKind, case: &Case) -> Arrangement {
    arrange(kind, &view(case), case.area)
}

fn usable(case: &Case) -> f64 {
    case.area.size.width - 2.0 * case.style.outer_gap()
}

fn known_focus(case: &Case) -> Option<usize> {
    let focus = case.focus?;
    case.columns.iter().position(|c| c.window == focus)
}

fn inside(r: &Rect<Logical>, area: &Rect<Logical>) -> bool {
    r.min_x() >= area.min_x() - EPS
        && r.max_x() <= area.max_x() + EPS
        && r.min_y() >= area.min_y() - EPS
        && r.max_y() <= area.max_y() + EPS
}

fn overlap(a: &Rect<Logical>, b: &Rect<Logical>) -> bool {
    a.min_x() < b.max_x() - EPS
        && b.min_x() < a.max_x() - EPS
        && a.min_y() < b.max_y() - EPS
        && b.min_y() < a.max_y() - EPS
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "proptest-regressions/invariants.txt",
        ))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn all_layouts_keep_order_and_are_fixed_points(case in case_strategy()) {
        for kind in LayoutKind::ALL {
            let a = run(kind, &case);
            prop_assert_eq!(a.tiles.len(), case.columns.len());
            for (tile, column) in a.tiles.iter().zip(&case.columns) {
                prop_assert_eq!(tile.window, column.window);
                prop_assert!(tile.rect.size.width >= 0.0 && tile.rect.size.height >= 0.0);
                prop_assert!(tile.rect.origin.x.is_finite() && tile.rect.origin.y.is_finite());
            }
            let again = arrange(kind, &WorkspaceView { scroll: a.scroll, ..view(&case) }, case.area);
            prop_assert_eq!(&again, &a, "{:?}", kind);
        }
    }

    #[test]
    fn scroll_columns_are_ordered_and_full_height(case in case_strategy()) {
        let a = run(LayoutKind::Scroll, &case);
        let gap = case.style.inner_gap();
        for pair in a.tiles.windows(2) {
            let (l, r) = (&pair[0].rect, &pair[1].rect);
            prop_assert!(approx_eq(r.min_x() - l.max_x(), gap));
            if usable(&case) >= 1.0 {
                prop_assert!(r.min_x() > l.min_x());
            }
        }
        for t in &a.tiles {
            prop_assert!(t.rect.min_y() >= case.area.min_y() - EPS);
            prop_assert!(t.rect.max_y() <= case.area.max_y() + EPS);
            prop_assert!(approx_eq(t.rect.size.height, a.tiles[0].rect.size.height));
            let overlaps = t.rect.min_x() < case.area.max_x() && case.area.min_x() < t.rect.max_x();
            prop_assert_eq!(t.visible, overlaps);
        }
    }

    #[test]
    fn scroll_stays_inside_hard_stops(case in case_strategy()) {
        let a = run(LayoutKind::Scroll, &case);
        let extent = a.track_extent.unwrap();
        prop_assert!(a.scroll.0 >= 0.0);
        prop_assert!(a.scroll.0 <= (extent - case.area.size.width).max(0.0) + EPS);
    }

    #[test]
    fn scroll_shows_focused_column(case in case_strategy()) {
        prop_assume!(usable(&case) >= 1.0);
        let a = run(LayoutKind::Scroll, &case);
        if let Some(i) = known_focus(&case) {
            let r = a.tiles[i].rect;
            let outer = case.style.outer_gap();
            prop_assert!(r.min_x() >= case.area.min_x() + outer - EPS);
            prop_assert!(r.max_x() <= case.area.max_x() - outer + EPS);
            prop_assert!(a.tiles[i].visible);
        }
    }

    #[test]
    fn scroll_moves_minimally(case in case_strategy()) {
        let unfocused = Case { focus: None, ..case.clone() };
        let clamped = run(LayoutKind::Scroll, &unfocused);
        let a = run(LayoutKind::Scroll, &case);
        match known_focus(&case) {
            None => prop_assert_eq!(&a, &clamped),
            Some(i) => {
                let r = clamped.tiles[i].rect;
                let outer = case.style.outer_gap();
                let shown = r.min_x() >= case.area.min_x() + outer - EPS
                    && r.max_x() <= case.area.max_x() - outer + EPS;
                if shown {
                    prop_assert!(approx_eq(a.scroll.0, clamped.scroll.0));
                }
            }
        }
    }

    #[test]
    fn stack_shows_only_top(case in case_strategy()) {
        let a = run(LayoutKind::Stack, &case);
        prop_assert_eq!(a.scroll, case.scroll);
        prop_assert_eq!(a.track_extent, None);
        if case.columns.is_empty() {
            return Ok(());
        }
        let top = known_focus(&case).unwrap_or(0);
        for (i, t) in a.tiles.iter().enumerate() {
            prop_assert_eq!(t.visible, i == top);
            prop_assert_eq!(t.rect, a.tiles[0].rect);
            prop_assert!(inside(&t.rect, &case.area));
        }
    }

    #[test]
    fn grid_tiles_do_not_overlap(case in case_strategy()) {
        let a = run(LayoutKind::Grid, &case);
        prop_assert_eq!(a.scroll, case.scroll);
        prop_assert_eq!(a.track_extent, None);
        let outer = case.style.outer_gap();
        let roomy = case.area.size.height - 2.0 * outer >= 1.0 && usable(&case) >= 1.0;
        for (i, t) in a.tiles.iter().enumerate() {
            prop_assert!(t.visible);
            prop_assert!(inside(&t.rect, &case.area), "{:?}", t.rect);
            for u in &a.tiles[i + 1..] {
                prop_assert!(!overlap(&t.rect, &u.rect), "{:?} {:?}", t.rect, u.rect);
                let same_row = approx_eq(t.rect.min_y(), u.rect.min_y());
                prop_assert!(
                    !roomy || u.rect.min_y() > t.rect.min_y() || (same_row && u.rect.min_x() >= t.rect.min_x()),
                    "not row-major: {:?} {:?}", t.rect, u.rect
                );
            }
        }
    }

    #[test]
    fn resolved_width_fits_viewport(
        case in case_strategy(),
        k in 1_u8..=8,
    ) {
        let usable = usable(&case);
        prop_assume!(usable >= 1.0);
        for c in &case.columns {
            let w = resolve_width(c.width, case.area, &case.style);
            prop_assert!(w > 0.0 && w <= usable + EPS);
        }
        let w = resolve_width(prop(1.0 / f32::from(k)), case.area, &case.style);
        let total = f64::from(k) * w + f64::from(k - 1) * case.style.inner_gap();
        // f32 proportions lose ~1e-7 relative precision; widths reach 8000 px.
        prop_assume!(w > 1.0);
        prop_assert!((total - usable).abs() <= 1e-6 * usable.max(1.0) * 10.0, "{} vs {}", total, usable);
    }

    #[test]
    fn overlay_lies_inside_area(
        area in area_strategy(),
        w in 0.0..10_000.0_f64,
        h in 0.0..10_000.0_f64,
        parent in proptest::option::of(area_strategy()),
    ) {
        let r = place_overlay(Size::new(w, h), parent, area);
        prop_assert!(inside(&r, &area), "{:?}", r);
        let center = parent.unwrap_or(area).center();
        let centered = rect(center.x - w / 2.0, center.y - h / 2.0, w, h);
        if inside(&centered, &area) {
            prop_assert!(approx_eq(r.origin.x, centered.origin.x));
            prop_assert!(approx_eq(r.origin.y, centered.origin.y));
            prop_assert!(approx_eq(r.size.width, w) && approx_eq(r.size.height, h));
        }
    }

    #[test]
    fn scratchpad_slides_down(area in area_strategy(), p in 0.0..=1.0_f64, q in 0.0..=1.0_f64) {
        prop_assert_eq!(place_scratchpad(area, 1.0), area);
        let hidden = place_scratchpad(area, 0.0);
        prop_assert!(approx_eq(hidden.max_y(), area.min_y()));
        let (a, b) = (place_scratchpad(area, p), place_scratchpad(area, q));
        prop_assert_eq!(a.size, area.size);
        prop_assert!(approx_eq(a.origin.x, area.origin.x));
        if p <= q {
            prop_assert!(a.origin.y <= b.origin.y);
        }
    }
}

#[test]
fn degenerate_inputs_do_not_panic() {
    let style = LayoutStyle::new(64.0, 64.0).unwrap();
    let columns = common::columns(&[prop(1.0), common::fixed(500)]);
    for area in [rect(0.0, 0.0, 1.0, 1.0), rect(0.0, 0.0, 100.0, 100.0)] {
        for scroll in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let view = WorkspaceView {
                columns: &columns,
                focus: Some(columns[1].window),
                scroll: ScrollOffset(scroll),
                style: &style,
            };
            for kind in LayoutKind::ALL {
                let a = arrange(kind, &view, area);
                for t in &a.tiles {
                    assert!(t.rect.size.width >= 0.0 && t.rect.size.height >= 0.0);
                }
            }
            assert!(
                arrange(LayoutKind::Scroll, &view, area)
                    .scroll
                    .0
                    .is_finite()
            );
        }
    }
    let r = place_overlay(
        Size::new(f64::NAN, -5.0),
        None,
        rect(0.0, 0.0, 100.0, 100.0),
    );
    assert_eq!(r, rect(50.0, 50.0, 0.0, 0.0));
    assert_eq!(
        place_scratchpad(rect(0.0, 0.0, 100.0, 100.0), f64::NAN),
        rect(0.0, -100.0, 100.0, 100.0)
    );
}
