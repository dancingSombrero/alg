use super::*;
use crate::trace::{FLAG_NEW_LEG, FLAG_STALE, Point, Trace};
use crate::window::merge_points;
use jiff::civil::date;

const NOW: &str = "2026-12-10T12:00:00Z";

fn fixture(name: &str) -> Trace {
    let path = format!(
        "{}/../../fixtures/traces/{name}.json.gz",
        env!("CARGO_MANIFEST_DIR")
    );
    Trace::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn utc_window(from: &str, to: &str) -> Window {
    Window::parse(from, to, "UTC", None, NOW.parse().unwrap()).unwrap()
}

/// Analyses fixture traces over a UTC window ("YYYY-MM-DD HH:MM").
fn run(names: &[&str], from: &str, to: &str) -> (Analysis, Assessment) {
    let traces: Vec<Trace> = names.iter().map(|n| fixture(n)).collect();
    let refs: Vec<&Trace> = traces.iter().collect();
    let w = utc_window(from, to);
    let a = analyse(&merge_points(&refs), &w);
    let s = assess(&Inputs {
        analysis: Some(&a),
        window_warnings: &w.warnings,
        ..Inputs::default()
    });
    (a, s)
}

fn unix(s: &str) -> f64 {
    s.parse::<Timestamp>().unwrap().as_second() as f64
}

const B738: &str = "2026-12-08_prod_a4417d";
const DV20: &str = "2026-12-08_prod_a2a07d";
const B738_2023: &str = "2023-09-15_prod_a4417d";

fn point(secs: f64, alt: Option<Altitude>, gs: Option<f64>, flags: u32) -> TimedPoint {
    TimedPoint {
        unix: secs,
        trace: 0,
        point: Point {
            secs,
            lat: 40.0,
            lon: -75.0,
            alt,
            gs,
            track: None,
            flags,
            vrate: None,
            source: None,
            geom_alt: None,
            geom_rate: None,
            ias: None,
            roll: None,
        },
    }
}

#[test]
fn whole_day_legs_follow_the_leg_flag() {
    let (a, s) = run(&[B738], "2026-12-08 00:00", "2026-12-09 00:00");
    assert_eq!(a.points.len(), 4554);
    let starts: Vec<f64> = a.legs.iter().map(|l| l.start_unix).collect();
    assert_eq!(a.legs.len(), 4, "the first point plus three leg flags");
    assert_eq!(starts[1].round(), unix("2026-12-08T12:06:50Z"));
    assert_eq!(starts[2].round(), unix("2026-12-08T16:17:09Z"));
    assert_eq!(starts[3].round(), unix("2026-12-08T20:47:38Z"));
    assert!(a.legs.windows(2).all(|l| l[0].last + 1 == l[1].first));
    assert_eq!(a.legs.last().unwrap().last, a.points.len() - 1);
    assert_eq!(a.max_alt_ft, Some(41000));
    // Four ~2.5–3 h B738 flights.
    for leg in &a.legs {
        assert!(
            (140.0..190.0).contains(&(leg.airborne_secs / 60.0)),
            "{leg:?}"
        );
    }
    assert!(!a.clipped_start && !a.clipped_end);
    assert!(a.gaps.is_empty());
    assert_eq!(s.status, Status::Green);
    assert!(s.warnings.is_empty());
    assert_eq!(s.summary, "4554 points, 4 legs, 652 min airborne");
}

#[test]
fn one_leg_with_margins_is_green() {
    // Leg 16:17–19:32; the previous leg ends 15:09, the next starts 20:47.
    let (a, s) = run(&[B738], "2026-12-08 16:00", "2026-12-08 20:00");
    assert_eq!(a.legs.len(), 1);
    assert_eq!(a.points.len(), 1045);
    assert_eq!(s.status, Status::Green, "{s:?}");
}

#[test]
fn window_inside_a_flight_is_clipped_at_both_ends() {
    let (a, s) = run(&[B738], "2026-12-08 13:00", "2026-12-08 15:00");
    assert!(a.clipped_start && a.clipped_end);
    assert!(a.phases.iter().all(|&p| p == Phase::Airborne));
    assert_eq!(s.status, Status::Amber);
    assert_eq!(s.warnings, vec![Warning::ClippedStart, Warning::ClippedEnd]);
}

#[test]
fn taxi_at_the_start_is_not_clipping_but_the_climb_is() {
    // Taxiing from 12:06, airborne from about 12:19.
    let (a, s) = run(&[B738], "2026-12-08 12:10", "2026-12-08 15:30");
    assert!(!a.clipped_start, "on the ground at the start");
    assert_eq!(s.status, Status::Green);
    let (a, _) = run(&[B738], "2026-12-08 12:20", "2026-12-08 15:30");
    assert!(a.clipped_start, "climbing through 1,400 ft at the start");
    assert!(!a.clipped_end);
}

#[test]
fn ga_aircraft_without_ground_reports() {
    // The DV20 never reports `ground`: no point may be taken as airborne for
    // that reason alone, but its speeds show it flying throughout.
    let t = fixture(DV20);
    assert!(t.points.iter().all(|p| p.alt != Some(Altitude::Ground)));
    let (a, s) = run(&[DV20], "2026-12-08 00:00", "2026-12-09 00:00");
    assert_eq!(a.legs.len(), 3);
    assert!(a.phases.iter().all(|&p| p == Phase::Airborne));
    // The first point (00:02) is airborne, so a midnight start clips a flight.
    assert!(a.clipped_start);
    // Coverage ends at 23:34, 25 min before the end: not clipped.
    assert!(!a.clipped_end);
    // 00:17 → 13:43 without a leg flag, and 21:35 → 22:31.
    let gaps: Vec<(f64, f64)> = a
        .gaps
        .iter()
        .map(|g| (g.from_unix.round(), g.to_unix.round()))
        .collect();
    assert_eq!(
        gaps,
        vec![
            (unix("2026-12-08T00:17:06Z"), unix("2026-12-08T13:43:57Z")),
            (unix("2026-12-08T21:35:28Z"), unix("2026-12-08T22:31:10Z")),
        ]
    );
    assert_eq!(s.status, Status::Amber);
    assert_eq!(
        s.warnings[1].to_string(),
        "no data for 807 min while airborne (2026-12-08T00:17:06Z to \
         2026-12-08T13:43:57Z): lost coverage, or unrelated flights"
    );

    // Leg 18:51–19:34 (coverage is lost at ~2,000 ft).
    let (a, _) = run(&[DV20], "2026-12-08 18:40", "2026-12-08 19:40");
    assert_eq!(a.legs.len(), 1);
    assert!(!a.clipped_start);
    assert!(a.clipped_end, "last seen airborne 5 min before the end");
    let (a, s) = run(&[DV20], "2026-12-08 18:40", "2026-12-08 19:50");
    assert!(!a.clipped_end, "15 min before the end");
    assert_eq!(s.status, Status::Green);
}

#[test]
fn gaps_across_a_leg_start_are_turnarounds() {
    // 2023: legs often start airborne after a gap (readsb saw no ground).
    let (a, s) = run(&[B738_2023], "2023-09-15 00:00", "2023-09-16 00:00");
    assert_eq!(a.legs.len(), 6);
    assert!(a.clipped_start, "airborne at 00:00:14");
    assert!(!a.clipped_end);
    assert_eq!(a.gaps.len(), 6);
    for g in &a.gaps {
        let next = a.points.iter().find(|p| p.unix == g.to_unix).unwrap();
        assert!(!next.point.is_new_leg());
        assert!(g.secs() > GAP_SECS);
    }
    assert_eq!(s.warnings.len(), 7);

    // A leg starting airborne 21 min after the window start.
    let (a, s) = run(&[B738_2023], "2023-09-15 02:00", "2023-09-15 04:00");
    assert!(!a.clipped_start && !a.clipped_end);
    assert_eq!(a.gaps.len(), 1);
    assert_eq!(s.status, Status::Amber);
}

#[test]
fn empty_window_and_missing_trace_are_red() {
    let (a, s) = run(&[B738], "2026-12-08 05:00", "2026-12-08 11:00");
    assert!(a.points.is_empty() && a.legs.is_empty());
    assert_eq!(s.status, Status::Red);
    assert_eq!(
        s.summary,
        "the aircraft's trace has no points inside the window"
    );
    let s = assess(&Inputs::default());
    assert_eq!(s.status, Status::Red);
    let s = assess(&Inputs {
        window_warnings: &[WindowWarning::MayNotBePublished],
        ..Inputs::default()
    });
    assert!(s.summary.ends_with("(the data may not be published yet)"));
}

#[test]
fn failure_wins_and_other_warnings_make_amber() {
    let (a, _) = run(&[B738], "2026-12-08 16:00", "2026-12-08 20:00");
    let s = assess(&Inputs {
        failure: Some("throttled".into()),
        analysis: Some(&a),
        ..Inputs::default()
    });
    assert_eq!((s.status, s.summary.as_str()), (Status::Error, "throttled"));

    let ww = [
        WindowWarning::MayNotBePublished,
        WindowWarning::StartsBeforeArchive {
            first_day: date(2023, 2, 16),
        },
    ];
    let s = assess(&Inputs {
        analysis: Some(&a),
        registration: Some("registration mismatch".into()),
        sources: Some("prod and staging disagree".into()),
        fallback_days: vec![date(2026, 12, 8)],
        window_warnings: &ww,
        ..Inputs::default()
    });
    assert_eq!(s.status, Status::Amber);
    assert_eq!(s.warnings.len(), 4, "not-published is dropped: {s:?}");
    assert_eq!(
        s.warnings[3].to_string(),
        "the full release download was used for 2026-12-08 (the bucket could not be located)"
    );
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["status"], "amber");
    assert_eq!(json["warnings"][3]["kind"], "fallback_used");
}

