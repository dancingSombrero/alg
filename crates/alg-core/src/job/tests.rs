use super::*;
use crate::aircraft::ResolvedBy;

use crate::retrieval::{Release, Source, TraceFetch, TraceOutcome};
use jiff::civil::date;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-12-10T12:00:00Z";
const D8: Date = date(2026, 12, 8);
const D9: Date = date(2026, 12, 9);

fn now() -> Timestamp {
    NOW.parse().unwrap()
}

fn input(start: &str, end: &str, zone: &str) -> WindowInput {
    WindowInput {
        start: start.into(),
        start_zone: zone.into(),
        start_fold: None,
        end: end.into(),
        end_zone: String::new(),
        end_fold: None,
    }
}

fn utc(start: &str, end: &str) -> Window {
    input(start, end, "UTC").window(now()).unwrap()
}

fn n3731t() -> Resolution {
    Resolution {
        hex: "a4417d".parse().unwrap(),
        by: ResolvedBy::NNumber,
        registration_input: Some("N3731T".into()),
        record: None,
    }
}

fn found(day: Date, name: Option<&str>) -> DayFetch {
    let outcome = match name {
        Some(n) => {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../fixtures/traces/{n}.json.gz"));
            let bytes = std::fs::metadata(&path).unwrap().len();
            TraceOutcome::Found {
                path,
                sha256: String::new(),
                bytes,
            }
        }
        None => TraceOutcome::Absent,
    };
    DayFetch {
        day,
        result: Ok(vec![TraceFetch {
            release: Release {
                tag: format!("v{}-planes-readsb-prod-0", day.strftime("%Y.%m.%d")),
                day,
                source: Source::Prod,
                n: 0,
                repo_year: day.year(),
                approx_bytes: 0,
            },
            asset_urls: vec![],
            outcome,
            fallback_used: false,
            requests: 0,
            bytes: 0,
        }]),
        unpublished: false,
        detail: None,
    }
}

// --- window check ----------------------------------------------------------

#[test]
fn a_valid_window_has_utc_bounds_labels_and_days() {
    let c = check_window(
        &input("2026-12-08T15:30", "2026-12-08 22:00", "America/New_York"),
        now(),
    );
    assert!(c.valid, "{c:?}");
    assert_eq!(c.start_utc.unwrap().to_string(), "2026-12-08T20:30:00Z");
    assert_eq!(c.end_utc.unwrap().to_string(), "2026-12-09T03:00:00Z");
    assert_eq!(c.start_label.as_deref(), Some("2026-12-08 15:30 EST"));
    assert_eq!(c.days, vec![D8, D9]);
    assert_eq!(c.hours, Some(6.5));
    assert!(c.warnings.is_empty());
    // Ends under 30 h before NOW.
    let recent = check_window(&input("2026-12-10 06:00", "2026-12-10 10:00", "UTC"), now());
    assert_eq!(recent.warnings[0].kind, "may_not_be_published");
}

#[test]
fn a_dst_overlap_offers_both_instants() {
    let c = check_window(
        &input("2026-11-01 01:30", "2026-11-01 05:00", "America/New_York"),
        now(),
    );
    assert!(!c.valid);
    let e = c.error.unwrap();
    assert_eq!(e.kind, "ambiguous");
    assert_eq!(e.which, Some(Which::Start));
    let names: Vec<(&str, &str)> = e
        .choices
        .iter()
        .map(|c| (c.abbreviation.as_str(), c.offset.as_str()))
        .collect();
    assert_eq!(names, [("EDT", "-04"), ("EST", "-05")]);
    assert_eq!(e.choices[0].utc.to_string(), "2026-11-01T05:30:00Z");

    let mut chosen = input("2026-11-01 01:30", "2026-11-01 05:00", "America/New_York");
    chosen.start_fold = Some(Fold::Later);
    let c = check_window(&chosen, now());
    assert!(c.valid, "{c:?}");
    assert_eq!(c.start_utc.unwrap().to_string(), "2026-11-01T06:30:00Z");
}

