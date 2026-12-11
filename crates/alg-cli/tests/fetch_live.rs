//! End-to-end check of `alg fetch` against the live adsb.lol archive (the P2
//! exit check). Ignored by default: run with
//! `cargo test -p alg-cli --test fetch_live -- --ignored`.
//!
//! Uses `$ALG_CACHE_DIR` if set (fast when the days are cached), else a fresh
//! temporary cache (~100 MB of range reads over two release days).

use std::io::Read;
use std::path::Path;
use std::process::Command;

use alg_core::cache::sha256_hex;
use serde_json::Value;

/// Entries of a zip written by alg (deflate, no zip64), CRC-checked.
fn read_zip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]) as usize;
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let eocd = bytes.len() - 22;
    assert_eq!(u32_at(eocd), 0x0605_4b50, "end of central directory");
    let mut cd = u32_at(eocd + 16) as usize;
    let mut out = Vec::new();
    for _ in 0..u16_at(eocd + 10) {
        assert_eq!(u32_at(cd), 0x0201_4b50);
        let crc = u32_at(cd + 16);
        let csize = u32_at(cd + 20) as usize;
        let name_len = u16_at(cd + 28);
        let local = u32_at(cd + 42) as usize;
        let name = String::from_utf8(bytes[cd + 46..cd + 46 + name_len].to_vec()).unwrap();
        let start = local + 30 + u16_at(local + 26) + u16_at(local + 28);
        let mut data = Vec::new();
        flate2::read::DeflateDecoder::new(&bytes[start..start + csize])
            .read_to_end(&mut data)
            .unwrap();
        let mut c = flate2::Crc::new();
        c.update(&data);
        assert_eq!(c.sum(), crc, "{name}");
        out.push((name, data));
        cd += 46 + name_len;
    }
    out
}

/// Checks every hash a window manifest (under `prefix`) records; returns it.
fn check_window(files: &[(String, Vec<u8>)], prefix: &str) -> Value {
    let get = |p: &str| -> &[u8] {
        &files
            .iter()
            .find(|(n, _)| n == p)
            .unwrap_or_else(|| panic!("{p} missing"))
            .1
    };
    let m: Value = serde_json::from_slice(get(&format!("{prefix}manifest.json"))).unwrap();
    for f in m["files"].as_array().unwrap() {
        let p = format!("{prefix}{}", f["path"].as_str().unwrap());
        assert_eq!(sha256_hex(get(&p)), f["sha256"], "{p}");
    }
    for s in m["sources"].as_array().unwrap() {
        let t = &s["trace"];
        if !t.is_null() {
            let p = format!("{prefix}{}", t["path"].as_str().unwrap());
            assert_eq!(sha256_hex(get(&p)), t["sha256"], "{p}");
        }
    }
    m
}

fn kinds(w: &Value) -> Vec<&str> {
    w["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["kind"].as_str().unwrap())
        .collect()
}

#[test]
#[ignore = "network: range-reads ~100 MB from GitHub unless $ALG_CACHE_DIR has the days"]
fn n3731t_on_2026_12_08() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = std::env::var_os("ALG_CACHE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| tmp.path().join("cache"));
    let out_dir = tmp.path().join("out");
    let out = Command::new(env!("CARGO_BIN_EXE_alg"))
        .arg("--cache-dir")
        .arg(&cache)
        .args(["fetch", "--reg", "N3731T", "--tz", "America/New_York"])
        // One leg (16:17–19:32 UTC) with margins.
        .args(["--from", "2026-12-08 11:00", "--to", "2026-12-08 15:00"])
        // Inside a flight: clipped at both ends.
        .args(["--from", "2026-12-08 08:00", "--to", "2026-12-08 10:00"])
        // 20:30 UTC to 03:00 UTC the next day: two UTC days.
        .args(["--from", "2026-12-08 15:30", "--to", "2026-12-08 22:00"])
        .arg("--out")
        .arg(&out_dir)
        .arg("--json")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let summary: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(summary["aircraft"]["hex"], "a4417d");
    assert_eq!(
        summary["days"],
        serde_json::json!(["2026-12-08", "2026-12-09"])
    );

    let w = summary["windows"].as_array().unwrap();
    assert_eq!(w.len(), 3);
    assert_eq!(w[0]["status"], "green");
    assert_eq!(w[0]["summary"], "1045 points, 1 leg, 177 min airborne");
    assert_eq!(w[1]["status"], "amber");
    assert_eq!(kinds(&w[1]), ["clipped_start", "clipped_end"]);
    // Lands 23:23 UTC; the next leg (from 00:46 UTC) is still airborne at 03:00.
    assert_eq!(w[2]["status"], "amber");
    assert_eq!(kinds(&w[2]), ["clipped_end"]);

    // The raw trace for 2026-12-08 is the published one (fixtures/traces).
    const B738_SHA: &str = "170a8d2d";
    for (i, row) in w.iter().enumerate() {
        let path = row["archive"].as_str().unwrap();
        let files = read_zip(&std::fs::read(path).unwrap());
        let m = check_window(&files, "");
        assert_eq!(m["status"], row["status"]);
        let sources = m["sources"].as_array().unwrap();
        let days: Vec<&str> = sources.iter().map(|s| s["day"].as_str().unwrap()).collect();
        if i == 2 {
            assert_eq!(days, ["2026-12-08", "2026-12-09"]);
            assert_eq!(m["legs"].as_array().unwrap().len(), 2);
        } else {
            assert_eq!(days, ["2026-12-08"]);
        }
        assert!(
            sources[0]["trace"]["sha256"]
                .as_str()
                .unwrap()
                .starts_with(B738_SHA)
        );
    }

    let combined = summary["combined"].as_str().unwrap();
    assert!(Path::new(combined).ends_with("N3731T_20261208T1300Z_20261209T0300Z_combined.zip"));
    let files = read_zip(&std::fs::read(combined).unwrap());
    let top: Value = serde_json::from_slice(&files[0].1).unwrap();
    assert_eq!(files[0].0, "manifest.json");
    for (i, entry) in top["windows"].as_array().unwrap().iter().enumerate() {
        let folder = entry["folder"].as_str().unwrap();
        assert_eq!(folder, format!("window-{:02}", i + 1));
        let m = check_window(&files, &format!("{folder}/"));
        assert_eq!(m["status"], entry["status"]);
        let raw = &files
            .iter()
            .find(|(n, _)| *n == format!("{folder}/manifest.json"))
            .unwrap()
            .1;
        assert_eq!(sha256_hex(raw), entry["manifest_sha256"]);
    }
}