#[test]
fn window_across_midnight_merges_days() {
    // Two consecutive days, built from one fixture: day 2 is day 1 moved on
    // by 24 h. The window 23:25–01:00 crosses midnight during no flight
    // (landed 23:23; day 1's last point 23:28 is on the ground, day 2's
    // first 00:51).
    let d1 = fixture(B738);
    let mut d2 = d1.clone();
    d2.timestamp += 86_400.0;
    let w = utc_window("2026-12-08 23:25", "2026-12-09 01:00");
    assert_eq!(w.utc_days().len(), 2);
    let all = merge_points(&[&d1, &d2]);
    let a = analyse(&all, &w);
    // readsb flags no leg at a day's first point, and none is due here.
    assert_eq!(a.legs.len(), 1);
    assert!(a.points.iter().any(|p| p.trace == 0) && a.points.iter().any(|p| p.trace == 1));
    assert!(!a.clipped_start && !a.clipped_end);

    // A flight crossing midnight: day 1 ends airborne, day 2 starts airborne
    // (the 2023 fixture starts at cruise just after midnight).
    let d2 = fixture(B738_2023);
    let mut d1 = d2.clone();
    d1.timestamp -= 86_400.0;
    let w = utc_window("2023-09-15 00:00", "2023-09-15 03:00");
    let a = analyse(&merge_points(&[&d1, &d2]), &w);
    assert!(a.clipped_start);
}

