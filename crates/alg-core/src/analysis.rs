//! Leg, gap and clipping analysis of a window's points, and the row status
//! (green, amber, red or error) with its warnings.
//!
//! Inputs are merged points ([`crate::window::merge_points`]) of every trace
//! loaded for a window: the whole UTC days, not just the window, because the
//! points just outside a bound tell whether the window clips a flight.

use std::fmt;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use crate::trace::Altitude;
use crate::window::{TimedPoint, Window, WindowWarning};

/// How close (seconds) to a window bound a point must be to say what the
/// aircraft was doing at the bound.
pub const NEAR_BOUND_SECS: f64 = 600.0;
/// An in-window gap longer than this (seconds) while airborne is a warning.
pub const GAP_SECS: f64 = 600.0;
/// Ground speed (knots) at or above which a point counts as airborne, unless it
/// reports `ground`. Above taxi speeds and below the approach speed of light
/// aircraft (a DV20 flies ~60–90 kt).
pub const AIRBORNE_GS_KT: f64 = 50.0;
/// Ground speed (knots) below which a point counts as on the ground, unless
/// its altitude says otherwise.
pub const GROUND_GS_KT: f64 = 30.0;
/// A point this many feet above the lowest altitude of its leg counts as
/// airborne whatever its speed (slow climbs, helicopters).
pub const ABOVE_LOWEST_FT: i32 = 500;

/// What the aircraft was doing at a point, as inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Ground,
    Airborne,
}

/// Infers [`Phase`] for each point.
///
/// Many GA transponders never report `ground`, so "not ground" is not taken to
/// mean airborne. Each point is classified by the first rule that applies:
/// 1. `ground` reported → ground;
/// 2. ground speed ≥ [`AIRBORNE_GS_KT`] → airborne;
/// 3. altitude ≥ [`ABOVE_LOWEST_FT`] above the lowest altitude of its readsb
///    leg → airborne;
/// 4. ground speed < [`GROUND_GS_KT`] → ground;
/// 5. otherwise the nearest classified point of the same leg decides; with
///    none, a point with an altitude is airborne and one without is ground.
pub fn phases(points: &[TimedPoint]) -> Vec<Phase> {
    let legs = leg_ids(points);
    let mut lowest: Vec<Option<i32>> = vec![None; legs.last().map_or(0, |l| l + 1)];
    for (tp, &leg) in points.iter().zip(&legs) {
        if let Some(Altitude::Feet(a)) = tp.point.alt {
            lowest[leg] = Some(lowest[leg].map_or(a, |l: i32| l.min(a)));
        }
    }
    let known: Vec<Option<Phase>> = points
        .iter()
        .zip(&legs)
        .map(|(tp, &leg)| {
            let p = &tp.point;
            if p.alt == Some(Altitude::Ground) {
                return Some(Phase::Ground);
            }
            if p.gs.is_some_and(|gs| gs >= AIRBORNE_GS_KT) {
                return Some(Phase::Airborne);
            }
            // (A match guard, not a let-chain: the MSRV is 1.85.)
            if matches!((p.alt, lowest[leg]),
                (Some(Altitude::Feet(a)), Some(low)) if a >= low.saturating_add(ABOVE_LOWEST_FT))
            {
                return Some(Phase::Airborne);
            }
            if p.gs.is_some_and(|gs| gs < GROUND_GS_KT) {
                return Some(Phase::Ground);
            }
            None
        })
        .collect();
    // Fill the undecided from the nearest decided point of the same leg.
    let n = points.len();
    let mut prev: Vec<Option<usize>> = vec![None; n];
    let mut next: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        prev[i] = if known[i].is_some() {
            Some(i)
        } else if i > 0 && legs[i - 1] == legs[i] {
            prev[i - 1]
        } else {
            None
        };
    }
    for i in (0..n).rev() {
        next[i] = if known[i].is_some() {
            Some(i)
        } else if i + 1 < n && legs[i + 1] == legs[i] {
            next[i + 1]
        } else {
            None
        };
    }
    (0..n)
        .map(|i| {
            if let Some(p) = known[i] {
                return p;
            }
            let t = points[i].unix;
            let nearest = match (prev[i], next[i]) {
                (Some(a), Some(b)) => Some(if t - points[a].unix <= points[b].unix - t {
                    a
                } else {
                    b
                }),
                (a, b) => a.or(b),
            };
            match nearest {
                Some(j) => known[j].expect("decided"),
                None if matches!(points[i].point.alt, Some(Altitude::Feet(_))) => Phase::Airborne,
                None => Phase::Ground,
            }
        })
        .collect()
}

