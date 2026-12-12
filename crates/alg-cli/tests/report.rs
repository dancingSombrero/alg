//! `alg report` over the checked-in fixtures (no network).

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../fixtures/traces/{name}.json.gz"))
}

fn alg(args: &[&str], traces: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_alg"));
    cmd.arg("report");
    for t in traces {
        cmd.arg(fixture(t));
    }
    cmd.args(args).output().unwrap()
}

#[test]
fn combined_report_from_fixtures() {
    let out = alg(
        &[
            "--tz",
            "UTC",
            "--generated-at",
            "2026-12-10T19:30:00Z",
            "--from",
            "2026-12-08 16:00",
            "--to",
            "2026-12-08 20:00",
            "--from",
            "2026-12-01 13:30",
            "--to",
            "2026-12-02 00:00",
        ],
        &["2026-12-08_prod_a4417d", "2026-12-01_prod_a4417d"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["format"], "alg-report/1");
    assert_eq!(v["kind"], "combined");
    assert_eq!(v["generated_at"], "2026-12-10T19:30:00Z");
    assert_eq!(v["windows"].as_array().unwrap().len(), 2);
    assert_eq!(
        v["windows"][1]["sources"][0]["release"],
        "v2026.12.01-planes-readsb-prod-0"
    );
}

#[test]
fn single_report_and_errors() {
    let out = alg(
        &[
            "--tz",
            "America/New_York",
            "--from",
            "2026-12-08 11:00",
            "--to",
            "2026-12-08 15:00",
        ],
        &["2026-12-08_prod_a4417d"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["kind"], "single");
    assert_eq!(
        v["windows"][0]["period_local"],
        "2026-12-08 11:00 EST – 15:00 EST"
    );

    // A day without a trace file: no window has data.
    let out = alg(
        &[
            "--tz",
            "UTC",
            "--from",
            "2026-12-09 11:00",
            "--to",
            "2026-12-09 15:00",
        ],
        &["2026-12-08_prod_a4417d"],
    );
    assert!(!out.status.success());
    // A tag for the wrong day.
    let out = alg(
        &[
            "--tz",
            "UTC",
            "--from",
            "2026-12-08 11:00",
            "--to",
            "2026-12-08 15:00",
            "--tag",
            "v2026.12.09-planes-readsb-prod-0",
        ],
        &["2026-12-08_prod_a4417d"],
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("is for 2026-12-09"));
}

fn temp_csv(name: &str, text: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("alg-test-{}-{name}.csv", std::process::id()));
    std::fs::write(&p, text).unwrap();
    p
}

#[test]
fn windows_from_csv() {
    // The windows of `combined_report_from_fixtures`, in EST.
    let csv = temp_csv(
        "ok",
        "Start Date,Start Time,Start TZ,End Date,End Time,End TZ\r\n\
         12/8/2026,11:00:00,EST,12/8/2026,15:00:00,EST\r\n\
         12/1/2026,08:30:00,EST,12/1/2026,19:00:00,EST\r\n",
    );
    let out = alg(
        &[
            "--windows-csv",
            csv.to_str().unwrap(),
            "--generated-at",
            "2026-12-10T19:30:00Z",
        ],
        &["2026-12-08_prod_a4417d", "2026-12-01_prod_a4417d"],
    );
    std::fs::remove_file(&csv).ok();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["kind"], "combined");
    assert_eq!(
        v["windows"][0]["period_utc"],
        "2026-12-08 16:00 – 20:00 UTC"
    );
    assert_eq!(v["windows"][0]["start"]["zone"], "America/New_York");

    // A bad line fails the run and names the line.
    let bad = temp_csv(
        "bad",
        "12/8/2026,11:00,EST,12/8/2026,15:00,EST\n7/15/2026,08:00,EST,7/15/2026,12:00,EST\n",
    );
    let out = alg(
        &["--windows-csv", bad.to_str().unwrap()],
        &["2026-12-08_prod_a4417d"],
    );
    std::fs::remove_file(&bad).ok();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("line 2: start: EST is not in effect"), "{err}");
}
