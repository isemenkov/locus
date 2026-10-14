//! Text formats filled in from the system's state.

use locus_config::format::{self, Piece};

use super::text::Line;

/// `template` with each `{name}` replaced by `value(name)`; `{icon}` is an
/// icon piece. A template that does not parse (validation rejects those)
/// is shown as written.
pub fn render(template: &str, value: impl Fn(&str) -> String) -> Line {
    let Ok(pieces) = format::parse(template) else {
        return Line::from(template);
    };
    let mut line = Line::default();
    for piece in pieces {
        match piece {
            Piece::Text(text) => line.push_text(&text),
            Piece::Placeholder(name) if name == "icon" => line.push_icon(&value(&name)),
            Piece::Placeholder(name) => line.push_text(&value(&name)),
        }
    }
    line
}

/// The icon for `level` in `0..=max`: the range split into one equal band
/// per icon, lowest first. Levels past `max` take the last icon.
#[must_use]
pub fn icon(icons: &[String], level: u32, max: u32) -> &str {
    let Some(last) = icons.len().checked_sub(1) else {
        return "";
    };
    let bands = u64::try_from(icons.len()).unwrap_or(u64::MAX);
    let level = u64::from(level.min(max));
    let band = level * bands / (u64::from(max) + 1);
    let index = usize::try_from(band).unwrap_or(last).min(last);
    &icons[index]
}

/// `H:MM`.
#[must_use]
pub fn duration(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// `text` cut to `max` characters, the last one replaced by `…`.
#[must_use]
pub fn clip(text: &str, max: u32) -> String {
    let max = usize::try_from(max).unwrap_or(usize::MAX);
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Bytes per second as the scripts it replaces printed them: `kB/s`
/// below 1 MiB/s, then `MB/s`, then `GB/s`, two decimals.
#[must_use]
pub fn rate(bytes: f64) -> String {
    const KIB: f64 = 1024.0;
    if bytes >= KIB * KIB * KIB {
        format!("{:.2} GB/s", bytes / (KIB * KIB * KIB))
    } else if bytes >= KIB * KIB {
        format!("{:.2} MB/s", bytes / (KIB * KIB))
    } else {
        format!("{:.2} kB/s", bytes / KIB)
    }
}
