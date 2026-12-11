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