/// readsb leg number (0-based) of each point: a new leg starts at each point
/// with `flags & 2`.
fn leg_ids(points: &[TimedPoint]) -> Vec<usize> {
    let mut leg = 0;
    points
        .iter()
        .enumerate()
        .map(|(i, tp)| {
            if i > 0 && tp.point.is_new_leg() {
                leg += 1;
            }
            leg
        })
        .collect()
}

/// One leg inside the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Leg {
    /// 1-based, in window order.
    pub number: usize,
    /// Index of the leg's first point in [`Analysis::points`] (inclusive).
    pub first: usize,
    /// Index of the leg's last point in [`Analysis::points`] (inclusive).
    pub last: usize,
    pub start_unix: f64,
    pub end_unix: f64,
    /// Observed airborne time, seconds: the time between consecutive airborne
    /// points, leaving out gaps longer than [`GAP_SECS`].
    pub airborne_secs: f64,
    pub max_alt_ft: Option<i32>,
}

/// A gap in the window's data while airborne.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gap {
    pub from_unix: f64,
    pub to_unix: f64,
}

impl Gap {
    pub fn secs(&self) -> f64 {
        self.to_unix - self.from_unix
    }
}

/// What a window's points show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    /// The points inside the window, in time order.
    #[serde(skip)]
    pub points: Vec<TimedPoint>,
    /// [`Phase`] of each of `points`.
    #[serde(skip)]
    pub phases: Vec<Phase>,
    pub legs: Vec<Leg>,
    pub gaps: Vec<Gap>,
    /// The aircraft was probably airborne at the window's start.
    pub clipped_start: bool,
    /// The aircraft was probably airborne at the window's end.
    pub clipped_end: bool,
    pub airborne_secs: f64,
    pub max_alt_ft: Option<i32>,
}

/// Analyses the points of `window`, given the merged points of every trace
/// loaded for it (see the module docs).
///
/// - **Legs** follow readsb's leg flag (`flags & 2`). The first in-window
///   point always starts leg 1.
/// - **Gaps**: consecutive in-window points more than [`GAP_SECS`] apart, where
///   either is airborne and the later one does not start a new leg (a new leg
///   means readsb saw the aircraft land in between).
/// - **Clipping**: see [`Analysis::clipped_start`]. At each bound, the nearest
///   point inside and the nearest point outside are looked at, each only if it
///   is within [`NEAR_BOUND_SECS`] of the bound; a new leg starting between
///   them drops the outside one. The window clips a flight if one of them is
///   airborne and the other is not a nearby ground point.
pub fn analyse(all: &[TimedPoint], window: &Window) -> Analysis {
    let phase_all = phases(all);
    // The same millisecond rounding as `Window::contains_unix`.
    let ms = |unix: f64| (unix * 1000.0).round() as i64;
    let lo = all.partition_point(|tp| ms(tp.unix) < window.start.as_millisecond());
    let hi = all.partition_point(|tp| ms(tp.unix) < window.end.as_millisecond());
    let points = all[lo..hi].to_vec();
    let ph = phase_all[lo..hi].to_vec();
    let start = secs(window.start);
    let end = secs(window.end);

    let clipped_start = lo < hi && {
        let inside = lo;
        let outside = (lo > 0 && !all[lo].point.is_new_leg()).then(|| lo - 1);
        clips(all, &phase_all, inside, outside, start)
    };
    let clipped_end = lo < hi && {
        let inside = hi - 1;
        let outside = (hi < all.len() && !all[hi].point.is_new_leg()).then_some(hi);
        clips(all, &phase_all, inside, outside, end)
    };

    let airborne_dt = |i: usize| -> f64 {
        let dt = points[i].unix - points[i - 1].unix;
        if ph[i] == Phase::Airborne && ph[i - 1] == Phase::Airborne && dt <= GAP_SECS {
            dt
        } else {
            0.0
        }
    };

    let mut legs: Vec<Leg> = Vec::new();
    let mut gaps = Vec::new();
    for i in 0..points.len() {
        let p = &points[i];
        if i == 0 || p.point.is_new_leg() {
            legs.push(Leg {
                number: legs.len() + 1,
                first: i,
                last: i,
                start_unix: p.unix,
                end_unix: p.unix,
                airborne_secs: 0.0,
                max_alt_ft: None,
            });
        } else {
            let dt = p.unix - points[i - 1].unix;
            if dt > GAP_SECS && (ph[i] == Phase::Airborne || ph[i - 1] == Phase::Airborne) {
                gaps.push(Gap {
                    from_unix: points[i - 1].unix,
                    to_unix: p.unix,
                });
            }
        }
        let leg = legs.last_mut().expect("pushed above");
        leg.last = i;
        leg.end_unix = p.unix;
        if i > leg.first {
            leg.airborne_secs += airborne_dt(i);
        }
        if let Some(Altitude::Feet(a)) = p.point.alt {
            leg.max_alt_ft = Some(leg.max_alt_ft.map_or(a, |m| m.max(a)));
        }
    }
    Analysis {
        airborne_secs: legs.iter().map(|l| l.airborne_secs).sum(),
        max_alt_ft: legs.iter().filter_map(|l| l.max_alt_ft).max(),
        points,
        phases: ph,
        legs,
        gaps,
        clipped_start,
        clipped_end,
    }
}

