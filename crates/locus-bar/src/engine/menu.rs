//! Tray menus without Wayland: each open level of a [`Menu`] is a column
//! of rows measured and painted in the bar's style, and [`MenuNav`] moves
//! through them by keys and the pointer.

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

use super::paint::Engine;
use super::text::Run;
use crate::model::{Menu, MenuItem, Toggle};

/// Logical height of a separator row.
pub const SEPARATOR: f32 = 9.0;

/// Logical width a menu never goes below.
pub const MIN_WIDTH: f32 = 120.0;

/// One level's rows, in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuLayout {
    pub width: f32,
    pub height: f32,
    pub rows: Vec<Row>,
}

/// A visible item's row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// Into the level's items.
    pub index: usize,
    pub y: f32,
    pub height: f32,
}

impl MenuLayout {
    /// The item under logical `y`, when it can be chosen.
    #[must_use]
    pub fn item_at(&self, items: &[MenuItem], y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|row| y >= row.y && y < row.y + row.height)
            .map(|row| row.index)
            .filter(|&index| items[index].selectable())
    }

    /// The row of item `index`.
    #[must_use]
    pub fn row(&self, index: usize) -> Option<Row> {
        self.rows.iter().copied().find(|row| row.index == index)
    }
}

impl Engine {
    fn menu_row(&self) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "a bar height")]
        let height = self.handoff().bar.height as f32;
        height
    }

    fn menu_font(&self) -> f32 {
        (self.menu_row() * 0.5).round().max(1.0)
    }

    /// Where `items` (one level) go: a row per visible item, separators
    /// thin, wide enough for the longest label with its toggle and
    /// submenu marks.
    pub fn menu_layout(&mut self, items: &[MenuItem]) -> MenuLayout {
        let row = self.menu_row();
        let padding = self.handoff().bar.style.padding;
        let size = self.menu_font();
        let stack = self.handoff().bar.font.clone();
        let mut rows = Vec::new();
        let mut y = 0.0;
        let mut label = 0.0_f32;
        for (index, item) in items.iter().enumerate().filter(|(_, i)| i.visible) {
            let height = if item.separator { SEPARATOR } else { row };
            rows.push(Row { index, y, height });
            y += height;
            if !item.separator {
                let run = Run {
                    text: &item.label,
                    stack: &stack,
                    size,
                };
                label = label.max(self.text_mut().measure(run, 1.0));
            }
        }
        let toggles = items.iter().any(|i| i.visible && i.toggle != Toggle::None);
        let submenus = items.iter().any(|i| i.visible && !i.children.is_empty());
        let width = padding
            + if toggles { row } else { 0.0 }
            + label
            + padding
            + if submenus { row / 2.0 + padding } else { 0.0 };
        MenuLayout {
            width: width.max(MIN_WIDTH).ceil(),
            height: y.max(1.0),
            rows,
        }
    }

    /// One level at integer `scale`, the `selected` item highlighted.
    #[must_use]
    pub fn paint_menu(
        &mut self,
        items: &[MenuItem],
        layout: &MenuLayout,
        selected: Option<usize>,
        scale: u32,
    ) -> Option<Pixmap> {
        #[expect(clippy::cast_precision_loss, reason = "small scale")]
        let fscale = scale as f32;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive menu size"
        )]
        let (w, h) = (
            (layout.width * fscale).ceil() as u32,
            (layout.height * fscale).ceil() as u32,
        );
        let mut pixmap = Pixmap::new(w, h)?;
        let style = self.handoff().bar.style;
        let accent = style.accent(&self.handoff().appearance);
        let bg = style.background;
        pixmap.fill(tiny_skia::Color::from_rgba8(bg.r, bg.g, bg.b, 0xff));
        let row = self.menu_row();
        let padding = style.padding;
        let size = self.menu_font();
        let stack = self.handoff().bar.font.clone();
        let toggles = items.iter().any(|i| i.visible && i.toggle != Toggle::None);
        let transform = Transform::from_scale(fscale, fscale);
        for r in &layout.rows {
            let item = &items[r.index];
            if item.separator {
                let line = (
                    padding,
                    r.y + r.height / 2.0,
                    layout.width - 2.0 * padding,
                    1.0,
                );
                fill(&mut pixmap, line, style.dim, transform);
                continue;
            }
            if selected == Some(r.index) && item.selectable() {
                let tint = locus_config::Color { a: 0x55, ..accent };
                fill(
                    &mut pixmap,
                    (0.0, r.y, layout.width, r.height),
                    tint,
                    transform,
                );
            }
            let color = if item.enabled {
                style.foreground
            } else {
                style.dim
            };
            let mut x = padding;
            if toggles {
                mark(&mut pixmap, item.toggle, (x, r.y, row), color, transform);
                x += row;
            }
            let center = r.y + r.height / 2.0;
            let run = Run {
                text: &item.label,
                stack: &stack,
                size,
            };
            self.text_mut()
                .draw(&mut pixmap, run, x, center, None, color, fscale);
            if !item.children.is_empty() {
                let arrow = Run {
                    text: ">",
                    stack: &stack,
                    size,
                };
                let ax = layout.width - padding - row / 2.0;
                self.text_mut()
                    .draw(&mut pixmap, arrow, ax, center, None, color, fscale);
            }
        }
        let frame = (0.0, 0.0, layout.width, layout.height);
        outline(&mut pixmap, frame, style.dim, transform);
        self.text_mut().sweep();
        Some(pixmap)
    }
}

