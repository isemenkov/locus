//! Pure output decisions: which mode a connector runs, where outputs sit,
//! and how a configured output overrides a backend's defaults. No Smithay
//! types, so every rule is table-tested.

#![cfg_attr(
    not(feature = "udev"),
    allow(
        dead_code,
        reason = "only the udev backend picks modes and places outputs"
    )
)]

use locus_config::{ModeConfig, OutputConfig};
use locus_core::{Logical, Point, Rect};
use tracing::warn;

use crate::OutputSpec;

/// A mode a connector offers, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModeInfo {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) refresh_mhz: u32,
    pub(crate) preferred: bool,
}

/// DRM reports whole hertz while EDID timings are fractional: a configured
/// 59940 and an offered 60000 differ less than this and still match.
const REFRESH_TOLERANCE_MHZ: u32 = 500;

/// The index in `modes` to run: the configured mode exactly, else the
/// configured size at its highest refresh, else the preferred mode, else
/// the largest at its highest refresh. `None` only for an empty list.
pub(crate) fn pick_mode(
    connector: &str,
    modes: &[ModeInfo],
    config: Option<&ModeConfig>,
) -> Option<usize> {
    if let Some(want) = config {
        let same_size = |m: &&ModeInfo| m.width == want.width && m.height == want.height;
        if let Some(refresh) = want.refresh_mhz {
            let exact = enumerate(modes)
                .filter(|(_, m)| same_size(m))
                .filter(|(_, m)| m.refresh_mhz.abs_diff(refresh) <= REFRESH_TOLERANCE_MHZ)
                .min_by_key(|(_, m)| m.refresh_mhz.abs_diff(refresh));
            if let Some((index, _)) = exact {
                return Some(index);
            }
        }
        let sized = enumerate(modes)
            .filter(|(_, m)| same_size(m))
            .max_by_key(|(_, m)| m.refresh_mhz);
        if want.refresh_mhz.is_some() || sized.is_none() {
            let offered: Vec<String> = modes.iter().map(describe).collect();
            warn!(
                connector,
                wanted = describe_config(want),
                offered = offered.join(", "),
                "configured mode not offered"
            );
        }
        if let Some((index, _)) = sized {
            return Some(index);
        }
    }
    if let Some(index) = modes.iter().position(|m| m.preferred) {
        return Some(index);
    }
    enumerate(modes)
        .max_by_key(|(_, m)| (u64::from(m.width) * u64::from(m.height), m.refresh_mhz))
        .map(|(index, _)| index)
}

fn enumerate(modes: &[ModeInfo]) -> impl Iterator<Item = (usize, &ModeInfo)> {
    modes.iter().enumerate()
}

fn describe(mode: &ModeInfo) -> String {
    format!(
        "{}x{}@{}",
        mode.width,
        mode.height,
        f64::from(mode.refresh_mhz) / 1000.0
    )
}

fn describe_config(mode: &ModeConfig) -> String {
    match mode.refresh_mhz {
        Some(r) => format!("{}x{}@{}", mode.width, mode.height, f64::from(r) / 1000.0),
        None => format!("{}x{}", mode.width, mode.height),
    }
}

/// A connected output to place: its logical size and configured position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) size: (i32, i32),
    pub(crate) position: Option<(i32, i32)>,
}

/// Positions for `outputs`, index-aligned: configured positions are kept;
/// the others follow left to right, top-aligned at `y = 0`, after the
/// rightmost edge of the configured ones.
pub(crate) fn arrange(outputs: &[Placement]) -> Vec<(i32, i32)> {
    let mut x = outputs
        .iter()
        .filter_map(|o| o.position.map(|(px, _)| px.saturating_add(o.size.0)))
        .max()
        .unwrap_or(0);
    outputs
        .iter()
        .map(|o| {
            o.position.unwrap_or_else(|| {
                let at = (x, 0);
                x = x.saturating_add(o.size.0);
                at
            })
        })
        .collect()
}

/// `size` physical pixels at `scale`, in logical pixels.
pub(crate) fn logical_size(size: (u32, u32), scale: f64) -> (i32, i32) {
    let w = crate::convert::round(f64::from(size.0) / scale);
    let h = crate::convert::round(f64::from(size.1) / scale);
    (w.max(1), h.max(1))
}

