//! Golden models live in `fixtures/golden/report/`. Regenerate them with
//! `ALG_UPDATE_GOLDEN=1 cargo test -p alg-core --lib report` and review the diff.

use super::*;
use crate::aircraft::ResolvedBy;
use crate::fetch::{WindowOutcome, assemble, local_days};
use crate::retrieval::{Release, Source};
use crate::window::Window;
use jiff::civil::date;
use std::path::PathBuf;

const NOW: &str = "2026-12-10T12:00:00Z";
const GENERATED: &str = "2026-12-10T19:30:00Z";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn n3731t() -> Resolution {
    Resolution {
        hex: "a4417d".parse().unwrap(),
        by: ResolvedBy::NNumber,
        registration_input: Some("N3731T".into()),
        record: None,
    }
}

fn prod(day: jiff::civil::Date) -> (Release, PathBuf) {
    let release = Release {
        tag: crate::retrieval::releases::tag_for(day, Source::Prod, 0),
        day,
        source: Source::Prod,
        n: 0,
        repo_year: day.year(),
        approx_bytes: 0,
    };
    let path = repo_root().join(format!("fixtures/traces/{day}_prod_a4417d.json.gz"));
    (release, path)
}

/// Windows in `zone` over the N3731T fixture days.
fn outcomes(windows: &[(&str, &str)], zone: &str) -> Vec<WindowOutcome> {
    let days = local_days(&[prod(date(2026, 12, 1)), prod(date(2026, 12, 8))]).unwrap();
    windows
        .iter()
        .map(|(from, to)| {
            let w = Window::parse(from, to, zone, None, NOW.parse().unwrap()).unwrap();
            assemble(&n3731t(), &w, &days).unwrap()
        })
        .collect()
}

fn build(outcomes: &[WindowOutcome], aircraft: &Resolution) -> Report {
    let at: Timestamp = GENERATED.parse().unwrap();
    let exports: Vec<_> = outcomes
        .iter()
        .map(|o| o.export(aircraft, at).expect("window has data"))
        .collect();
    report(&exports, at).unwrap()
}

fn golden(name: &str, r: &Report) {
    let path = repo_root().join("fixtures/golden/report").join(name);
    let got = String::from_utf8(to_json(r).unwrap()).unwrap();
    if std::env::var_os("ALG_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (ALG_UPDATE_GOLDEN=1 creates it)", path.display()));
    assert!(
        want.replace('\r', "") == got,
        "{name} differs from the golden file; regenerate with ALG_UPDATE_GOLDEN=1 and review"
    );
}

#[test]
fn golden_single() {
    // Taxi, take-off and a clipped climb (the export golden's window), in New York time.
    let o = outcomes(
        &[("2026-12-08 07:18", "2026-12-08 07:21")],
        "America/New_York",
    );
    golden("single.json", &build(&o, &n3731t()));
}

#[test]
fn golden_combined() {
    let o = outcomes(
        &[
            ("2026-12-08 07:18", "2026-12-08 07:21"),
            ("2026-12-01 09:08", "2026-12-01 09:10"),
        ],
        "America/New_York",
    );
    golden("combined.json", &build(&o, &n3731t()));
}

#[test]
fn single_window_model() {
    let o = outcomes(
        &[("2026-12-08 11:00", "2026-12-08 15:00")],
        "America/New_York",
    );
    let r = build(&o, &n3731t());
    assert_eq!(r.kind, Kind::Single);
    assert_eq!(r.aircraft.title, "N3731T · B738 BOEING 737-800");
    assert_eq!(r.generated_local, "2026-12-10 14:30 EST");
    let w = &r.windows[0];
    assert_eq!(w.period_local, "2026-12-08 11:00 EST – 15:00 EST");
    assert_eq!(w.period_utc, "2026-12-08 16:00 – 20:00 UTC");
    assert_eq!(
        (w.start.abbreviation.as_str(), w.start.offset.as_str()),
        ("EST", "-05:00")
    );
    assert_eq!(w.status, Status::Green);
    assert_eq!((w.stats.points, w.legs.len()), (1045, 1));
    assert_eq!(w.legs[0].label, "L1");
    assert_eq!((w.legs[0].first, w.legs[0].last), (0, 1044));
    let s = &w.series;
    for len in [
        s.lat.len(),
        s.lon.len(),
        s.alt_baro.len(),
        s.alt_geom.len(),
        s.gs.len(),
        s.ias.len(),
        s.leg.len(),
        s.airborne.len(),
    ] {
        assert_eq!(len, s.t.len());
    }
    assert!(s.t.windows(2).all(|p| p[0] < p[1]));
    assert!(s.t[0] >= w.start.ms && *s.t.last().unwrap() < w.end.ms);
    let [x0, y0, x1, y1] = w.bbox.unwrap();
    assert!(x0 < x1 && y0 < y1);
    // The plots run from the first point to the last, not the whole window.
    assert_eq!(w.plot.start_ms, s.t[0]);
    assert_eq!(w.plot.end_ms, *s.t.last().unwrap());
    // 11:17–14:32 → half-hourly ticks inside it.
    let labels: Vec<&str> = w.ticks.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "11:30", "12:00", "12:30", "13:00", "13:30", "14:00", "14:30"
        ]
    );
    assert_eq!(w.ticks[0].date.as_deref(), Some("2026-12-08"));
    assert!(w.ticks[1..].iter().all(|t| t.date.is_none()));
    let src = &w.sources[0];
    assert_eq!(
        src.release_url,
        "https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-prod-0"
    );
    assert_eq!(src.trace.as_ref().unwrap().sha256.len(), 64);
}