fn paint_of(color: locus_config::Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    paint
}

fn fill(pixmap: &mut Pixmap, area: (f32, f32, f32, f32), color: locus_config::Color, t: Transform) {
    if let Some(rect) = Rect::from_xywh(area.0, area.1, area.2, area.3) {
        pixmap.fill_rect(rect, &paint_of(color), t, None);
    }
}

fn outline(
    pixmap: &mut Pixmap,
    area: (f32, f32, f32, f32),
    color: locus_config::Color,
    t: Transform,
) {
    if let Some(rect) = Rect::from_xywh(area.0 + 0.5, area.1 + 0.5, area.2 - 1.0, area.3 - 1.0) {
        let path = PathBuilder::from_rect(rect);
        let stroke = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint_of(color), &stroke, t, None);
    }
}

/// A check box or radio button in the square `(x, y, size)`.
fn mark(
    pixmap: &mut Pixmap,
    toggle: Toggle,
    (x, y, size): (f32, f32, f32),
    color: locus_config::Color,
    t: Transform,
) {
    let edge = (size * 0.4).round();
    let (cx, cy) = (x + size / 2.0, y + size / 2.0);
    let stroke = Stroke {
        width: 1.5,
        ..Stroke::default()
    };
    let paint = paint_of(color);
    match toggle {
        Toggle::None => {}
        Toggle::Check(on) => {
            if let Some(rect) = Rect::from_xywh(cx - edge / 2.0, cy - edge / 2.0, edge, edge) {
                pixmap.stroke_path(&PathBuilder::from_rect(rect), &paint, &stroke, t, None);
            }
            if on {
                let inner = (cx - edge / 4.0, cy - edge / 4.0, edge / 2.0, edge / 2.0);
                fill(pixmap, inner, color, t);
            }
        }
        Toggle::Radio(on) => {
            if let Some(circle) = PathBuilder::from_circle(cx, cy, edge / 2.0) {
                pixmap.stroke_path(&circle, &paint, &stroke, t, None);
            }
            if on && let Some(dot) = PathBuilder::from_circle(cx, cy, edge / 4.0) {
                pixmap.fill_path(&dot, &paint, FillRule::Winding, t, None);
            }
        }
    }
}

/// A key the menu understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
}

/// What a key or the pointer did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavOutcome {
    Nothing,
    /// The selection or the open levels changed.
    Changed,
    /// The item with this id was chosen; the menu closes.
    Activate(i32),
    /// The whole menu closes.
    CloseAll,
}

/// The open levels of a menu (the root first) and each one's selected
/// item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuNav {
    pub levels: Vec<Option<usize>>,
}

impl Default for MenuNav {
    fn default() -> Self {
        Self { levels: vec![None] }
    }
}

