//! Time windows: local date-times with an IANA zone per bound, validated and
//! converted to UTC; the UTC days they touch; and the trace points inside them.
//! See DESIGN.md, "Data Input".
//!
//! A window is half-open, `[start, end)`: a window ending at 00:00 UTC does not
//! touch the next day, so it does not cost that day's retrieval.

use std::collections::BTreeSet;
use std::fmt;

use jiff::civil::{Date, DateTime};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::retrieval::FIRST_DAY;
use crate::trace::{Point, Trace};

/// Longest window accepted.
pub const MAX_LENGTH: SignedDuration = SignedDuration::from_hours(72);
/// A window ending less than this long ago may not be published yet (releases
/// appear around 03:30–05:30 UTC the next day).
pub const PUBLISH_DELAY: SignedDuration = SignedDuration::from_hours(30);

/// Which instance of a repeated local time (DST overlap) is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fold {
    /// The first occurrence (still on the earlier offset, e.g. daylight time).
    Earlier,
    /// The second occurrence (on the later offset, e.g. standard time).
    Later,
}

/// One window bound as the user gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bound {
    pub local: DateTime,
    /// IANA zone name, e.g. `America/New_York`.
    pub zone: String,
    /// Needed only when `local` occurs twice in `zone` (DST overlap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold: Option<Fold>,
}

impl Bound {
    /// Parses `YYYY-MM-DD HH:MM[:SS]` (or with `T`) in `zone`.
    pub fn parse(which: Which, local: &str, zone: &str) -> Result<Self, WindowError> {
        let local = local
            .trim()
            .parse::<DateTime>()
            .map_err(|_| WindowError::BadLocalTime {
                which,
                input: local.to_owned(),
            })?;
        Ok(Self {
            local,
            zone: zone.trim().to_owned(),
            fold: None,
        })
    }
}

/// Which bound an error is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Start,
    End,
}

impl fmt::Display for Which {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "start",
            Self::End => "end",
        })
    }
}

/// Why a window is rejected.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum WindowError {
    #[error("{which}: unknown time zone {zone:?} (use an IANA name such as America/New_York)")]
    UnknownZone { which: Which, zone: String },
    #[error(
        "{which}: {local} does not exist in {zone} (the clocks skip it for daylight saving time)"
    )]
    NonExistent {
        which: Which,
        local: DateTime,
        zone: String,
    },
    #[error(
        "{which}: {local} occurs twice in {zone} (daylight saving time ends); choose the earlier ({earlier}) or the later ({later})"
    )]
    Ambiguous {
        which: Which,
        local: DateTime,
        zone: String,
        earlier: Timestamp,
        later: Timestamp,
    },
    #[error("the end ({end}) must be after the start ({start})")]
    EndNotAfterStart { start: Timestamp, end: Timestamp },
    #[error("the window is {hours:.1} h long; the maximum is 72 h")]
    TooLong { hours: f64 },
    #[error("no archive: the window ends before the first archive day, {first_day}")]
    BeforeArchive { first_day: Date },
    #[error("{which}: {input:?} is not a date and time (expected e.g. 2026-02-20 14:00)")]
    BadLocalTime { which: Which, input: String },
    #[error("the window starts in the future ({start})")]
    InFuture { start: Timestamp },
}

/// A warning about an accepted window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "warning", rename_all = "snake_case")]
pub enum WindowWarning {
    /// The window ends less than [`PUBLISH_DELAY`] ago.
    MayNotBePublished,
    /// The window starts before the first archive day; that part has no data.
    StartsBeforeArchive { first_day: Date },
}

impl fmt::Display for WindowWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MayNotBePublished => f.write_str(
                "data may not be published yet (releases appear the day after, around 05:30 UTC)",
            ),
            Self::StartsBeforeArchive { first_day } => write!(
                f,
                "timeframe starts before the archive's first day ({first_day}); that part has no data"
            ),
        }
    }
}

/// A validated window: the user's bounds and their UTC instants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub start_bound: Bound,
    pub end_bound: Bound,
    /// Inclusive.
    pub start: Timestamp,
    /// Exclusive.
    pub end: Timestamp,
    pub warnings: Vec<WindowWarning>,
}

