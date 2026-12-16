//! `alg cache` on a temporary cache (no network).

use std::path::Path;
use std::process::{Command, Output};

fn alg(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_alg"))
        .arg("--cache-dir")
        .arg(root)
        .arg("cache")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn info_clear_and_prune() {
    let root = std::env::temp_dir().join(format!("alg-cache-test-{}", std::process::id()));
    for day in ["2023-05-01", "2024-07-01", "2026-12-08"] {
        let d = root.join("traces").join(day).join("v1");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a4417d.json.gz"), [0; 1000]).unwrap();
    }
    let days = || {
        let out = alg(&root, &["info", "--json"]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        v["days"].as_array().unwrap().len()
    };
    assert_eq!(days(), 3);

    // Without a terminal it needs --yes, and says what it would remove.
    let range = ["clear", "--from", "2023-01-01", "--to", "2024-12-31"];
    let out = alg(&root, &range);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(err.contains("2 days") && err.contains("--yes"), "{err}");
    assert_eq!(days(), 3);

    let out = alg(&root, &[&range[..], &["--yes"]].concat());
    assert!(out.status.success());
    assert_eq!(days(), 1);
    assert!(alg(&root, &["prune", "--max-size", "1GB"]).status.success());
    assert_eq!(days(), 1);
    assert!(alg(&root, &["prune", "--max-size", "0"]).status.success());
    assert_eq!(days(), 0);
    assert!(!alg(&root, &["prune"]).status.success());
    std::fs::remove_dir_all(&root).unwrap();
}