#[test]
fn errors_name_their_bound_and_kind() {
    let gap = check_window(
        &input("2026-03-08 02:30", "2026-03-08 05:00", "America/New_York"),
        now(),
    );
    let e = gap.error.unwrap();
    assert_eq!(
        (e.kind.as_str(), e.which),
        ("non_existent", Some(Which::Start))
    );

    let mut zone = input("2026-12-08 10:00", "2026-12-08 12:00", "America/New_York");
    zone.end_zone = "Mars/Olympus".into();
    let e = check_window(&zone, now()).error.unwrap();
    assert_eq!(
        (e.kind.as_str(), e.which),
        ("unknown_zone", Some(Which::End))
    );

    let e = check_window(&input("2026-12-08 10:00", "2026-12-08 09:00", "UTC"), now())
        .error
        .unwrap();
    assert_eq!((e.kind.as_str(), e.which), ("end_not_after_start", None));
    let e = check_window(&input("2026-12-01 10:00", "2026-12-05 10:00", "UTC"), now())
        .error
        .unwrap();
    assert_eq!(e.kind, "too_long");
    let e = check_window(&input("", "2026-12-05 10:00", "UTC"), now())
        .error
        .unwrap();
    assert_eq!(
        (e.kind.as_str(), e.which),
        ("bad_local_time", Some(Which::Start))
    );
}

#[test]
fn zones_are_the_bundled_iana_names() {
    let z = zones();
    assert!(z.len() > 300, "{}", z.len());
    assert!(z.iter().any(|n| n == "America/New_York"));
    assert!(z.windows(2).all(|p| p[0] <= p[1]));
}

#[test]
fn file_names_follow_the_cli() {
    let w = utc("2026-12-08 16:00", "2026-12-08 20:00");
    let label = file_label(&n3731t());
    assert_eq!(
        file_stem(&label, w.start, w.end),
        "N3731T_20261208T1600Z_20261208T2000Z"
    );
    let w2 = utc("2026-12-08 13:00", "2026-12-08 15:00");
    assert_eq!(
        combined_stem(&label, &[&w, &w2]),
        "N3731T_20261208T1300Z_20261208T2000Z_combined"
    );
}

// --- progress ----------------------------------------------------------------

fn stage(day: Date, stage: Stage) -> Progress {
    Progress::Stage {
        day,
        release: Some("r".into()),
        stage,
    }
}

#[test]
fn a_shared_day_advances_every_window_that_covers_it() {
    let a = utc("2026-12-08 13:00", "2026-12-08 15:00");
    let b = utc("2026-12-08 20:30", "2026-12-09 03:00");
    let mut t = Tracker::new(&[(1, &a), (2, &b)]);
    assert_eq!(t.days(), vec![D8, D9]);

    let start = t.all();
    assert!(start.iter().all(|u| u.stage == WindowStage::Waiting));

    let u = t.apply(&stage(D8, Stage::Indexing));
    assert_eq!(u.len(), 2);
    assert_eq!(u[0].text, "indexing");
    assert_eq!(u[1].text, "indexing day 1/2");

    let u = t.apply(&Progress::Transfer {
        day: D8,
        release: "r".into(),
        requests: 3,
        bytes: 1000,
    });
    assert_eq!(u.iter().map(|x| x.bytes).collect::<Vec<_>>(), [1000, 1000]);

    // Day 9 only touches window 2; starting it finishes day 8.
    let u = t.apply(&stage(D9, Stage::Fetching));
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].id, 2);
    assert_eq!(u[0].text, "fetching day 2/2");
    let all = t.all();
    assert_eq!(all[0].stage, WindowStage::Analysing);
    assert!((all[0].fraction - 0.95).abs() < 1e-9);
    assert!(all[1].fraction > 0.5 && all[1].fraction < 0.95);

    // A failed day (reported as a warning naming it) counts as finished.
    t.apply(&Progress::Warning {
        day: Some(D9),
        message: "no release".into(),
    });
    assert_eq!(t.all()[1].stage, WindowStage::Analysing);
}