fn resolve_bound(which: Which, b: &Bound) -> Result<Timestamp, WindowError> {
    let tz = TimeZone::get(&b.zone).map_err(|_| WindowError::UnknownZone {
        which,
        zone: b.zone.clone(),
    })?;
    let amb = tz.to_ambiguous_timestamp(b.local);
    let non_existent = || WindowError::NonExistent {
        which,
        local: b.local,
        zone: b.zone.clone(),
    };
    let err = |_: jiff::Error| non_existent();
    match amb.offset() {
        AmbiguousOffset::Unambiguous { .. } => amb.unambiguous().map_err(err),
        AmbiguousOffset::Gap { .. } => Err(non_existent()),
        AmbiguousOffset::Fold { .. } => match b.fold {
            Some(Fold::Earlier) => amb.earlier().map_err(err),
            Some(Fold::Later) => amb.later().map_err(err),
            None => Err(WindowError::Ambiguous {
                which,
                local: b.local,
                zone: b.zone.clone(),
                earlier: amb.earlier().map_err(err)?,
                later: amb.later().map_err(err)?,
            }),
        },
    }
}

/// Start of a UTC day.
pub fn day_start(day: Date) -> Timestamp {
    TimeZone::UTC
        .to_timestamp(day.at(0, 0, 0, 0))
        .expect("UTC midnight always exists")
}

/// The UTC day containing `t`.
pub fn utc_day(t: Timestamp) -> Date {
    TimeZone::UTC.to_datetime(t).date()
}

impl Window {
    /// Validates a window as of `now`. The end bound's zone often equals the start's;
    /// the caller fills it in (DESIGN: the end zone defaults to the start zone).
    pub fn new(start: Bound, end: Bound, now: Timestamp) -> Result<Self, WindowError> {
        let s = resolve_bound(Which::Start, &start)?;
        let e = resolve_bound(Which::End, &end)?;
        if e <= s {
            return Err(WindowError::EndNotAfterStart { start: s, end: e });
        }
        let len = e.duration_since(s);
        if len > MAX_LENGTH {
            return Err(WindowError::TooLong {
                hours: len.as_secs_f64() / 3600.0,
            });
        }
        let first = day_start(FIRST_DAY);
        if e <= first {
            return Err(WindowError::BeforeArchive {
                first_day: FIRST_DAY,
            });
        }
        if s > now {
            return Err(WindowError::InFuture { start: s });
        }
        let mut warnings = Vec::new();
        if s < first {
            warnings.push(WindowWarning::StartsBeforeArchive {
                first_day: FIRST_DAY,
            });
        }
        if now.duration_since(e) < PUBLISH_DELAY {
            warnings.push(WindowWarning::MayNotBePublished);
        }
        Ok(Self {
            start_bound: start,
            end_bound: end,
            start: s,
            end: e,
            warnings,
        })
    }

    /// Parses and validates a window from user input; the end zone defaults to the
    /// start zone.
    pub fn parse(
        from: &str,
        to: &str,
        zone: &str,
        to_zone: Option<&str>,
        now: Timestamp,
    ) -> Result<Self, WindowError> {
        let start = Bound::parse(Which::Start, from, zone)?;
        let end = Bound::parse(Which::End, to, to_zone.unwrap_or(zone))?;
        Self::new(start, end, now)
    }

    /// The UTC days the window touches, from the first archive day on.
    pub fn utc_days(&self) -> Vec<Date> {
        let first = utc_day(self.start).max(FIRST_DAY);
        // Half-open: the last instant inside is just before `end`.
        let last = utc_day(self.end - SignedDuration::from_nanos(1));
        let mut days = Vec::new();
        let mut d = first;
        while d <= last {
            days.push(d);
            d = d.tomorrow().expect("within jiff's range");
        }
        days
    }

    /// Whether a Unix time (seconds) lies inside the window.
    pub fn contains_unix(&self, secs: f64) -> bool {
        let ms = (secs * 1000.0).round() as i64;
        ms >= self.start.as_millisecond() && ms < self.end.as_millisecond()
    }
}

/// The UTC days touched by any of `windows`, each once, in order.
pub fn utc_days(windows: &[Window]) -> Vec<Date> {
    windows
        .iter()
        .flat_map(Window::utc_days)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// A trace point with its absolute time.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedPoint {
    /// Unix time, seconds.
    pub unix: f64,
    /// Index into the `traces` given to [`window_points`] that the point came from.
    pub trace: usize,
    pub point: Point,
}

