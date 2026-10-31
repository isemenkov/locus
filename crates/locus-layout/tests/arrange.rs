#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::fmt::Write;

use common::{Shape, draw, fixed, fmt_rect, prop, rect, render_arrangement, window};
use locus_core::{ColumnWidth, LayoutKind, Logical, Rect, ScrollOffset, Size, WindowId};
use locus_layout::{
    Column, LayoutStyle, WorkspaceView, arrange, border_content, border_frame, place_overlay,
    place_scratchpad,
};

fn area() -> Rect<Logical> {
    rect(0.0, 0.0, 1000.0, 400.0)
}

fn style() -> LayoutStyle {
    LayoutStyle::new(20.0, 20.0).unwrap()
}

fn show(kind: LayoutKind, widths: &[ColumnWidth], focus: Option<WindowId>, scroll: f64) -> String {
    let columns: Vec<Column> = common::columns(widths);
    let style = style();
    let view = WorkspaceView {
        columns: &columns,
        focus,
        scroll: ScrollOffset(scroll),
        style: &style,
    };
    let arrangement = arrange(kind, &view, area());
    render_arrangement(area(), &arrangement)
}

fn full(n: usize) -> Vec<ColumnWidth> {
    vec![ColumnWidth::FULL; n]
}

#[test]
fn scroll_empty() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &[], None, 0.0));
}

#[test]
fn scroll_one_full_column() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(1), Some(window(1)), 0.0));
}

#[test]
fn scroll_three_full_focus_first() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), Some(window(1)), 0.0));
}

#[test]
fn scroll_three_full_focus_middle() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), Some(window(2)), 0.0));
}

#[test]
fn scroll_three_full_focus_last() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), Some(window(3)), 0.0));
}

#[test]
fn scroll_mixed_widths() {
    let widths = [prop(0.5), prop(0.5), fixed(300)];
    insta::assert_snapshot!(show(LayoutKind::Scroll, &widths, Some(window(3)), 0.0));
}

#[test]
fn scroll_input_past_end_is_clamped() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), None, 99_999.0));
}

#[test]
fn scroll_negative_input_is_clamped() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), None, -500.0));
}

#[test]
fn scroll_fixed_wider_than_viewport() {
    let widths = [fixed(5000), prop(0.5)];
    insta::assert_snapshot!(show(LayoutKind::Scroll, &widths, Some(window(1)), 0.0));
}

#[test]
fn scroll_focus_none_keeps_scroll() {
    insta::assert_snapshot!(show(LayoutKind::Scroll, &full(3), None, 700.0));
}

#[test]
fn scroll_focus_unknown_keeps_scroll() {
    insta::assert_snapshot!(show(
        LayoutKind::Scroll,
        &full(3),
        Some(window(common::UNKNOWN)),
        700.0
    ));
}

#[test]
fn stack_focus_second() {
    insta::assert_snapshot!(show(LayoutKind::Stack, &full(3), Some(window(2)), 0.0));
}

#[test]
fn stack_focus_none() {
    insta::assert_snapshot!(show(LayoutKind::Stack, &full(3), None, 0.0));
}

#[test]
fn grid_counts() {
    for n in [1, 2, 3, 4, 5, 7, 9, 10] {
        insta::assert_snapshot!(
            format!("grid_{n}"),
            show(LayoutKind::Grid, &full(n), Some(window(1)), 0.0)
        );
    }
}

fn grid_xs(width: f64, gap: f64) -> Vec<(f64, f64)> {
    let columns = common::columns(&full(2));
    let style = LayoutStyle::new(gap, 0.0).unwrap();
    let view = WorkspaceView {
        columns: &columns,
        focus: None,
        scroll: ScrollOffset(0.0),
        style: &style,
    };
    arrange(LayoutKind::Grid, &view, rect(0.0, 0.0, width, 100.0))
        .tiles
        .iter()
        .map(|t| (t.rect.origin.x, t.rect.size.width))
        .collect()
}

#[test]
fn grid_keeps_gaps_that_leave_one_pixel_per_span() {
    assert_eq!(grid_xs(22.0, 20.0), [(0.0, 1.0), (21.0, 1.0)]);
}