fn secs(t: Timestamp) -> f64 {
    t.as_millisecond() as f64 / 1000.0
}

/// Whether a flight is in progress at `bound`, judging from the nearest point
/// inside the window and the nearest outside it (if not cut by a leg start).
fn clips(
    all: &[TimedPoint],
    phases: &[Phase],
    inside: usize,
    outside: Option<usize>,
    bound: f64,
) -> bool {
    let near = |i: usize| (all[i].unix - bound).abs() <= NEAR_BOUND_SECS;
    let state = |i: usize| near(i).then_some(phases[i]);
    let ins = state(inside);
    let out = outside.and_then(state);
    (ins == Some(Phase::Airborne) && out != Some(Phase::Ground))
        || (out == Some(Phase::Airborne) && ins != Some(Phase::Ground))
}

/// Comparison of two sources' points for the same window (prod and staging).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceComparison {
    pub points: (usize, usize),
    /// Seconds of the window covered by each source: the time between
    /// consecutive points at most [`COVERED_STEP_SECS`] apart.
    pub covered_secs: (f64, f64),
    /// Points of the first source compared against the second's track.
    pub compared: usize,
    /// Median distance between them, metres.
    pub median_offset_m: Option<f64>,
    /// How many of them were more than [`FAR_M`] apart.
    pub far: usize,
}

/// Consecutive points at most this far apart (seconds) count as coverage.
pub const COVERED_STEP_SECS: f64 = 60.0;
/// A point is compared against the other source's track interpolated between
/// the points either side of it, if those are at most this far apart
/// (seconds). readsb thins straight flight to a point every ~20 s.
pub const COMPARE_SPAN_SECS: f64 = 60.0;
/// Distance (metres) beyond which two sources' positions are "far" apart.
pub const FAR_M: f64 = 5000.0;