/// `spec` with the `session` scale, else the configured one (its logical
/// size follows, its physical size stays), and the configured position
/// applied. Applying it twice changes nothing.
pub(crate) fn configured(
    spec: &OutputSpec,
    config: Option<&OutputConfig>,
    session: Option<f64>,
) -> OutputSpec {
    let mut spec = spec.clone();
    if let Some(scale) = session.or_else(|| config?.scale)
        && (scale - spec.scale).abs() > f64::EPSILON
    {
        let (w, h) = spec.pixels();
        spec.size = logical_size((w.unsigned_abs(), h.unsigned_abs()), scale);
        spec.physical.pixels = Some((w, h));
        spec.scale = scale;
    }
    if let Some(position) = config.and_then(|c| c.position) {
        spec.position = position;
    }
    spec
}

/// Which of `others` share an area with `rect`; a common edge is none.
pub(crate) fn overlapping<'a>(
    rect: &Rect<Logical>,
    others: impl IntoIterator<Item = (&'a str, Rect<Logical>)>,
) -> Vec<&'a str> {
    others
        .into_iter()
        .filter(|(_, other)| rect.intersects(other))
        .map(|(name, _)| name)
        .collect()
}

/// The point of `after` that shows the pixel `at` was on in `before`, the
/// same display with another scale or place.
pub(crate) fn same_spot(
    at: Point<Logical>,
    before: &Rect<Logical>,
    after: &Rect<Logical>,
) -> Point<Logical> {
    let offset = at - before.origin;
    Point::new(
        after.origin.x + offset.x * after.size.width / before.size.width,
        after.origin.y + offset.y * after.size.height / before.size.height,
    )
}

#[cfg(test)]
mod tests {
    use locus_core::OutputName;

    use super::*;

    fn mode(width: u32, height: u32, hz: u32) -> ModeInfo {
        ModeInfo {
            width,
            height,
            refresh_mhz: hz,
            preferred: false,
        }
    }

    fn preferred(mut m: ModeInfo) -> ModeInfo {
        m.preferred = true;
        m
    }

    fn want(width: u32, height: u32, refresh_mhz: Option<u32>) -> ModeConfig {
        ModeConfig {
            width,
            height,
            refresh_mhz,
        }
    }

