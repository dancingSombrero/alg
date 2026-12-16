use super::*;
use crate::aircraft::ResolvedBy;
use crate::analysis::Warning;
use crate::retrieval::{Release, TraceOutcome};
use jiff::civil::date;
use std::path::PathBuf;

const NOW: &str = "2026-12-10T12:00:00Z";
const B738: &str = "2026-12-08_prod_a4417d";

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../fixtures/traces/{name}.json.gz"))
}

fn n3731t(reg: &str) -> Resolution {
    Resolution {
        hex: "a4417d".parse().unwrap(),
        by: ResolvedBy::NNumber,
        registration_input: Some(reg.into()),
        record: None,
    }
}

fn release(day: Date, source: Source) -> Release {
    Release {
        tag: format!("v{}-planes-readsb-{source}-0", day.strftime("%Y.%m.%d")),
        day,
        source,
        n: 0,
        repo_year: day.year(),
        approx_bytes: 0,
    }
}

/// A retrieval result for `day` from `source`: the fixture `name`, or absent.
fn fetch(day: Date, source: Source, name: Option<&str>) -> TraceFetch {
    let outcome = match name {
        Some(n) => {
            let path = fixture_path(n);
            let bytes = std::fs::metadata(&path).unwrap().len();
            TraceOutcome::Found {
                path,
                sha256: String::new(),
                bytes,
            }
        }
        None => TraceOutcome::Absent,
    };
    TraceFetch {
        release: release(day, source),
        asset_urls: vec![format!("https://example.invalid/{source}.tar.aa")],
        outcome,
        fallback_used: false,
        requests: 0,
        bytes: 0,
    }
}

fn ok(day: Date, fetches: Vec<TraceFetch>) -> DayFetch {
    DayFetch {
        day,
        result: Ok(fetches),
        unpublished: false,
        detail: None,
    }
}

fn utc_window(from: &str, to: &str) -> Window {
    Window::parse(from, to, "UTC", None, NOW.parse().unwrap()).unwrap()
}

const D8: Date = date(2026, 12, 8);
const D7: Date = date(2026, 12, 7);

#[test]
fn one_day_one_leg_is_green_and_exportable() {
    let days = [ok(D8, vec![fetch(D8, Source::Prod, Some(B738))])];
    let w = utc_window("2026-12-08 16:00", "2026-12-08 20:00");
    let o = assemble(&n3731t("N3731T"), &w, &days).unwrap();
    assert_eq!(o.assessment.status, Status::Green, "{:?}", o.assessment);
    let a = o.analysis.as_ref().unwrap();
    assert_eq!((a.legs.len(), a.points.len()), (1, 1045));
    assert_eq!(o.sources.len(), 1);
    assert!(o.sources[0].raw.is_some());
    let aircraft = n3731t("N3731T");
    let e = o.export(&aircraft, NOW.parse().unwrap()).unwrap();
    let files = crate::export::window_files(&e).unwrap();
    assert_eq!(files[0].path, "manifest.json");
    assert!(
        files
            .iter()
            .any(|f| f.path.starts_with("raw/v2026.12.08-planes-readsb-prod-0/"))
    );
}

#[test]
fn a_failed_day_is_an_error_for_the_windows_covering_it() {
    let days = [
        DayFetch {
            day: D7,
            result: Err("2026-12-07: HTTP 503 from https://example.invalid".into()),
            unpublished: false,
            detail: None,
        },
        ok(D8, vec![fetch(D8, Source::Prod, Some(B738))]),
    ];
    let aircraft = n3731t("N3731T");
    let across = utc_window("2026-12-07 23:00", "2026-12-08 02:00");
    let o = assemble(&aircraft, &across, &days).unwrap();
    assert_eq!(o.assessment.status, Status::Error);
    assert!(
        o.assessment.summary.starts_with("2026-12-07: HTTP 503"),
        "{}",
        o.assessment.summary
    );
    assert!(o.analysis.is_none() && !o.has_archive());
    assert!(o.export(&aircraft, NOW.parse().unwrap()).is_none());

    // A window on the good day alone is unaffected.
    let inside = utc_window("2026-12-08 16:00", "2026-12-08 20:00");
    assert_eq!(
        assemble(&aircraft, &inside, &days)
            .unwrap()
            .assessment
            .status,
        Status::Green
    );

    // A day missing from the results is an error too.
    let o = assemble(&aircraft, &across, &days[1..]).unwrap();
    assert_eq!(o.assessment.summary, "2026-12-07: not retrieved");
}

