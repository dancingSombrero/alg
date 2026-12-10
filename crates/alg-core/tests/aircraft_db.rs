//! Aircraft DB tests against the slice rebuilt into the cache (see fixtures/README.md).
//! The slice is not committed, so these tests skip, with a message, when it is absent.

use std::path::PathBuf;

use alg_core::aircraft::{
    AircraftDb, RegistrationCheck, RegistrationSource, ResolvedBy, n_number_to_hex, resolve,
    resolve_registration,
};
use alg_core::trace::Trace;

const BUILD: &str = "cargo run -p alg-cli -- --cache-dir .cache dev aircraft-db-slice";

/// The slice from `$ALG_CACHE_DIR`, else the repository's `.cache/`, else the OS cache.
fn slice() -> Option<AircraftDb> {
    let repo_cache = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.cache");
    let roots = [
        std::env::var_os(alg_core::cache::ENV_VAR)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        Some(repo_cache),
        alg_core::cache::resolve_root(None).ok(),
    ];
    for root in roots.into_iter().flatten() {
        let path = root.join("fixtures").join("aircraft-db-slice.csv");
        if path.is_file() {
            return Some(
                AircraftDb::load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
            );
        }
    }
    eprintln!("SKIPPED: aircraft DB slice not built; build it with `{BUILD}`");
    None
}

fn trace(name: &str) -> Trace {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/traces")
        .join(name);
    Trace::from_bytes(&std::fs::read(&path).unwrap()).unwrap()
}

#[test]
fn slice_loads_without_privacy_flagged_rows() {
    let Some(db) = slice() else { return };
    assert!(db.len() >= 30, "{db:?}");
    assert_eq!(db.skipped(), 0);
    for hex in ["a4417d", "a2a07d", "408027", "c060b4"] {
        let r = db.get(hex.parse().unwrap()).expect(hex);
        assert!(!r.flags.pia && !r.flags.ladd, "{r:?}");
    }
}

#[test]
fn n_number_algorithm_agrees_with_the_db() {
    let Some(db) = slice() else { return };
    let mut checked = 0;
    for hex in [
        "a001ce", "a060c7", "a0c200", "a18304", "a1e112", "a27910", "a2a07d", "a32540", "a3bc7c",
        "a4417d", "a46de4", "a50029", "a65ecb", "a70aac", "a7d61b", "a88f2c", "a95fc4", "aa06c9",
        "aac694", "ab6de4", "ac371d", "acdee3", "adb5c4",
    ] {
        let Some(r) = db.get(hex.parse().unwrap()) else {
            continue; // rows can drop out of the daily DB
        };
        let reg = r.registration.expect(hex);
        assert_eq!(n_number_to_hex(&reg), Some(r.hex), "{reg}");
        assert!(r.hex.is_us_civil());
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} US rows found");
}

#[test]
fn registrations_resolve_through_the_db() {
    let Some(db) = slice() else { return };
    let cases = [
        ("G-TUKT", "408027", Some("B738")),
        ("c-gkqd", "c060b4", Some("DH8D")),
        ("VHLZG", "7c3b3a", Some("R44")),
    ];
    for (reg, hex, type_code) in cases {
        let r = resolve(reg, Some(&db)).unwrap_or_else(|e| panic!("{reg}: {e}"));
        assert_eq!(r.hex.to_string(), hex);
        assert_eq!(r.by, ResolvedBy::Database);
        assert_eq!(r.record.unwrap().type_code.as_deref(), type_code);
    }
    // N-numbers bypass the DB but still pick up its row.
    let r = resolve_registration("N269AS", Some(&db)).unwrap();
    assert_eq!(r.by, ResolvedBy::NNumber);
    let rec = r.record.unwrap();
    assert_eq!(rec.type_code.as_deref(), Some("DV20"));
    assert_eq!(rec.description, None);
}

#[test]
fn fixture_traces_match_their_registrations() {
    let Some(db) = slice() else { return };
    for (file, input) in [
        ("2026-12-08_prod_a4417d.json.gz", "N3731T"),
        ("2023-09-15_prod_a4417d.json.gz", "N3731T"),
        ("2026-12-08_prod_a2a07d.json.gz", "n269as"),
    ] {
        let t = trace(file);
        let by_reg = resolve(input, Some(&db)).unwrap();
        assert_eq!(by_reg.hex.to_string(), t.icao);
        assert_eq!(by_reg.check_trace(&t), RegistrationCheck::Match, "{file}");
        // A hex input is checked against the DB's registration instead.
        let by_hex = resolve(&t.icao, Some(&db)).unwrap();
        assert_eq!(by_hex.check_trace(&t), RegistrationCheck::Match, "{file}");
    }
}

#[test]
fn mismatch_is_flagged() {
    // Needs no DB: a re-assigned address is simulated by pairing an input
    // registration with another aircraft's trace.
    let t = trace("2026-12-08_prod_a4417d.json.gz");
    let mut r = resolve("N269AS", None).unwrap();
    r.hex = t.icao.parse().unwrap();
    let check = r.check_trace(&t);
    assert_eq!(
        check,
        RegistrationCheck::Mismatch {
            expected: "N269AS".into(),
            found: "N3731T".into(),
            source: RegistrationSource::Input,
        }
    );
    assert!(check.warning().is_some());
}
