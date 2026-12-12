//! Window import from CSV (P4 polish, `docs/POLISH.md`).
//!
//! Six columns: start date, start time, start zone, end date, end time, end
//! zone, e.g. `1/15/2026,08:00:00,EST,1/15/2026,12:00:00,EST`. A first line
//! that is not a row (a header) is skipped, as are blank lines.
//!
//! - Dates are `M/D/YYYY` or `YYYY-MM-DD`; times `H:MM` or `H:MM:SS` (24 h).
//! - A zone is a North American abbreviation (`EST`, `EDT`, `CST`, … `HST`),
//!   `UTC`/`GMT`, an IANA name (`America/New_York`) or a whole-hour offset
//!   (`-05:00`). An abbreviation names a region's zone *and* an offset: the
//!   offset must be the zone's at that time (EST on an August date is an
//!   error, not an hour's shift), and it settles which of a repeated hour
//!   (DST ending) is meant.
//!
//! The local times come out as `2026-01-15T08:00`, as the app's date fields
//! hold them. Rows are not checked as windows here (end after start, length, archive
//! range): the caller does that, as for typed rows.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use serde::Serialize;

use crate::job::WindowInput;
use crate::window::Fold;

/// A row read from the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportedWindow {
    /// 1-based line in the file.
    pub line: usize,
    pub input: WindowInput,
}

/// A line that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportError {
    pub line: usize,
    pub text: String,
}

/// The rows read, in file order, and the lines that failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Import {
    pub windows: Vec<ImportedWindow>,
    pub errors: Vec<ImportError>,
}

/// Abbreviations and the zone and UTC offset (hours) they stand for.
const ABBREVIATIONS: [(&str, &str, i8); 12] = [
    ("EST", "America/New_York", -5),
    ("EDT", "America/New_York", -4),
    ("CST", "America/Chicago", -6),
    ("CDT", "America/Chicago", -5),
    ("MST", "America/Denver", -7),
    ("MDT", "America/Denver", -6),
    ("PST", "America/Los_Angeles", -8),
    ("PDT", "America/Los_Angeles", -7),
    ("AKST", "America/Anchorage", -9),
    ("AKDT", "America/Anchorage", -8),
    ("HST", "Pacific/Honolulu", -10),
    ("UTC", "UTC", 0),
];

/// A zone column: the IANA zone, and the offset it insists on, if any.
fn zone(token: &str) -> Result<(String, Option<Offset>), String> {
    let t = token.trim();
    let upper = t.to_ascii_uppercase();
    let upper = if matches!(upper.as_str(), "GMT" | "Z") {
        "UTC".to_owned()
    } else {
        upper
    };
    if let Some((_, z, h)) = ABBREVIATIONS.iter().find(|(a, _, _)| *a == upper) {
        return Ok(((*z).to_owned(), Some(Offset::constant(*h))));
    }
    if let Some(h) = whole_hour_offset(t) {
        let zone = match h {
            0 => "UTC".to_owned(),
            // POSIX sign: Etc/GMT+5 is UTC-05:00.
            h => format!("Etc/GMT{:+}", -h),
        };
        if TimeZone::get(&zone).is_ok() {
            return Ok((zone, Some(Offset::constant(h))));
        }
    }
    if !t.is_empty() && TimeZone::get(t).is_ok() {
        return Ok((t.to_owned(), None));
    }
    Err(format!(
        "unknown time zone {t:?} (use e.g. EST, EDT, America/New_York or -05:00)"
    ))
}

/// `-05:00`, `+0300`, `-5`: whole hours only.
fn whole_hour_offset(t: &str) -> Option<i8> {
    let (sign, rest) = match t.as_bytes().first()? {
        b'+' => (1, &t[1..]),
        b'-' => (-1, &t[1..]),
        _ => return None,
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h, m),
        None if rest.len() == 4 => rest.split_at(2),
        None => (rest, "0"),
    };
    let h: i8 = h.parse().ok()?;
    let m: u8 = m.parse().ok()?;
    (m == 0 && (0..=14).contains(&h)).then_some(sign * h)
}

