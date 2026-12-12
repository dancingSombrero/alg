//! The report model: everything the track log page draws, for one window or
//! several (the combined report), as JSON (`"format": "alg-report/1"`).
//!
//! The core does all that depends on time zones or on the analysis rules:
//! header lines, local-time ticks shared by the map and the profile, legs,
//! gaps, sources and attribution. The page (`app/ui/src/report/`) only draws.
//! Point data is columnar (one array per field) to keep the JSON compact.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime as Zoned};
use serde::Serialize;

use crate::aircraft::{DbFlags, Resolution};
use crate::analysis::{Phase, Status};
use crate::export::{ATTRIBUTION, SourceInput, WindowExport};
use crate::trace::{Altitude, Trace};
use crate::window::Bound;
use crate::{Error, Result};

/// `format` of the models written by this version.
pub const REPORT_FORMAT: &str = "alg-report/1";
/// Attribution the OpenStreetMap tiles require.
pub const MAP_ATTRIBUTION: &str = "© OpenStreetMap contributors";
/// The closing line of the sources block.
pub const DATASET_NOTE: &str = "Relevant dataset can be furnished upon request.";
/// The most time ticks on an axis.
pub const MAX_TICKS: usize = 10;

/// One report: a single window, or the combined report of several.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub kind: Kind,
    pub tool: Tool,
    pub generated_at: Timestamp,
    /// The generation time in the first window's start zone, e.g.
    /// `2026-12-11 14:03 EST`.
    pub generated_local: String,
    pub aircraft: Aircraft,
    /// In window order. Only windows with data (green or amber).
    pub windows: Vec<WindowReport>,
    pub attribution: Attribution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Single,
    Combined,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attribution {
    /// The ODbL attribution for adsb.lol.
    pub data: &'static str,
    /// The OpenStreetMap attribution for the map tiles.
    pub map: &'static str,
    pub dataset_note: &'static str,
}

/// The aircraft, from the first trace's header, else the aircraft DB.
#[derive(Debug, Clone, Serialize)]
pub struct Aircraft {
    pub hex: String,
    pub registration: Option<String>,
    #[serde(rename = "type")]
    pub type_code: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
    pub db_flags: DbFlags,
    /// The set flags in words (`military`, `interesting`, `PIA`, `LADD`).
    pub db_flags_text: Vec<&'static str>,
    /// `N3731T · B738 BOEING 737-800` (the hex instead of the registration
    /// when there is none; the pages show the hex on the next line).
    pub title: String,
}

/// One window's page.
#[derive(Debug, Clone, Serialize)]
pub struct WindowReport {
    /// 1-based, in window order.
    pub number: usize,
    pub start: BoundInfo,
    pub end: BoundInfo,
    /// `2026-12-08 11:00 EST – 15:00 EST`
    pub period_local: String,
    /// `2026-12-08 16:00 – 20:00 UTC`
    pub period_utc: String,
    pub status: Status,
    pub summary: String,
    pub warnings: Vec<WarningInfo>,
    pub stats: Stats,
    pub legs: Vec<LegInfo>,
    pub gaps: Vec<GapInfo>,
    /// The plotted time range: from the first point to the last (the window
    /// when there are none). The map's time colours and the profile use it,
    /// so the plots leave out the empty time at either end; the header keeps
    /// the window.
    pub plot: PlotRange,
    /// Time ticks in the start bound's zone over [`Self::plot`], shared by the
    /// map and the profile.
    pub ticks: Vec<Tick>,
    /// The zone the ticks are in, e.g. `America/New_York`.
    pub tick_zone: String,
    /// `[min_lon, min_lat, max_lon, max_lat]` of the points.
    pub bbox: Option<[f64; 4]>,
    pub series: Series,
    pub sources: Vec<SourceInfo>,
}

