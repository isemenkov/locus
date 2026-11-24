//! Wall-clock ticks on the bar's loop, at the next boundary of the finest
//! unit a clock format shows.

use std::time::Duration;

use calloop::LoopHandle;
use calloop::timer::{TimeoutAction, Timer};
use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use locus_config::ClockOptions;

use crate::BarError;
use crate::model::SystemUpdate;

/// What a format changes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unit {
    Second,
    Minute,
}

/// Conversions that show seconds.
const SECOND_DIRECTIVES: [char; 6] = ['S', 'T', 's', 'r', 'X', 'c'];

/// The finest unit `format` shows.
#[must_use]
pub fn unit(format: &str) -> Unit {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        let directive = chars
            .by_ref()
            .find(|c| !matches!(c, '-' | '_' | '0' | '^' | '#' | ':' | '.') && !c.is_ascii_digit());
        match directive {
            Some(d) if SECOND_DIRECTIVES.contains(&d) => return Unit::Second,
            Some('f' | 'N') => return Unit::Second,
            _ => {}
        }
    }
    Unit::Minute
}

/// The finest unit either format shows.
#[must_use]
pub fn options_unit(options: &ClockOptions) -> Unit {
    let alt = options.alt_format.as_deref().map_or(Unit::Minute, unit);
    unit(&options.format).min(alt)
}

/// Time from `now` to the next whole `unit`.
#[must_use]
pub fn until_next(now: &ZonedDateTime, unit: Unit) -> Duration {
    let nanos = u64::from(now.subsec_nanosecond().unsigned_abs());
    let into_second = Duration::from_nanos(nanos);
    let period = match unit {
        Unit::Second => Duration::from_secs(1),
        Unit::Minute => Duration::from_secs(60),
    };
    let elapsed = match unit {
        Unit::Second => into_second,
        Unit::Minute => Duration::from_secs(u64::from(now.second().unsigned_abs())) + into_second,
    };
    period.saturating_sub(elapsed).max(Duration::from_millis(1))
}

/// The configured zone: the system's, a fixed offset or an IANA name.
///
/// # Errors
///
/// [`BarError::Config`] for a name the time zone database lacks.
pub fn time_zone(name: Option<&str>) -> Result<TimeZone, BarError> {
    let Some(name) = name else {
        return Ok(TimeZone::system());
    };
    let parsed = if name.starts_with(['+', '-']) {
        jiff::fmt::temporal::DateTimeParser::new().parse_time_zone(name)
    } else {
        TimeZone::get(name)
    };
    parsed.map_err(|err| BarError::Config(format!("clock time zone {name:?}: {err}")))
}

/// Lands a little after the boundary, so the formatted time has moved.
const SLACK: Duration = Duration::from_millis(2);

/// Applies the time of clock `index` at every boundary from now on.
///
/// # Errors
///
/// When the timer cannot be registered.
pub fn start<D: 'static>(
    handle: &LoopHandle<'static, D>,
    zone: TimeZone,
    unit: Unit,
    index: usize,
    apply: fn(&mut D, SystemUpdate),
) -> Result<(), BarError> {
    let now = ZonedDateTime::now().with_time_zone(zone.clone());
    let first = until_next(&now, unit) + SLACK;
    let timer = Timer::from_duration(first);
    handle
        .insert_source(timer, move |_, (), data| {
            let now = ZonedDateTime::now().with_time_zone(zone.clone());
            let next = until_next(&now, unit) + SLACK;
            apply(data, SystemUpdate::Clock(index, now));
            TimeoutAction::ToDuration(next)
        })
        .map_err(|err| BarError::io("clock timer", std::io::Error::other(err.to_string())))?;
    Ok(())
}

/// The time now in `zone`.
#[must_use]
pub fn now(zone: &TimeZone) -> ZonedDateTime {
    ZonedDateTime::now().with_time_zone(zone.clone())
}