#[test]
fn phase_rules() {
    use Altitude::{Feet, Ground};
    let pts = vec![
        point(0.0, Some(Ground), Some(80.0), FLAG_NEW_LEG), // ground reported, even fast
        point(1.0, Some(Feet(1000)), Some(60.0), 0),        // fast
        point(2.0, Some(Feet(1600)), Some(10.0), 0),        // 600 ft above the leg's lowest
        point(3.0, Some(Feet(1100)), Some(10.0), 0),        // slow and low
        point(4.0, Some(Feet(1100)), None, 0),              // undecided: nearest is 3
        point(9.0, Some(Feet(1100)), None, 0),              // undecided: nearest is 10
        point(10.0, Some(Feet(3000)), None, 0),             // high
        point(20.0, Some(Feet(5000)), None, FLAG_NEW_LEG),  // new leg: lowest is 5000
        point(21.0, None, None, 0),                         // nothing decided in the leg
    ];
    use Phase::{Airborne as A, Ground as G};
    assert_eq!(phases(&pts), vec![G, A, A, G, G, A, A, A, G]);
}

#[test]
fn clipping_rules_at_a_bound() {
    use Altitude::{Feet, Ground};
    let w = utc_window("2026-12-08 12:00", "2026-12-08 13:00");
    let s = w.start.as_second() as f64;
    let air = |t: f64, flags| point(t, Some(Feet(30000)), Some(400.0), flags);
    let gnd = |t: f64| point(t, Some(Ground), Some(5.0), 0);
    let clipped = |pts: Vec<TimedPoint>| analyse(&pts, &w).clipped_start;
    // Airborne on both sides.
    assert!(clipped(vec![air(s - 60.0, 0), air(s + 60.0, 0)]));
    // Airborne just inside, nothing outside.
    assert!(clipped(vec![air(s + 300.0, 0)]));
    // Airborne just inside, but on the ground just before: took off at the start.
    assert!(!clipped(vec![gnd(s - 60.0), air(s + 60.0, 0)]));
    // Airborne just before, then a long gap: still clipped.
    assert!(clipped(vec![air(s - 60.0, 0), air(s + 3000.0, 0)]));
    // ...unless the next point starts a new leg (readsb saw it land).
    assert!(!clipped(vec![
        air(s - 60.0, 0),
        air(s + 3000.0, FLAG_NEW_LEG)
    ]));
    // Airborne just before, on the ground just inside: landed at the start.
    assert!(!clipped(vec![air(s - 60.0, 0), gnd(s + 60.0)]));
    // Airborne, but more than 10 min from the bound on both sides.
    assert!(!clipped(vec![air(s - 700.0, 0), air(s + 700.0, 0)]));
}