    #[test]
    fn pick_mode_table() {
        let modes = [
            mode(1920, 1080, 60_000),
            preferred(mode(2560, 1440, 59_951)),
            mode(1920, 1080, 144_000),
            mode(1920, 1080, 120_000),
            mode(1280, 720, 60_000),
        ];
        let cases: [(&str, Option<ModeConfig>, Option<usize>); 6] = [
            ("exact", Some(want(1920, 1080, Some(120_000))), Some(3)),
            (
                "exact within tolerance",
                Some(want(1920, 1080, Some(59_940))),
                Some(0),
            ),
            (
                "size only: highest refresh",
                Some(want(1920, 1080, None)),
                Some(2),
            ),
            (
                "refresh missing: size at its highest",
                Some(want(1920, 1080, Some(75_000))),
                Some(2),
            ),
            (
                "size missing: preferred",
                Some(want(3840, 2160, None)),
                Some(1),
            ),
            ("unconfigured: preferred", None, Some(1)),
        ];
        for (case, config, expected) in cases {
            assert_eq!(
                pick_mode("DP-1", &modes, config.as_ref()),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn pick_mode_without_preferred_takes_the_largest_fastest() {
        let modes = [
            mode(1920, 1080, 60_000),
            mode(2560, 1440, 60_000),
            mode(2560, 1440, 75_000),
        ];
        assert_eq!(pick_mode("DP-1", &modes, None), Some(2));
        assert_eq!(pick_mode("DP-1", &[], None), None);
        assert_eq!(pick_mode("DP-1", &[], Some(&want(1920, 1080, None))), None);
    }

    fn at(w: i32, h: i32, position: Option<(i32, i32)>) -> Placement {
        Placement {
            size: (w, h),
            position,
        }
    }

    type Case = (&'static str, Vec<Placement>, Vec<(i32, i32)>);

    #[test]
    fn arrange_table() {
        let cases: [Case; 4] = [
            (
                "none configured: left to right",
                vec![
                    at(1920, 1200, None),
                    at(2560, 1440, None),
                    at(1280, 1024, None),
                ],
                vec![(0, 0), (1920, 0), (4480, 0)],
            ),
            (
                "others after the configured one",
                vec![at(1280, 800, None), at(1920, 1080, Some((1920, 0)))],
                vec![(3840, 0), (1920, 0)],
            ),
            (
                "rightmost configured edge wins",
                vec![
                    at(1920, 1080, Some((0, 0))),
                    at(1000, 1000, None),
                    at(1920, 1080, Some((-1920, 200))),
                ],
                vec![(0, 0), (1920, 0), (-1920, 200)],
            ),
            ("nothing", vec![], vec![]),
        ];
        for (case, outputs, expected) in cases {
            assert_eq!(arrange(&outputs), expected, "{case}");
        }
    }

    #[test]
    fn scaled_outputs_are_placed_by_logical_width() {
        let panel = logical_size((2880, 1800), 1.5);
        assert_eq!(panel, (1920, 1200));
        let outputs = [at(panel.0, panel.1, None), at(1920, 1080, None)];
        assert_eq!(arrange(&outputs), [(0, 0), (1920, 0)]);
    }

    #[test]
    fn configured_overrides_scale_and_position_once() {
        let mut config = OutputConfig::new(OutputName::new("winit").unwrap());
        config.scale = Some(2.0);
        config.position = Some((100, 50));
        let spec = OutputSpec::new("winit", 1920, 1080);
        let once = configured(&spec, Some(&config), None);
        assert_eq!(once.size, (960, 540));
        assert!((once.scale - 2.0).abs() < f64::EPSILON);
        assert_eq!(once.position, (100, 50));
        assert_eq!(configured(&once, Some(&config), None), once);
        assert_eq!(configured(&spec, None, None), spec);
    }

    #[test]
    fn a_session_scale_wins_over_the_configured_one() {
        let mut config = OutputConfig::new(OutputName::new("winit").unwrap());
        config.scale = Some(2.0);
        let spec = OutputSpec::new("winit", 1920, 1080);
        let scaled = configured(&spec, Some(&config), Some(1.5));
        assert_eq!(scaled.size, (1280, 720));
        assert!((scaled.scale - 1.5).abs() < f64::EPSILON);
        assert_eq!(configured(&spec, None, Some(1.5)), scaled);
    }

    #[test]
    fn any_scale_keeps_the_pixels() {
        let spec = OutputSpec::new("winit", 1921, 1081);
        for step in 30..=960 {
            let scale = f64::from(step) / 120.0;
            let scaled = configured(&spec, None, Some(scale));
            assert_eq!(scaled.pixels(), (1921, 1081), "{scale}");
        }
    }

    #[test]
    fn neighbours_follow_a_scale_change() {
        let sizes = |scale| logical_size((2880, 1800), scale);
        for (scale, right) in [(2.0, 1440), (1.5, 1920), (1.0, 2880)] {
            let (w, h) = sizes(scale);
            assert_eq!(
                arrange(&[at(w, h, None), at(1920, 1080, None)]),
                [(0, 0), (right, 0)],
                "none configured, {scale}"
            );
            assert_eq!(
                arrange(&[at(w, h, Some((0, 0))), at(1920, 1080, None)]),
                [(0, 0), (right, 0)],
                "scaled one configured, {scale}"
            );
            assert_eq!(
                arrange(&[at(w, h, None), at(1920, 1080, Some((0, 0)))]),
                [(1920, 0), (0, 0)],
                "neighbour configured, {scale}"
            );
            assert_eq!(
                arrange(&[at(w, h, Some((0, 0))), at(1920, 1080, Some((1920, 0)))]),
                [(0, 0), (1920, 0)],
                "both configured, {scale}"
            );
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<Logical> {
        Rect::new(Point::new(x, y), locus_core::Size::new(w, h))
    }

    #[test]
    fn overlapping_displays_are_named() {
        let others = [
            ("DP-1", rect(1920.0, 0.0, 1920.0, 1080.0)),
            ("DP-2", rect(0.0, 1200.0, 1920.0, 1080.0)),
        ];
        let at_15 = rect(0.0, 0.0, 1920.0, 1200.0);
        assert_eq!(overlapping(&at_15, others), [""; 0], "edges touch");
        let at_1 = rect(0.0, 0.0, 2880.0, 1800.0);
        assert_eq!(overlapping(&at_1, others), ["DP-1", "DP-2"]);
    }

    #[test]
    fn a_point_stays_on_its_pixel() {
        let before = rect(1920.0, 0.0, 1920.0, 1080.0);
        let after = rect(1280.0, 0.0, 1280.0, 720.0);
        assert_eq!(
            same_spot(Point::new(2880.0, 270.0), &before, &after),
            Point::new(1920.0, 180.0)
        );
        assert_eq!(
            same_spot(before.origin, &before, &after),
            after.origin,
            "the corner"
        );
    }
}