#[test]
fn combined_model_keeps_window_order() {
    let o = outcomes(
        &[
            ("2026-12-08 16:00", "2026-12-08 20:00"),
            ("2026-12-08 13:00", "2026-12-08 15:00"),
            ("2026-12-01 13:30", "2026-12-02 00:00"),
        ],
        "UTC",
    );
    let r = build(&o, &n3731t());
    assert_eq!(r.kind, Kind::Combined);
    let w: Vec<_> = r
        .windows
        .iter()
        .map(|w| (w.number, w.status, w.legs.len()))
        .collect();
    assert_eq!(
        w,
        [
            (1, Status::Green, 1),
            (2, Status::Amber, 1),
            (3, Status::Green, 2)
        ]
    );
    let kinds: Vec<&str> = r.windows[1]
        .warnings
        .iter()
        .map(|w| w.kind.as_str())
        .collect();
    assert_eq!(kinds, ["clipped_start", "clipped_end"]);
    let two = &r.windows[2];
    assert_eq!(
        two.period_local,
        "2026-12-01 13:30 UTC – 2026-12-02 00:00 UTC"
    );
    assert_eq!(two.legs[1].first, two.legs[0].last + 1);
    assert_eq!(two.series.leg[two.legs[1].first], 2);
    // The points span about 14:08–23:36 UTC → hourly ticks; the date shows on
    // the first.
    let ticks: Vec<(&str, Option<&str>)> = two
        .ticks
        .iter()
        .map(|t| (t.label.as_str(), t.date.as_deref()))
        .collect();
    assert_eq!(
        ticks,
        [
            ("15:00", Some("2026-12-01")),
            ("16:00", None),
            ("17:00", None),
            ("18:00", None),
            ("19:00", None),
            ("20:00", None),
            ("21:00", None),
            ("22:00", None),
            ("23:00", None)
        ]
    );
}

#[test]
fn plot_range_is_the_points_or_the_window() {
    let w = (
        "2026-12-08T16:00:00Z".parse::<Timestamp>().unwrap(),
        "2026-12-08T20:00:00Z".parse::<Timestamp>().unwrap(),
    );
    let none = plot_range(&[], w);
    assert_eq!(none.start_ms, w.0.as_millisecond());
    assert_eq!(none.end_ms, w.1.as_millisecond());
    let r = plot_range(&[1_000_000, 2_000_000, 9_000_000], w);
    assert_eq!((r.start_ms, r.end_ms), (1_000_000, 9_000_000));
    // One point: a minute around it.
    let one = plot_range(&[5_000_000], w);
    assert_eq!((one.start_ms, one.end_ms), (4_970_000, 5_030_000));
}

#[test]
fn ticks_follow_the_local_clock_across_dst() {
    let tz = TimeZone::get("America/New_York").unwrap();
    // 2026-11-01 00:00 EDT to 04:00 EST: 5 h elapsed, 1:00–2:00 happens twice.
    let start: Timestamp = "2026-11-01T04:00:00Z".parse().unwrap();
    let end: Timestamp = "2026-11-01T09:00:00Z".parse().unwrap();
    let t = ticks(start, end, &tz);
    let labels: Vec<&str> = t.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels.first(), Some(&"00:00"));
    assert_eq!(labels.last(), Some(&"04:00"));
    assert!(t.windows(2).all(|p| p[0].ms < p[1].ms));
    assert!(t.len() <= MAX_TICKS);
}

#[test]
fn a_report_needs_a_window() {
    assert!(report(&[], GENERATED.parse().unwrap()).is_err());
}