fn date(t: &str) -> Option<Date> {
    let t = t.trim();
    if let Ok(d) = t.parse::<Date>() {
        return Some(d);
    }
    let mut it = t.split('/');
    let (m, d, y) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || y.len() != 4 {
        return None;
    }
    Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?).ok()
}

fn time(t: &str) -> Option<Time> {
    let mut it = t.trim().split(':');
    let h: i8 = it.next()?.parse().ok()?;
    let m: i8 = it.next()?.parse().ok()?;
    let s: i8 = match it.next() {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    if it.next().is_some() {
        return None;
    }
    Time::new(h, m, s, 0).ok()
}

/// One bound: the form's local text, the zone, and the fold when the
/// abbreviation picks one instance of a repeated time.
fn bound(which: &str, d: &str, t: &str, z: &str) -> Result<(String, String, Option<Fold>), String> {
    let day = date(d)
        .ok_or_else(|| format!("{which} date {:?} is not a date (e.g. 1/15/2026)", d.trim()))?;
    let at =
        time(t).ok_or_else(|| format!("{which} time {:?} is not a time (e.g. 06:30)", t.trim()))?;
    let (name, want) = zone(z).map_err(|e| format!("{which}: {e}"))?;
    let local = DateTime::from_parts(day, at);
    let text = if at.second() == 0 {
        local.strftime("%Y-%m-%dT%H:%M").to_string()
    } else {
        local.strftime("%Y-%m-%dT%H:%M:%S").to_string()
    };
    let Some(want) = want else {
        return Ok((text, name, None));
    };
    let tz = TimeZone::get(&name).map_err(|e| format!("{which}: {name}: {e}"))?;
    let mismatch = |actual: Offset| {
        let abbr = tz
            .to_ambiguous_timestamp(local)
            .compatible()
            .map(|ts| tz.to_offset_info(ts).abbreviation().to_owned())
            .unwrap_or_default();
        format!(
            "{which}: {} is not in effect in {name} at {text} ({abbr}, UTC{actual} then)",
            z.trim()
        )
    };
    let fold = match tz.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } if offset == want => None,
        AmbiguousOffset::Unambiguous { offset } => return Err(mismatch(offset)),
        AmbiguousOffset::Fold { before, .. } if want == before => Some(Fold::Earlier),
        AmbiguousOffset::Fold { after, .. } if want == after => Some(Fold::Later),
        AmbiguousOffset::Fold { before, .. } => return Err(mismatch(before)),
        AmbiguousOffset::Gap { .. } => {
            return Err(format!(
                "{which}: {text} does not exist in {name} (the clocks skip it for daylight saving time)"
            ));
        }
    };
    Ok((text, name, fold))
}

fn row(cells: &[&str]) -> Result<WindowInput, String> {
    let [sd, st, sz, ed, et, ez] = cells else {
        return Err(format!(
            "expected 6 columns (start date, time, zone, end date, time, zone), found {}",
            cells.len()
        ));
    };
    let (start, start_zone, start_fold) = bound("start", sd, st, sz)?;
    let (end, end_zone, end_fold) = bound("end", ed, et, ez)?;
    Ok(WindowInput {
        start,
        start_zone,
        start_fold,
        end,
        end_zone,
        end_fold,
    })
}

fn cells(line: &str) -> Vec<&str> {
    line.split(',')
        .map(|c| c.trim().trim_matches('"').trim())
        .collect()
}