/// A window bound.
#[derive(Debug, Clone, Serialize)]
pub struct BoundInfo {
    /// `2026-12-08 11:00`
    pub local: String,
    pub zone: String,
    /// `EST`
    pub abbreviation: String,
    /// `-05:00`
    pub offset: String,
    pub utc: Timestamp,
    pub ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WarningInfo {
    pub kind: String,
    pub text: String,
}

impl From<&crate::analysis::Warning> for WarningInfo {
    fn from(w: &crate::analysis::Warning) -> Self {
        let kind = serde_json::to_value(w)
            .ok()
            .and_then(|v| v["kind"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Self {
            kind,
            text: w.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub points: usize,
    pub legs: usize,
    pub airborne_minutes: f64,
    pub max_alt_baro_ft: Option<i32>,
    pub first: Option<Fix>,
    pub last: Option<Fix>,
}

/// A position at a time.
#[derive(Debug, Clone, Serialize)]
pub struct Fix {
    pub ms: i64,
    /// Local time in the window's start zone, `2026-12-08 11:02 EST`.
    pub local: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LegInfo {
    pub number: usize,
    /// `L1`
    pub label: String,
    /// Index of the leg's first and last point in [`Series`] (inclusive).
    pub first: usize,
    pub last: usize,
    pub start_ms: i64,
    pub end_ms: i64,
    /// `11:02 EST`
    pub start_local: String,
    pub end_local: String,
    pub airborne_minutes: f64,
    pub max_alt_baro_ft: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GapInfo {
    pub from_ms: i64,
    pub to_ms: i64,
    pub minutes: f64,
}

/// A time tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tick {
    pub ms: i64,
    /// `14:00`
    pub label: String,
    /// The local date, on the first tick and where the date changes.
    pub date: Option<String>,
}

/// A time range, Unix ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PlotRange {
    pub start_ms: i64,
    pub end_ms: i64,
}

/// The plotted range of `t` (sorted point times, ms): first to last point,
/// at least a minute wide; `window` when there are no points.
pub fn plot_range(t: &[i64], window: (Timestamp, Timestamp)) -> PlotRange {
    match (t.first(), t.last()) {
        (Some(&a), Some(&b)) => {
            let pad = (60_000 - (b - a)).max(0) / 2;
            PlotRange {
                start_ms: a - pad,
                end_ms: b + pad,
            }
        }
        _ => PlotRange {
            start_ms: window.0.as_millisecond(),
            end_ms: window.1.as_millisecond(),
        },
    }
}

/// The window's points, one array per field, all the same length.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Series {
    /// Unix time, ms.
    pub t: Vec<i64>,
    pub lat: Vec<f64>,
    pub lon: Vec<f64>,
    /// Barometric altitude, ft; `null` on the ground or when not reported.
    pub alt_baro: Vec<Option<i32>>,
    /// Geometric altitude, ft.
    pub alt_geom: Vec<Option<i32>>,
    /// Ground speed, kt.
    pub gs: Vec<Option<f64>>,
    /// Indicated airspeed, kt.
    pub ias: Vec<Option<f64>>,
    /// 1-based leg number.
    pub leg: Vec<usize>,
    /// The inferred phase: airborne (true) or on the ground.
    pub airborne: Vec<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceInfo {
    pub day: jiff::civil::Date,
    pub release: String,
    pub source: String,
    pub repository: String,
    /// The release's page on GitHub.
    pub release_url: String,
    /// Download URLs of the release's parts, when known.
    pub asset_urls: Vec<String>,
    pub fallback_used: bool,
    /// The extracted trace, or `None` if the release has no trace for the aircraft.
    pub trace: Option<TraceInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceInfo {
    pub sha256: String,
    pub bytes: usize,
}

fn ms(unix: f64) -> i64 {
    (unix * 1000.0).round() as i64
}

fn at_ms(ms: i64) -> Result<Timestamp> {
    Timestamp::from_millisecond(ms).map_err(|e| Error::Export(format!("time {ms}: {e}")))
}

fn zone(name: &str) -> Result<TimeZone> {
    TimeZone::get(name).map_err(|e| Error::Export(format!("time zone {name}: {e}")))
}

/// `%H:%M`, with seconds only when they are not zero.
fn hm(z: &Zoned) -> String {
    if z.second() == 0 {
        z.strftime("%H:%M").to_string()
    } else {
        z.strftime("%H:%M:%S").to_string()
    }
}

fn local_line(t: Timestamp, tz: &TimeZone) -> String {
    let z = t.to_zoned_datetime(tz.clone());
    format!("{} {} {}", z.strftime("%Y-%m-%d"), hm(&z), z.strftime("%Z"))
}

fn bound_info(b: &Bound, utc: Timestamp) -> Result<BoundInfo> {
    let z = utc.to_zoned_datetime(zone(&b.zone)?);
    Ok(BoundInfo {
        local: format!("{} {}", z.strftime("%Y-%m-%d"), hm(&z)),
        zone: b.zone.clone(),
        abbreviation: z.strftime("%Z").to_string(),
        offset: z.strftime("%:z").to_string(),
        utc,
        ms: utc.as_millisecond(),
    })
}

/// `A – B`, leaving out B's date when it is A's.
fn period(a: &Zoned, b: &Zoned, suffix: impl Fn(&Zoned) -> String) -> String {
    let date = |z: &Zoned| z.strftime("%Y-%m-%d").to_string();
    let end = if date(a) == date(b) {
        format!("{}{}", hm(b), suffix(b))
    } else {
        format!("{} {}{}", date(b), hm(b), suffix(b))
    };
    format!("{} {}{} – {end}", date(a), hm(a), suffix(a))
}

/// Time ticks over `[start, end]` at a round step in `tz`, at most
/// [`MAX_TICKS`]. Steps divide a day, so they stay aligned across midnight; in a
/// DST change the local clock decides (a repeated hour gives one tick).
pub fn ticks(start: Timestamp, end: Timestamp, tz: &TimeZone) -> Vec<Tick> {
    // No 20 min step: half-hours read better than thirds of an hour.
    const STEPS: [i64; 13] = [1, 2, 5, 10, 15, 30, 60, 120, 180, 240, 360, 720, 1440];
    let span = (end.as_second() - start.as_second()).max(1) / 60;
    let step = STEPS
        .iter()
        .copied()
        .find(|s| span / s < MAX_TICKS as i64)
        .unwrap_or(1440);
    let local = start.to_zoned_datetime(tz.clone()).datetime();
    let minute_of_day = i64::from(local.hour()) * 60 + i64::from(local.minute());
    let floored = minute_of_day / step * step;
    let mut civil: DateTime = local
        .date()
        .at((floored / 60) as i8, (floored % 60) as i8, 0, 0);
    let mut out: Vec<Tick> = Vec::new();
    let mut last_date = None;
    // Bounded: the window is at most 72 h, so a few hundred steps at most.
    for _ in 0..2000 {
        let Ok(z) = tz.to_ambiguous_zoned_datetime(civil).compatible() else {
            break;
        };
        let t = z.timestamp();
        if t > end {
            break;
        }
        if t >= start && out.last().is_none_or(|l: &Tick| l.ms < t.as_millisecond()) {
            let date = z.strftime("%Y-%m-%d").to_string();
            out.push(Tick {
                ms: t.as_millisecond(),
                label: z.strftime("%H:%M").to_string(),
                date: (last_date.as_ref() != Some(&date)).then(|| date.clone()),
            });
            last_date = Some(date);
        }
        match civil.checked_add(SignedDuration::from_mins(step)) {
            Ok(c) => civil = c,
            Err(_) => break,
        }
    }
    out
}

/// Header facts of the first source with a trace.
fn trace_header(sources: &[SourceInput]) -> Result<Option<Trace>> {
    match sources.iter().find_map(|s| s.raw.as_ref()) {
        Some(raw) => Ok(Some(Trace::from_bytes(raw)?)),
        None => Ok(None),
    }
}

fn aircraft(r: &Resolution, header: Option<&Trace>) -> Aircraft {
    let rec = r.record.as_ref();
    let registration = header
        .and_then(|h| h.registration.clone())
        .or_else(|| r.registration_input.clone())
        .or_else(|| rec.and_then(|r| r.registration.clone()));
    let type_code = header
        .and_then(|h| h.type_code.clone())
        .or_else(|| rec.and_then(|r| r.type_code.clone()));
    let description = header
        .and_then(|h| h.desc.clone())
        .or_else(|| rec.and_then(|r| r.description.clone()));
    let db_flags = match header {
        Some(h) => DbFlags::from_trace_bits(h.db_flags),
        None => rec.map(|r| r.flags).unwrap_or_default(),
    };
    let hex = header.map_or_else(|| r.hex.to_string(), |h| h.icao.clone());
    let mut title = registration.clone().unwrap_or_else(|| hex.clone());
    let ty: Vec<&str> = [type_code.as_deref(), description.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    if !ty.is_empty() {
        title.push_str(" · ");
        title.push_str(&ty.join(" "));
    }
    let db_flags_text = [
        (db_flags.military, "military"),
        (db_flags.interesting, "interesting"),
        (db_flags.pia, "PIA"),
        (db_flags.ladd, "LADD"),
    ]
    .into_iter()
    .filter_map(|(set, name)| set.then_some(name))
    .collect();
    Aircraft {
        hex,
        registration,
        type_code,
        description,
        owner: rec.and_then(|r| r.owner.clone()),
        db_flags,
        db_flags_text,
        title,
    }
}

fn minutes(secs: f64) -> f64 {
    (secs / 6.0).round() / 10.0
}

fn window_report(number: usize, e: &WindowExport<'_>) -> Result<WindowReport> {
    let w = e.window;
    let a = e.analysis;
    let tz = zone(&w.start_bound.zone)?;
    let end_tz = zone(&w.end_bound.zone)?;
    let (zs, ze) = (
        w.start.to_zoned_datetime(tz.clone()),
        w.end.to_zoned_datetime(end_tz),
    );
    let abbr = |z: &Zoned| format!(" {}", z.strftime("%Z"));
    let utc = |t: Timestamp| t.to_zoned_datetime(TimeZone::UTC);

    let mut s = Series::default();
    for (tp, phase) in a.points.iter().zip(&a.phases) {
        let p = &tp.point;
        s.t.push(ms(tp.unix));
        s.lat.push(p.lat);
        s.lon.push(p.lon);
        s.alt_baro.push(match p.alt {
            Some(Altitude::Feet(f)) => Some(f),
            _ => None,
        });
        s.alt_geom.push(p.geom_alt);
        s.gs.push(p.gs);
        s.ias.push(p.ias);
        s.airborne.push(*phase == Phase::Airborne);
    }
    let plot = plot_range(&s.t, (w.start, w.end));
    s.leg = vec![0; a.points.len()];
    for leg in &a.legs {
        for l in &mut s.leg[leg.first..=leg.last] {
            *l = leg.number;
        }
    }
    let bbox = (!s.t.is_empty()).then(|| {
        let fold = |v: &[f64], f: fn(f64, f64) -> f64, init: f64| v.iter().copied().fold(init, f);
        [
            fold(&s.lon, f64::min, f64::INFINITY),
            fold(&s.lat, f64::min, f64::INFINITY),
            fold(&s.lon, f64::max, f64::NEG_INFINITY),
            fold(&s.lat, f64::max, f64::NEG_INFINITY),
        ]
    });
    let fix = |i: usize| Fix {
        ms: s.t[i],
        local: local_line(Timestamp::from_millisecond(s.t[i]).unwrap_or(w.start), &tz),
        lat: s.lat[i],
        lon: s.lon[i],
    };
    let stats = Stats {
        points: s.t.len(),
        legs: a.legs.len(),
        airborne_minutes: minutes(a.airborne_secs),
        max_alt_baro_ft: a.max_alt_ft,
        first: (!s.t.is_empty()).then(|| fix(0)),
        last: s.t.len().checked_sub(1).map(fix),
    };
    let short = |unix: f64| {
        Timestamp::from_millisecond(ms(unix)).map_or_else(
            |_| String::new(),
            |t| {
                let z = t.to_zoned_datetime(tz.clone());
                format!("{} {}", hm(&z), z.strftime("%Z"))
            },
        )
    };
    let legs = a
        .legs
        .iter()
        .map(|l| LegInfo {
            number: l.number,
            label: format!("L{}", l.number),
            first: l.first,
            last: l.last,
            start_ms: ms(l.start_unix),
            end_ms: ms(l.end_unix),
            start_local: short(l.start_unix),
            end_local: short(l.end_unix),
            airborne_minutes: minutes(l.airborne_secs),
            max_alt_baro_ft: l.max_alt_ft,
        })
        .collect();
    let gaps = a
        .gaps
        .iter()
        .map(|g| GapInfo {
            from_ms: ms(g.from_unix),
            to_ms: ms(g.to_unix),
            minutes: minutes(g.secs()),
        })
        .collect();
    let warnings = e
        .assessment
        .warnings
        .iter()
        .map(WarningInfo::from)
        .collect();
    let sources = e
        .sources
        .iter()
        .map(|src| {
            let repository = src.release.repo();
            SourceInfo {
                day: src.release.day,
                release: src.release.tag.clone(),
                source: src.release.source.to_string(),
                release_url: format!(
                    "https://github.com/{repository}/releases/tag/{}",
                    src.release.tag
                ),
                repository,
                asset_urls: src.asset_urls.clone(),
                fallback_used: src.fallback_used,
                trace: src.raw.as_ref().map(|raw| TraceInfo {
                    sha256: crate::export::sha256_hex(raw),
                    bytes: raw.len(),
                }),
            }
        })
        .collect();
    Ok(WindowReport {
        number,
        start: bound_info(&w.start_bound, w.start)?,
        end: bound_info(&w.end_bound, w.end)?,
        period_local: period(&zs, &ze, abbr),
        period_utc: format!(
            "{} UTC",
            period(&utc(w.start), &utc(w.end), |_| String::new())
        ),
        status: e.assessment.status,
        summary: e.assessment.summary.clone(),
        warnings,
        stats,
        legs,
        gaps,
        plot,
        ticks: ticks(at_ms(plot.start_ms)?, at_ms(plot.end_ms)?, &tz),
        tick_zone: w.start_bound.zone.clone(),
        bbox,
        series: s,
        sources,
    })
}

/// The report of `windows` (one: [`Kind::Single`]; several: [`Kind::Combined`]),
/// all for the same aircraft. The windows must have data (see
/// `fetch::WindowOutcome::export`).
pub fn report(windows: &[WindowExport<'_>], generated_at: Timestamp) -> Result<Report> {
    report_as(windows, generated_at, None)
}

/// [`report`], with the kind forced (a combined report of one window).
pub fn report_as(
    windows: &[WindowExport<'_>],
    generated_at: Timestamp,
    kind: Option<Kind>,
) -> Result<Report> {
    let first = windows
        .first()
        .ok_or_else(|| Error::Export("a report needs at least one window".into()))?;
    let header = windows
        .iter()
        .find_map(|w| trace_header(w.sources).transpose())
        .transpose()?;
    let tz = zone(&first.window.start_bound.zone)?;
    Ok(Report {
        format: REPORT_FORMAT,
        kind: kind.unwrap_or(if windows.len() == 1 {
            Kind::Single
        } else {
            Kind::Combined
        }),
        tool: Tool {
            name: "alg",
            version: crate::VERSION,
        },
        generated_at,
        generated_local: generated_at
            .to_zoned_datetime(tz)
            .strftime("%Y-%m-%d %H:%M %Z")
            .to_string(),
        aircraft: aircraft(first.aircraft, header.as_ref()),
        windows: windows
            .iter()
            .enumerate()
            .map(|(i, w)| window_report(i + 1, w))
            .collect::<Result<_>>()?,
        attribution: Attribution {
            data: ATTRIBUTION,
            map: MAP_ATTRIBUTION,
            dataset_note: DATASET_NOTE,
        },
    })
}

/// The report as pretty JSON with a trailing newline.
pub fn to_json(r: &Report) -> Result<Vec<u8>> {
    let mut v = serde_json::to_vec_pretty(r)?;
    v.push(b'\n');
    Ok(v)
}

#[cfg(test)]
mod tests;