/// The points of `traces` inside `window`, in time order.
///
/// `traces` may span several days and several sources (prod, staging, mlatonly
/// for the merge mode); give them in priority order. Points with the same time
/// (to the millisecond) are kept once, from the earliest trace in that order.
pub fn window_points(traces: &[&Trace], window: &Window) -> Vec<TimedPoint> {
    let mut out = merge_points(traces);
    out.retain(|tp| window.contains_unix(tp.unix));
    out
}

/// All points of `traces`, merged as in [`window_points`] but not filtered.
/// Analysis uses the points just outside a window to tell whether it clips a
/// flight.
pub fn merge_points(traces: &[&Trace]) -> Vec<TimedPoint> {
    let mut out: Vec<TimedPoint> = traces
        .iter()
        .enumerate()
        .flat_map(|(i, t)| {
            t.points.iter().map(move |p| TimedPoint {
                unix: t.unix_time(p),
                trace: i,
                point: p.clone(),
            })
        })
        .collect();
    let key = |tp: &TimedPoint| (tp.unix * 1000.0).round() as i64;
    // Stable: equal times keep trace order, so dedup keeps the highest priority.
    out.sort_by_key(|tp| (key(tp), tp.trace));
    out.dedup_by_key(|tp| key(tp));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, datetime};

    fn bound(local: DateTime, zone: &str) -> Bound {
        Bound {
            local,
            zone: zone.into(),
            fold: None,
        }
    }

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    const NOW: &str = "2026-12-10T12:00:00Z";

    fn window(a: DateTime, b: DateTime, zone: &str) -> Result<Window, WindowError> {
        Window::new(bound(a, zone), bound(b, zone), ts(NOW))
    }

    #[test]
    fn converts_to_utc() {
        let w = window(
            datetime(2026, 2, 20, 14, 0, 0, 0),
            datetime(2026, 2, 20, 18, 0, 0, 0),
            "America/New_York",
        )
        .unwrap();
        assert_eq!(w.start, ts("2026-02-20T19:00:00Z"));
        assert_eq!(w.end, ts("2026-02-20T23:00:00Z"));
        assert!(w.warnings.is_empty());
        assert_eq!(w.utc_days(), [date(2026, 2, 20)]);
        // Different zones per bound: Los Angeles to London.
        let w = Window::new(
            bound(datetime(2026, 7, 1, 9, 0, 0, 0), "America/Los_Angeles"),
            bound(datetime(2026, 7, 2, 6, 0, 0, 0), "Europe/London"),
            ts(NOW),
        )
        .unwrap();
        assert_eq!(w.start, ts("2026-07-01T16:00:00Z"));
        assert_eq!(w.end, ts("2026-07-02T05:00:00Z"));
        assert_eq!(w.utc_days(), [date(2026, 7, 1), date(2026, 7, 2)]);
    }

    #[test]
    fn parses_user_input() {
        let now = ts(NOW);
        let w = Window::parse(
            "2026-02-20 14:00",
            "2026-02-20T18:00:30",
            "America/New_York",
            None,
            now,
        )
        .unwrap();
        assert_eq!(w.start, ts("2026-02-20T19:00:00Z"));
        assert_eq!(w.end, ts("2026-02-20T23:00:30Z"));
        assert_eq!(w.end_bound.zone, "America/New_York");
        let w = Window::parse(
            "2026-02-20 14:00",
            "2026-02-20 20:00",
            "America/New_York",
            Some("UTC"),
            now,
        )
        .unwrap();
        assert_eq!(w.end, ts("2026-02-20T20:00:00Z"));
        let err =
            Window::parse("20/02/2026 14:00", "2026-02-20 20:00", "UTC", None, now).unwrap_err();
        assert!(
            matches!(
                err,
                WindowError::BadLocalTime {
                    which: Which::Start,
                    ..
                }
            ),
            "{err}"
        );
        let err = Window::parse(
            "2026-02-20 14:00",
            "2026-02-20 20:00",
            "UTC",
            Some("Nowhere/X"),
            now,
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                WindowError::UnknownZone {
                    which: Which::End,
                    ..
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn dst_gap_is_rejected() {
        // 2026-03-08 02:30 does not exist in New York.
        let err = window(
            datetime(2026, 3, 8, 2, 30, 0, 0),
            datetime(2026, 3, 8, 5, 0, 0, 0),
            "America/New_York",
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                WindowError::NonExistent {
                    which: Which::Start,
                    ..
                }
            ),
            "{err}"
        );
    }

    #[test]
    fn dst_overlap_needs_a_choice() {
        // 2026-11-01 01:30 happens twice in New York (EDT, then EST).
        let local = datetime(2026, 11, 1, 1, 30, 0, 0);
        let end = bound(datetime(2026, 11, 1, 6, 0, 0, 0), "America/New_York");
        let err = Window::new(bound(local, "America/New_York"), end.clone(), ts(NOW)).unwrap_err();
        let WindowError::Ambiguous { earlier, later, .. } = err else {
            panic!("{err}");
        };
        assert_eq!(earlier, ts("2026-11-01T05:30:00Z"));
        assert_eq!(later, ts("2026-11-01T06:30:00Z"));
        for (fold, want) in [(Fold::Earlier, earlier), (Fold::Later, later)] {
            let start = Bound {
                fold: Some(fold),
                ..bound(local, "America/New_York")
            };
            let w = Window::new(start, end.clone(), ts(NOW)).unwrap();
            assert_eq!(w.start, want);
        }
        // A fold choice on an unambiguous time is ignored.
        let start = Bound {
            fold: Some(Fold::Later),
            ..bound(datetime(2026, 11, 1, 3, 0, 0, 0), "America/New_York")
        };
        let w = Window::new(start, end, ts(NOW)).unwrap();
        assert_eq!(w.start, ts("2026-11-01T08:00:00Z"));
    }

    #[test]
    fn order_length_and_zone() {
        let z = "Europe/Berlin";
        let a = datetime(2026, 5, 1, 12, 0, 0, 0);
        assert!(matches!(
            window(a, a, z),
            Err(WindowError::EndNotAfterStart { .. })
        ));
        assert!(matches!(
            window(a, datetime(2026, 5, 1, 11, 0, 0, 0), z),
            Err(WindowError::EndNotAfterStart { .. })
        ));
        assert!(window(a, datetime(2026, 5, 4, 12, 0, 0, 0), z).is_ok()); // exactly 72 h
        let err = window(a, datetime(2026, 5, 4, 12, 0, 1, 0), z).unwrap_err();
        assert!(err.to_string().contains("72.0 h"), "{err}");
        // 72 h of elapsed time, across a DST change: 2026-03-29 in Berlin lost an hour.
        assert!(
            window(
                datetime(2026, 3, 28, 0, 0, 0, 0),
                datetime(2026, 3, 31, 1, 0, 0, 0),
                z
            )
            .is_ok()
        );
        assert!(matches!(
            window(a, datetime(2026, 5, 2, 0, 0, 0, 0), "Mars/Olympus_Mons"),
            Err(WindowError::UnknownZone {
                which: Which::Start,
                ..
            })
        ));
    }

    #[test]
    fn archive_start_and_publication() {
        let utc = "UTC";
        let err = window(
            datetime(2023, 2, 14, 0, 0, 0, 0),
            datetime(2023, 2, 16, 0, 0, 0, 0),
            utc,
        )
        .unwrap_err();
        assert_eq!(
            err,
            WindowError::BeforeArchive {
                first_day: FIRST_DAY
            }
        );
        let w = window(
            datetime(2023, 2, 15, 12, 0, 0, 0),
            datetime(2023, 2, 16, 12, 0, 0, 0),
            utc,
        )
        .unwrap();
        assert_eq!(
            w.warnings,
            [WindowWarning::StartsBeforeArchive {
                first_day: FIRST_DAY
            }]
        );
        assert_eq!(w.utc_days(), [date(2023, 2, 16)]);

        // NOW is 2026-12-10 12:00Z: ending 2026-12-09 07:00Z is 29 h ago.
        let w = window(
            datetime(2026, 12, 9, 1, 0, 0, 0),
            datetime(2026, 12, 9, 7, 0, 0, 0),
            utc,
        )
        .unwrap();
        assert_eq!(w.warnings, [WindowWarning::MayNotBePublished]);
        let w = window(
            datetime(2026, 12, 9, 1, 0, 0, 0),
            datetime(2026, 12, 9, 5, 0, 0, 0),
            utc,
        )
        .unwrap();
        assert!(w.warnings.is_empty());
        // Ending in the future is only a warning; starting in it is an error.
        let w = window(
            datetime(2026, 12, 10, 10, 0, 0, 0),
            datetime(2026, 12, 10, 14, 0, 0, 0),
            utc,
        )
        .unwrap();
        assert_eq!(w.warnings, [WindowWarning::MayNotBePublished]);
        assert!(matches!(
            window(
                datetime(2026, 12, 10, 13, 0, 0, 0),
                datetime(2026, 12, 10, 14, 0, 0, 0),
                utc
            ),
            Err(WindowError::InFuture { .. })
        ));
    }

    #[test]
    fn utc_days_are_half_open_and_deduplicated() {
        let utc = "UTC";
        let midnight_end = window(
            datetime(2026, 12, 7, 18, 0, 0, 0),
            datetime(2026, 12, 8, 0, 0, 0, 0),
            utc,
        )
        .unwrap();
        assert_eq!(midnight_end.utc_days(), [date(2026, 12, 7)]);
        let span = window(
            datetime(2026, 12, 6, 23, 0, 0, 0),
            datetime(2026, 12, 8, 0, 0, 1, 0),
            utc,
        )
        .unwrap();
        assert_eq!(
            span.utc_days(),
            [date(2026, 12, 6), date(2026, 12, 7), date(2026, 12, 8)]
        );
        // Tokyo evening is the same UTC morning.
        let tokyo = window(
            datetime(2026, 12, 8, 18, 0, 0, 0),
            datetime(2026, 12, 8, 20, 0, 0, 0),
            "Asia/Tokyo",
        )
        .unwrap();
        assert_eq!(tokyo.utc_days(), [date(2026, 12, 8)]);
        assert_eq!(
            utc_days(&[midnight_end, span, tokyo]),
            [date(2026, 12, 6), date(2026, 12, 7), date(2026, 12, 8)]
        );
    }

    fn trace(timestamp: f64, secs: &[f64]) -> Trace {
        let pts: Vec<String> = secs
            .iter()
            .map(|s| format!("[{s},40.0,-74.0,1000,100.0,90.0,0,0,null]"))
            .collect();
        Trace::from_json(
            format!(
                r#"{{"icao":"a4417d","timestamp":{timestamp},"trace":[{}]}}"#,
                pts.join(",")
            )
            .as_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn filters_merges_and_deduplicates() {
        let d7 = day_start(date(2026, 12, 7)).as_second() as f64;
        let d8 = day_start(date(2026, 12, 8)).as_second() as f64;
        let w = window(
            datetime(2026, 12, 7, 23, 0, 0, 0),
            datetime(2026, 12, 8, 1, 0, 0, 0),
            "UTC",
        )
        .unwrap();
        let prod7 = trace(d7, &[82_799.0, 82_800.0, 86_000.0]);
        let prod8 = trace(d8, &[0.0, 10.5, 3_599.9, 3_600.0]);
        let staging8 = trace(d8, &[10.5, 20.0]);
        let pts = window_points(&[&prod7, &prod8, &staging8], &w);
        let times: Vec<f64> = pts
            .iter()
            .map(|p| ((p.unix - d8) * 10.0).round() / 10.0)
            .collect();
        assert_eq!(times, [-3_600.0, -400.0, 0.0, 10.5, 20.0, 3_599.9]);
        // 10.5 s is in prod and staging: kept from prod (given first).
        assert_eq!(pts[3].trace, 1);
        assert_eq!(pts[4].trace, 2);
    }

    #[test]
    fn real_fixture_window() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/traces/2026-12-08_prod_a4417d.json.gz"
        );
        let t = Trace::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let w = window(
            datetime(2026, 12, 8, 6, 0, 0, 0),
            datetime(2026, 12, 8, 12, 0, 0, 0),
            "America/New_York",
        )
        .unwrap();
        let pts = window_points(&[&t], &w);
        assert!(!pts.is_empty() && pts.len() < t.points.len());
        assert!(pts.windows(2).all(|p| p[0].unix < p[1].unix));
        let (s, e) = (w.start.as_second() as f64, w.end.as_second() as f64);
        assert!(pts.iter().all(|p| p.unix >= s && p.unix < e));
        let inside = t
            .points
            .iter()
            .filter(|p| (s..e).contains(&t.unix_time(p)))
            .count();
        assert_eq!(pts.len(), inside);
    }
}
