#![allow(clippy::unwrap_used, missing_docs, reason = "benchmark fixtures")]

use std::num::NonZeroU64;

use locus_core::{
    ColumnWidth, LayoutKind, Logical, Point, Proportion, Rect, ScrollOffset, Size, WindowId,
};
use locus_layout::{Column, LayoutStyle, WorkspaceView, arrange};

fn main() {
    divan::main();
}

const WINDOWS: [u64; 4] = [1, 10, 100, 500];

fn columns(n: u64) -> Vec<Column> {
    (1..=n)
        .map(|i| Column {
            window: WindowId::from_raw(NonZeroU64::new(i).unwrap()),
            width: ColumnWidth::Proportion(Proportion::new(0.5).unwrap()),
        })
        .collect()
}

fn bench(bencher: divan::Bencher, kind: LayoutKind, n: u64) {
    let columns = columns(n);
    let style = LayoutStyle::new(8.0, 12.0).unwrap();
    let area = Rect::<Logical>::new(Point::new(0.0, 32.0), Size::new(2560.0, 1408.0));
    let view = WorkspaceView {
        columns: &columns,
        focus: columns.get(columns.len() / 2).map(|c| c.window),
        scroll: ScrollOffset::default(),
        style: &style,
    };
    bencher.bench_local(|| arrange(kind, divan::black_box(&view), area));
}

#[divan::bench(args = WINDOWS)]
fn scroll(bencher: divan::Bencher, n: u64) {
    bench(bencher, LayoutKind::Scroll, n);
}

#[divan::bench(args = WINDOWS)]
fn stack(bencher: divan::Bencher, n: u64) {
    bench(bencher, LayoutKind::Stack, n);
}

#[divan::bench(args = WINDOWS)]
fn grid(bencher: divan::Bencher, n: u64) {
    bench(bencher, LayoutKind::Grid, n);
}