#[test]
fn grid_drops_gaps_that_leave_less_than_one_pixel() {
    assert_eq!(grid_xs(21.0, 20.0), [(0.0, 10.5), (10.5, 10.5)]);
}

#[test]
fn scroll_track_snapshot_lists_columns_in_order() {
    let columns = common::columns(&[prop(0.5), fixed(300)]);
    let style = style();
    let view = WorkspaceView {
        columns: &columns,
        focus: Some(window(2)),
        scroll: ScrollOffset(0.0),
        style: &style,
    };
    let arrangement = arrange(LayoutKind::Scroll, &view, area());
    let snapshot = arrangement.track_snapshot(&view, area()).unwrap();
    let windows: Vec<_> = snapshot.columns.iter().map(|c| c.window).collect();
    assert_eq!(windows, [window(1), window(2)]);
    assert_eq!(snapshot.columns[1].width, 300.0);
    assert_eq!(snapshot.viewport_width, area().size.width);
    assert!(
        arrange(LayoutKind::Grid, &view, area())
            .track_snapshot(&view, area())
            .is_none()
    );
}

fn show_rect(area: Rect<Logical>, label: &str, placed: Rect<Logical>, extra: &[Shape]) -> String {
    let mut shapes = vec![Shape {
        label: label.to_owned(),
        rect: placed,
        visible: true,
    }];
    shapes.extend(extra.iter().map(|s| Shape {
        label: s.label.clone(),
        rect: s.rect,
        visible: s.visible,
    }));
    let mut out = draw(area, &shapes);
    writeln!(out).unwrap();
    writeln!(out, "area: {}", fmt_rect(&area)).unwrap();
    for s in extra {
        writeln!(out, "{}: {}", s.label, fmt_rect(&s.rect)).unwrap();
    }
    writeln!(out, "{label}: {}", fmt_rect(&placed)).unwrap();
    out
}

fn overlay_case(dialog: Size<Logical>, parent: Rect<Logical>) -> String {
    let placed = place_overlay(dialog, Some(parent), area());
    let parent_shape = Shape {
        label: "parent".to_owned(),
        rect: parent,
        visible: false,
    };
    show_rect(area(), "dialog", placed, &[parent_shape])
}

#[test]
fn overlay_centered_on_parent() {
    insta::assert_snapshot!(overlay_case(
        Size::new(200.0, 120.0),
        rect(500.0, 40.0, 480.0, 320.0)
    ));
}

#[test]
fn overlay_parent_at_edge_is_shifted_inside() {
    insta::assert_snapshot!(overlay_case(
        Size::new(400.0, 200.0),
        rect(800.0, 0.0, 200.0, 120.0)
    ));
}

#[test]
fn overlay_larger_than_area_is_shrunk() {
    insta::assert_snapshot!(overlay_case(
        Size::new(3000.0, 2000.0),
        rect(100.0, 100.0, 200.0, 200.0)
    ));
}

#[test]
fn scratchpad_progress() {
    for (name, progress) in [("0", 0.0), ("0_5", 0.5), ("1", 1.0)] {
        let pad = rect(100.0, 0.0, 800.0, 280.0);
        insta::assert_snapshot!(
            format!("scratchpad_{name}"),
            show_rect(area(), "pad", place_scratchpad(pad, progress), &[])
        );
    }
}

#[test]
fn border_content_insets_every_side() {
    let frame = rect(10.0, 20.0, 800.0, 600.0);
    assert_eq!(border_content(frame, 2.0), rect(12.0, 22.0, 796.0, 596.0));
    assert_eq!(border_content(frame, 0.0), frame);
    assert_eq!(border_content(frame, f64::NAN), frame);
    assert_eq!(border_frame(border_content(frame, 2.0), 2.0), frame);
}

#[test]
fn border_content_collapses_a_thin_axis_at_its_centre() {
    assert_eq!(
        border_content(rect(0.0, 0.0, 3.0, 100.0), 2.0),
        rect(1.5, 2.0, 0.0, 96.0)
    );
}