/// Reads windows from CSV text.
pub fn windows_csv(text: &str) -> Import {
    let mut out = Import::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut first = true;
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let c = cells(line);
        // A header: the first line, when it does not start with a date.
        if std::mem::take(&mut first) && date(c[0]).is_none() {
            continue;
        }
        match row(&c) {
            Ok(input) => out.windows.push(ImportedWindow { line: i + 1, input }),
            Err(text) => out.errors.push(ImportError { line: i + 1, text }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "Start Date,Start Time,Start TZ,End Date,End Time,End TZ\r\n\
        1/15/2026,08:00:00,EST,1/15/2026,12:00:00,EST\r\n\
        7/15/2026,08:00:00,EDT,7/15/2026,12:00:00,EDT\r\n\
        \r\n\
        10/2/2026,13:00:00,EDT,10/2/2026,16:30:15,EDT\r\n";

    #[test]
    fn reads_the_six_column_format() {
        let r = windows_csv(FILE);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let w: Vec<(usize, &str, &str, &str)> = r
            .windows
            .iter()
            .map(|w| {
                (
                    w.line,
                    w.input.start.as_str(),
                    w.input.end.as_str(),
                    w.input.start_zone.as_str(),
                )
            })
            .collect();
        assert_eq!(
            w,
            [
                (
                    2,
                    "2026-01-15T08:00",
                    "2026-01-15T12:00",
                    "America/New_York"
                ),
                (
                    3,
                    "2026-07-15T08:00",
                    "2026-07-15T12:00",
                    "America/New_York"
                ),
                (
                    5,
                    "2026-10-02T13:00",
                    "2026-10-02T16:30:15",
                    "America/New_York"
                ),
            ]
        );
        assert_eq!(r.windows[0].input.end_zone, "America/New_York");
        assert!(r.windows.iter().all(|w| w.input.start_fold.is_none()));
    }

    #[test]
    fn the_abbreviation_must_fit_the_date() {
        let r = windows_csv("7/15/2026,08:00,EST,7/15/2026,12:00,EST\n");
        assert!(r.windows.is_empty());
        assert_eq!(r.errors[0].line, 1);
        assert_eq!(
            r.errors[0].text,
            "start: EST is not in effect in America/New_York at 2026-07-15T08:00 (EDT, UTC-04 then)"
        );
    }

    #[test]
    fn the_abbreviation_picks_the_repeated_hour() {
        // 2026-11-01 01:30 happens twice in New York: EDT, then EST.
        let r = windows_csv(
            "2026-11-01,01:30,EDT,2026-11-01,03:00,EST\n\
             2026-11-01,01:30,EST,2026-11-01,03:00,EST\n\
             2026-11-01,01:30,America/New_York,2026-11-01,03:00,America/New_York\n",
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let folds: Vec<_> = r.windows.iter().map(|w| w.input.start_fold).collect();
        assert_eq!(folds, [Some(Fold::Earlier), Some(Fold::Later), None]);
    }

    #[test]
    fn other_zone_forms_and_bad_lines() {
        let r = windows_csv(
            "2026-12-08,11:00,America/Chicago,2026-12-08,15:00,cst\n\
             2026-12-08,16:00,UTC,2026-12-08,20:00,-05:00\n\
             2026-12-08,16:00,Mars/Olympus,2026-12-08,20:00,UTC\n\
             2026-12-08,16:00,UTC\n\
             13/40/2026,16:00,UTC,2026-12-08,20:00,UTC\n\
             2026-03-08,02:30,EST,2026-03-08,04:00,EDT\n",
        );
        assert_eq!(r.windows.len(), 2);
        assert_eq!(r.windows[0].input.end_zone, "America/Chicago");
        assert_eq!(r.windows[1].input.end_zone, "Etc/GMT+5");
        let errors: Vec<(usize, &str)> = r
            .errors
            .iter()
            .map(|e| (e.line, e.text.split(" (").next().unwrap()))
            .collect();
        assert_eq!(
            errors,
            [
                (3, "start: unknown time zone \"Mars/Olympus\""),
                (4, "expected 6 columns"),
                (5, "start date \"13/40/2026\" is not a date"),
                (
                    6,
                    "start: 2026-03-08T02:30 does not exist in America/New_York"
                ),
            ]
        );
    }

    #[test]
    fn imported_rows_make_windows() {
        let r = windows_csv(FILE);
        let now = "2026-12-12T08:00:00Z".parse().unwrap();
        let w = r.windows[0].input.window(now).unwrap();
        assert_eq!(w.start.to_string(), "2026-01-15T13:00:00Z");
    }
}