#[test]
fn source_comparison() {
    let t = fixture(B738);
    let w = utc_window("2026-12-08 13:00", "2026-12-08 15:00");
    let a = crate::window::window_points(&[&t], &w);
    let same = compare_sources(&a, &a);
    assert!(same.compared > 500);
    assert_eq!(same.median_offset_m, Some(0.0));
    assert_eq!(same.disagreement("prod", "staging"), None);

    // Every other point: same track, same coverage.
    let thinned: Vec<TimedPoint> = a.iter().step_by(2).cloned().collect();
    let c = compare_sources(&a, &thinned);
    assert!(c.median_offset_m.unwrap() < 200.0, "{c:?}");
    assert_eq!(c.disagreement("prod", "staging"), None);

    // Half the window missing.
    let half: Vec<TimedPoint> = a[..a.len() / 2].to_vec();
    let msg = compare_sources(&a, &half)
        .disagreement("prod", "staging")
        .unwrap();
    assert!(
        msg.starts_with("prod and staging disagree: prod covers"),
        "{msg}"
    );

    // Positions 0.1° (11 km) north.
    let moved: Vec<TimedPoint> = a
        .iter()
        .cloned()
        .map(|mut p| {
            p.point.lat += 0.1;
            p
        })
        .collect();
    let c = compare_sources(&a, &moved);
    assert_eq!(c.far, c.compared);
    assert!(
        c.disagreement("prod", "staging")
            .unwrap()
            .contains("positions differ (median 11.1 km")
    );

    // Stale points are not compared.
    let stale: Vec<TimedPoint> = a
        .iter()
        .cloned()
        .map(|mut p| {
            p.point.flags |= FLAG_STALE;
            p
        })
        .collect();
    assert_eq!(compare_sources(&stale, &a).compared, 0);
}

#[test]
fn distance() {
    // One degree of latitude.
    assert!((distance_m(0.0, 0.0, 1.0, 0.0) - 111_195.0).abs() < 1.0);
    assert_eq!(distance_m(51.5, -0.1, 51.5, -0.1), 0.0);
}