/// Compares two sources' window points (each in time order).
pub fn compare_sources(a: &[TimedPoint], b: &[TimedPoint]) -> SourceComparison {
    let covered = |pts: &[TimedPoint]| -> f64 {
        pts.windows(2)
            .map(|w| w[1].unix - w[0].unix)
            .filter(|&dt| dt <= COVERED_STEP_SECS)
            .sum()
    };
    let b_fresh: Vec<&TimedPoint> = b.iter().filter(|tp| !tp.point.is_stale()).collect();
    let mut offsets: Vec<f64> = Vec::new();
    for tp in a.iter().filter(|tp| !tp.point.is_stale()) {
        let j = b_fresh.partition_point(|q| q.unix < tp.unix);
        if j == 0 || j == b_fresh.len() {
            continue;
        }
        let (p0, p1) = (b_fresh[j - 1], b_fresh[j]);
        let span = p1.unix - p0.unix;
        if span > COMPARE_SPAN_SECS {
            continue;
        }
        if (p1.point.lon - p0.point.lon).abs() > 180.0 {
            continue; // across the antimeridian: not worth interpolating
        }
        let f = if span > 0.0 {
            (tp.unix - p0.unix) / span
        } else {
            0.0
        };
        let lat = p0.point.lat + f * (p1.point.lat - p0.point.lat);
        let lon = p0.point.lon + f * (p1.point.lon - p0.point.lon);
        offsets.push(distance_m(tp.point.lat, tp.point.lon, lat, lon));
    }
    offsets.sort_by(f64::total_cmp);
    SourceComparison {
        points: (a.len(), b.len()),
        covered_secs: (covered(a), covered(b)),
        compared: offsets.len(),
        median_offset_m: (!offsets.is_empty()).then(|| offsets[offsets.len() / 2]),
        far: offsets.iter().filter(|&&d| d > FAR_M).count(),
    }
}

impl SourceComparison {
    /// The warning text if the sources disagree significantly: their coverage
    /// differs by more than 10 min and a quarter, or (with at least 20 points
    /// compared) the median offset is over 1 km or more than 5 % of the points
    /// are over [`FAR_M`] apart.
    pub fn disagreement(&self, a: &str, b: &str) -> Option<String> {
        let (ca, cb) = self.covered_secs;
        let mut why = Vec::new();
        if (ca - cb).abs() > (0.25 * ca.max(cb)).max(600.0) {
            why.push(format!(
                "{a} covers {:.0} min of the window, {b} {:.0} min",
                ca / 60.0,
                cb / 60.0
            ));
        }
        if self.compared >= 20 {
            let median = self.median_offset_m.unwrap_or(0.0);
            if median > 1000.0 || self.far * 20 > self.compared {
                why.push(format!(
                    "positions differ (median {:.1} km; {} of {} points over {:.0} km apart)",
                    median / 1000.0,
                    self.far,
                    self.compared,
                    FAR_M / 1000.0
                ));
            }
        }
        (!why.is_empty()).then(|| format!("{a} and {b} disagree: {}", why.join("; ")))
    }
}

/// Great-circle distance in metres.
pub fn distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_008.8;
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * R * h.sqrt().min(1.0).asin()
}

/// A row's final colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Data retrieved with no problems.
    Green,
    /// Data retrieved, with warnings.
    Amber,
    /// No data: no trace on any covered day, or no points inside the window.
    Red,
    /// Retrieval failed (network, missing release, throttling).
    Error,
}

/// An amber warning.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    /// The aircraft was probably airborne at the window's start.
    ClippedStart,
    /// The aircraft was probably airborne at the window's end.
    ClippedEnd,
    /// No data for more than 10 min while airborne.
    Gap { from_unix: f64, to_unix: f64 },
    /// The trace's registration is not the expected one.
    RegistrationMismatch { message: String },
    /// prod and staging disagree significantly.
    SourcesDisagree { message: String },
    /// The full-download fallback was used for these days.
    FallbackUsed { days: Vec<Date> },
    /// The window starts before the first archive day.
    StartsBeforeArchive,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClippedStart => f.write_str("timeframe may exclude the start of a flight"),
            Self::ClippedEnd => f.write_str("timeframe may exclude the end of a flight"),
            Self::Gap { from_unix, to_unix } => write!(
                f,
                "no data for {:.0} min while airborne ({})",
                (to_unix - from_unix) / 60.0,
                utc_range(*from_unix, *to_unix)
            ),
            Self::RegistrationMismatch { message } | Self::SourcesDisagree { message } => {
                f.write_str(message)
            }
            Self::FallbackUsed { days } => {
                let days: Vec<String> = days.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "the whole day's archive was downloaded for {}",
                    days.join(", ")
                )
            }
            Self::StartsBeforeArchive => {
                f.write_str("timeframe starts before the archive (2023-02-16)")
            }
        }
    }
}