impl MenuNav {
    /// The items of open level `level`.
    #[must_use]
    pub fn items<'m>(&self, menu: &'m Menu, level: usize) -> &'m [MenuItem] {
        let mut items: &[MenuItem] = &menu.items;
        for selected in self.levels.iter().take(level) {
            match selected.and_then(|i| items.get(i)) {
                Some(item) => items = &item.children,
                None => return &[],
            }
        }
        items
    }

    /// Drops levels and selections a changed `menu` no longer has.
    pub fn fit(&mut self, menu: &Menu) {
        for level in 0..self.levels.len() {
            let items = self.items(menu, level);
            if let Some(index) = self.levels[level]
                && items.get(index).is_none_or(|item| !item.selectable())
            {
                self.levels[level] = None;
            }
            let opens = self.levels[level]
                .and_then(|i| items.get(i))
                .is_some_and(|item| !item.children.is_empty());
            if !opens {
                self.levels.truncate(level + 1);
                break;
            }
        }
    }

    pub fn key(&mut self, menu: &Menu, key: NavKey) -> NavOutcome {
        let level = self.levels.len() - 1;
        let items = self.items(menu, level);
        let selected = self.levels[level];
        match key {
            NavKey::Down | NavKey::Up => {
                let next = step(items, selected, key == NavKey::Down);
                if next == selected {
                    return NavOutcome::Nothing;
                }
                self.levels[level] = next;
                NavOutcome::Changed
            }
            NavKey::Right => self.open(menu),
            NavKey::Enter => match selected.and_then(|i| items.get(i)) {
                Some(item) if item.selectable() && item.children.is_empty() => {
                    NavOutcome::Activate(item.id)
                }
                Some(_) => self.open(menu),
                None => NavOutcome::Nothing,
            },
            NavKey::Left | NavKey::Escape if level > 0 => {
                self.levels.pop();
                NavOutcome::Changed
            }
            NavKey::Left => NavOutcome::Nothing,
            NavKey::Escape => NavOutcome::CloseAll,
        }
    }

    /// Opens the selected item's submenu with its first choosable item.
    fn open(&mut self, menu: &Menu) -> NavOutcome {
        let level = self.levels.len() - 1;
        let items = self.items(menu, level);
        let Some(item) = self.levels[level].and_then(|i| items.get(i)) else {
            return NavOutcome::Nothing;
        };
        if !item.selectable() || item.children.is_empty() {
            return NavOutcome::Nothing;
        }
        self.levels.push(step(&item.children, None, true));
        NavOutcome::Changed
    }

    /// The pointer is over item `index` of level `level` (or over no
    /// item): it is selected, deeper levels close, its submenu opens.
    pub fn hover(&mut self, menu: &Menu, level: usize, index: Option<usize>) -> NavOutcome {
        if level >= self.levels.len() {
            return NavOutcome::Nothing;
        }
        let before = self.clone();
        let items = self.items(menu, level);
        let index = index.filter(|&i| items.get(i).is_some_and(MenuItem::selectable));
        if index.is_none() && level + 1 < self.levels.len() {
            return NavOutcome::Nothing;
        }
        self.levels[level] = index;
        self.levels.truncate(level + 1);
        if index
            .and_then(|i| items.get(i))
            .is_some_and(|item| !item.children.is_empty())
        {
            self.levels.push(None);
        }
        if *self == before {
            NavOutcome::Nothing
        } else {
            NavOutcome::Changed
        }
    }

    /// A click on item `index` of level `level`.
    pub fn press(&mut self, menu: &Menu, level: usize, index: usize) -> NavOutcome {
        let item = self.items(menu, level).get(index).cloned();
        match item {
            Some(item) if item.selectable() && item.children.is_empty() => {
                NavOutcome::Activate(item.id)
            }
            Some(_) => self.hover(menu, level, Some(index)),
            None => NavOutcome::Nothing,
        }
    }
}

/// The next choosable item after `from` (before it when `!down`),
/// wrapping; the first or last when nothing is selected.
fn step(items: &[MenuItem], from: Option<usize>, down: bool) -> Option<usize> {
    let n = items.len();
    if n == 0 {
        return None;
    }
    let start = match (from, down) {
        (Some(i), true) => i + 1,
        (Some(i), false) => i + n - 1,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    (0..n)
        .map(|k| {
            if down {
                (start + k) % n
            } else {
                (start + n - k) % n
            }
        })
        .find(|&i| items[i].selectable())
        .or(from)
}