#[test]
fn absent_traces_are_red_and_partial_days_still_count() {
    let aircraft = n3731t("N3731T");
    let days = [
        ok(D7, vec![fetch(D7, Source::Prod, None)]),
        ok(D8, vec![fetch(D8, Source::Prod, Some(B738))]),
    ];
    // The aircraft was not seen on the 7th: that window is red, with no archive.
    let o = assemble(
        &aircraft,
        &utc_window("2026-12-07 10:00", "2026-12-07 12:00"),
        &days,
    )
    .unwrap();
    assert_eq!(o.assessment.status, Status::Red);
    assert!(o.analysis.is_none() && !o.has_archive());

    // Across midnight, the 8th's points are used; the absent day is listed as a
    // source without a trace.
    let o = assemble(
        &aircraft,
        &utc_window("2026-12-07 22:00", "2026-12-08 13:00"),
        &days,
    )
    .unwrap();
    assert!(o.has_archive(), "{:?}", o.assessment);
    assert_eq!(o.sources.len(), 2);
    assert!(o.sources[0].raw.is_none() && o.sources[1].raw.is_some());
    let e = o.export(&aircraft, NOW.parse().unwrap()).unwrap();
    crate::export::window_files(&e).unwrap();
}

#[test]
fn merge_mode_dedups_and_compares_sources() {
    let aircraft = n3731t("N3731T");
    let days = [ok(
        D8,
        vec![
            fetch(D8, Source::Prod, Some(B738)),
            fetch(D8, Source::Staging, Some(B738)),
        ],
    )];
    let w = utc_window("2026-12-08 16:00", "2026-12-08 20:00");
    let o = assemble(&aircraft, &w, &days).unwrap();
    // Identical sources: every point once, no disagreement.
    assert_eq!(o.analysis.as_ref().unwrap().points.len(), 1045);
    assert_eq!(o.assessment.status, Status::Green, "{:?}", o.assessment);

    // Staging without the trace: it covers nothing of the window.
    let days = [ok(
        D8,
        vec![
            fetch(D8, Source::Prod, Some(B738)),
            fetch(D8, Source::Staging, None),
        ],
    )];
    let o = assemble(&aircraft, &w, &days).unwrap();
    // Only prod has a trace, so there is nothing to compare.
    assert_eq!(o.assessment.status, Status::Green);

    // Staging has a different aircraft's trace for the same day: they disagree.
    let days = [ok(
        D8,
        vec![
            fetch(D8, Source::Prod, Some(B738)),
            fetch(D8, Source::Staging, Some("2026-12-08_prod_a2a07d")),
        ],
    )];
    let o = assemble(&aircraft, &w, &days).unwrap();
    assert!(
        o.assessment
            .warnings
            .iter()
            .any(|w| matches!(w, Warning::SourcesDisagree { .. })),
        "{:?}",
        o.assessment
    );
}

#[test]
fn fallback_and_registration_warnings() {
    let mut f = fetch(D8, Source::Prod, Some(B738));
    f.fallback_used = true;
    let days = [ok(D8, vec![f])];
    let w = utc_window("2026-12-08 16:00", "2026-12-08 20:00");
    let o = assemble(&n3731t("N999ZZ"), &w, &days).unwrap();
    assert_eq!(o.assessment.status, Status::Amber);
    let kinds: Vec<_> = o.assessment.warnings.iter().collect();
    assert!(
        matches!(kinds[0], Warning::RegistrationMismatch { .. }),
        "{kinds:?}"
    );
    assert_eq!(kinds[1], &Warning::FallbackUsed { days: vec![D8] });
}

#[test]
fn an_unreleased_day_in_a_recent_window_is_no_data_not_a_failure() {
    let unreleased = |day: Date| DayFetch {
        day,
        result: Err(format!(
            "no release for {day}: none matches best; listed: none"
        )),
        unpublished: true,
        detail: None,
    };
    let aircraft = n3731t("N3731T");
    // Ends 4 h before NOW: may not be published yet.
    let recent = utc_window("2026-12-10 04:00", "2026-12-10 08:00");
    assert!(recent.warnings.contains(&WindowWarning::MayNotBePublished));
    let o = assemble(&aircraft, &recent, &[unreleased(date(2026, 12, 10))]).unwrap();
    assert_eq!(o.assessment.status, Status::Red);
    assert_eq!(o.assessment.summary, NOT_PUBLISHED);
    assert!(!o.has_archive());

    // An older day without a release is still a failure.
    let old = utc_window("2026-12-08 04:00", "2026-12-08 08:00");
    let o = assemble(&aircraft, &old, &[unreleased(D8)]).unwrap();
    assert_eq!(o.assessment.status, Status::Error);

    // So is a recent day that failed for another reason.
    let failed = DayFetch {
        unpublished: false,
        ..unreleased(date(2026, 12, 10))
    };
    let o = assemble(&aircraft, &recent, &[failed]).unwrap();
    assert_eq!(o.assessment.status, Status::Error);
}