/// `2026-12-08 00:17–13:44 UTC`, or with both dates when they differ.
fn utc_range(a: f64, b: f64) -> String {
    let at = |unix: f64| {
        Timestamp::from_second(unix.round() as i64)
            .ok()
            .map(|t| jiff::tz::TimeZone::UTC.to_datetime(t))
    };
    match (at(a), at(b)) {
        (Some(x), Some(y)) if x.date() == y.date() => {
            format!(
                "{} {}–{} UTC",
                x.date(),
                x.strftime("%H:%M"),
                y.strftime("%H:%M")
            )
        }
        (Some(x), Some(y)) => format!(
            "{} {} – {} {} UTC",
            x.date(),
            x.strftime("%H:%M"),
            y.date(),
            y.strftime("%H:%M")
        ),
        _ => format!("{a} to {b}"),
    }
}

/// Everything that decides a row's status.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'a> {
    /// A covered day could not be retrieved; the text says why.
    pub failure: Option<String>,
    /// The analysis, if a trace was found on any covered day; `None` if not.
    pub analysis: Option<&'a Analysis>,
    /// The registration-mismatch warning text, if any.
    pub registration: Option<String>,
    /// The prod/staging disagreement text, if any.
    pub sources: Option<String>,
    /// Days whose trace came from the full-download fallback.
    pub fallback_days: Vec<Date>,
    pub window_warnings: &'a [WindowWarning],
}

/// A row's status, a one-line summary and the warnings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assessment {
    pub status: Status,
    pub summary: String,
    pub warnings: Vec<Warning>,
}

/// Decides a row's status. A retrieval failure wins (error), then no data
/// (red); otherwise any warning makes it amber.
///
/// "Data may not be published yet" is not carried over once the data was
/// retrieved; it only qualifies a red result.
pub fn assess(inputs: &Inputs<'_>) -> Assessment {
    if let Some(failure) = &inputs.failure {
        return Assessment {
            status: Status::Error,
            summary: failure.clone(),
            warnings: Vec::new(),
        };
    }
    let unpublished = inputs
        .window_warnings
        .contains(&WindowWarning::MayNotBePublished);
    let red = |why: &str| Assessment {
        status: Status::Red,
        summary: if unpublished {
            format!("{why} (the data may not be published yet)")
        } else {
            why.to_owned()
        },
        warnings: Vec::new(),
    };
    let Some(a) = inputs.analysis else {
        return red("no trace for this aircraft on any day the window covers");
    };
    if a.points.is_empty() {
        return red("the aircraft's trace has no points inside the window");
    }
    let mut warnings = Vec::new();
    if inputs
        .window_warnings
        .iter()
        .any(|w| matches!(w, WindowWarning::StartsBeforeArchive { .. }))
    {
        warnings.push(Warning::StartsBeforeArchive);
    }
    if a.clipped_start {
        warnings.push(Warning::ClippedStart);
    }
    if a.clipped_end {
        warnings.push(Warning::ClippedEnd);
    }
    warnings.extend(a.gaps.iter().map(|g| Warning::Gap {
        from_unix: g.from_unix,
        to_unix: g.to_unix,
    }));
    if let Some(m) = &inputs.registration {
        warnings.push(Warning::RegistrationMismatch { message: m.clone() });
    }
    if let Some(m) = &inputs.sources {
        warnings.push(Warning::SourcesDisagree { message: m.clone() });
    }
    if !inputs.fallback_days.is_empty() {
        warnings.push(Warning::FallbackUsed {
            days: inputs.fallback_days.clone(),
        });
    }
    let summary = format!(
        "{} points, {} leg{}, {:.0} min airborne",
        a.points.len(),
        a.legs.len(),
        if a.legs.len() == 1 { "" } else { "s" },
        a.airborne_secs / 60.0
    );
    Assessment {
        status: if warnings.is_empty() {
            Status::Green
        } else {
            Status::Amber
        },
        summary,
        warnings,
    }
}

#[cfg(test)]
mod tests;