#[tokio::test]
async fn a_run_streams_progress_then_results_in_window_order() {
    let a = utc("2026-12-08 16:00", "2026-12-08 20:00");
    let b = utc("2026-12-08 20:30", "2026-12-09 03:00");
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let events = events.clone();
        move |e: JobEvent| events.lock().unwrap().push(e)
    };
    let fetched_days = Arc::new(Mutex::new(Vec::new()));
    let out = run(
        &n3731t(),
        &[(7, a), (3, b)],
        {
            let fetched_days = fetched_days.clone();
            |days: Vec<Date>, progress: Reporter| async move {
                fetched_days.lock().unwrap().extend(days.iter().copied());
                progress.stage(D8, Some("r"), Stage::Fetching);
                progress.stage(D9, Some("r"), Stage::Resolving);
                progress.warning(Some(D9), "D9: no release");
                vec![
                    found(D8, Some("2026-12-08_prod_a4417d")),
                    DayFetch {
                        day: D9,
                        result: Err("2026-12-09: no release".into()),
                        unpublished: false,
                        detail: None,
                    },
                ]
            }
        },
        sink,
    )
    .await
    .unwrap();

    // Each day once.
    assert_eq!(*fetched_days.lock().unwrap(), vec![D8, D9]);
    assert_eq!(out.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [7, 3]);
    assert_eq!(out[0].1.assessment.status, Status::Green);
    assert_eq!(out[1].1.assessment.status, Status::Error);

    let events = events.lock().unwrap();
    let finished: Vec<&WindowResult> = events
        .iter()
        .filter_map(|e| match e {
            JobEvent::Finished(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(finished.iter().map(|r| r.id).collect::<Vec<_>>(), [7, 3]);
    assert!(finished[0].has_archive);
    assert!(!finished[1].has_archive);
    // Results come after every progress update.
    let first_finished = events
        .iter()
        .position(|e| matches!(e, JobEvent::Finished(_)))
        .unwrap();
    assert!(
        events[first_finished..]
            .iter()
            .all(|e| matches!(e, JobEvent::Finished(_)))
    );
    let json = serde_json::to_value(&events[0]).unwrap();
    assert_eq!(json["event"], "progress");
    assert_eq!(json["stage"], "waiting");
}

// --- session -----------------------------------------------------------------

#[test]
fn the_session_skips_successful_rows_and_retries_the_rest() {
    let a = utc("2026-12-08 16:00", "2026-12-08 20:00");
    let days = [found(D8, Some("2026-12-08_prod_a4417d"))];
    let green = assemble(&n3731t(), &a, &days).unwrap();
    let red = assemble(&n3731t(), &a, &[found(D8, None)]).unwrap();
    assert_eq!(red.assessment.status, Status::Red);

    let mut s = Session::default();
    s.set_aircraft(n3731t());
    assert!(s.needs_run(1, &a));
    s.store(1, green);
    s.store(2, red);
    assert!(!s.needs_run(1, &a));
    assert!(s.needs_run(2, &a), "red rows are retried");

    // Re-validated later, same input: still done. Edited: runs again.
    let later = input("2026-12-08 16:00", "2026-12-08 20:00", "UTC")
        .window("2026-12-20T00:00:00Z".parse().unwrap())
        .unwrap();
    assert!(!s.needs_run(1, &later));
    let edited = utc("2026-12-08 16:00", "2026-12-08 21:00");
    assert!(s.needs_run(1, &edited));

    let t = now();
    assert_eq!(s.exports(&[2, 1], t).len(), 1);

    // Same aircraft keeps outcomes; another drops them.
    s.set_aircraft(n3731t());
    assert!(s.outcome(1).is_some());
    let mut other = n3731t();
    other.hex = "a00001".parse().unwrap();
    s.set_aircraft(other);
    assert!(s.outcome(1).is_none());
}
