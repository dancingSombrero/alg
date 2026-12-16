//! The on-disk cache shared by the CLI and the app. See DESIGN.md, "Cache".
//!
//! ```text
//! <root>/
//!   CACHEDIR.TAG
//!   cache.json                              {"layout": 1}
//!   db/aircraft.csv.gz, db/aircraft.json
//!   releases/globe_history_<year>.md, .json
//!   index/<YYYY-MM-DD>/<release-tag>.json, .used (when the day was last used)
//!   traces/<YYYY-MM-DD>/<release-tag>/<icao>.json.gz
//!   fixtures/                               development-only, rebuilt from recipes
//! ```

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

mod ops;

pub use ops::{ClearScope, DayUsage, Removed, Retention, Usage};

/// The cache layout this code reads and writes.
pub const LAYOUT_VERSION: u32 = 1;
/// Environment variable that overrides the default cache location.
pub const ENV_VAR: &str = "ALG_CACHE_DIR";

const TAG_FILE: &str = "CACHEDIR.TAG";
const TAG_CONTENT: &str = "Signature: 8a477f597d28d172789f06886806bc55\n\
# This file is a cache directory tag created by alg (ADS-B Log Generator).\n\
# For information about cache directory tags see https://bford.info/cachedir/\n";

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    layout: u32,
}

/// An opened cache directory.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

/// Picks the cache root: an explicit path, else `ALG_CACHE_DIR`, else the OS cache directory.
pub fn resolve_root(explicit: Option<&Path>) -> Result<PathBuf> {
    resolve_root_from(explicit, std::env::var_os(ENV_VAR), dirs::cache_dir())
}

fn resolve_root_from(
    explicit: Option<&Path>,
    env: Option<OsString>,
    os_cache: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    if let Some(p) = env.filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    os_cache
        .map(|d| d.join("alg"))
        .ok_or_else(|| Error::Cache(format!("no OS cache directory; set {ENV_VAR}")))
}

impl Cache {
    /// Opens (creating if needed) the cache at `root`. Refuses a layout it does not know.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let marker = root.join("cache.json");
        match fs::read(&marker) {
            Ok(bytes) => {
                let m: Marker = serde_json::from_slice(&bytes).map_err(|e| {
                    Error::Cache(format!(
                        "{}: unreadable cache marker: {e}",
                        marker.display()
                    ))
                })?;
                if m.layout != LAYOUT_VERSION {
                    return Err(Error::Cache(format!(
                        "{}: cache layout {} is not supported (expected {LAYOUT_VERSION})",
                        root.display(),
                        m.layout
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let m = serde_json::to_vec(&Marker {
                    layout: LAYOUT_VERSION,
                })?;
                write_atomic(&marker, &m)?;
            }
            Err(e) => return Err(e.into()),
        }
        let tag = root.join(TAG_FILE);
        if !tag.exists() {
            write_atomic(&tag, TAG_CONTENT.as_bytes())?;
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The downloaded aircraft database.
    pub fn aircraft_db(&self) -> PathBuf {
        self.root.join("db").join("aircraft.csv.gz")
    }

    /// Provenance of the aircraft database (URL, fetch time, hash).
    pub fn aircraft_db_meta(&self) -> PathBuf {
        self.root.join("db").join("aircraft.json")
    }

    /// A cached `RELEASES.md` of `adsblol/globe_history_<year>`.
    pub fn releases_list(&self, year: i16) -> PathBuf {
        self.root
            .join("releases")
            .join(format!("globe_history_{year}.md"))
    }

    /// Provenance of [`Self::releases_list`] (URL, fetch time, ETag).
    pub fn releases_list_meta(&self, year: i16) -> PathBuf {
        self.root
            .join("releases")
            .join(format!("globe_history_{year}.json"))
    }

    /// Per-day bucket index for one release.
    pub fn index(&self, day: &str, release_tag: &str) -> Result<PathBuf> {
        check_day(day)?;
        check_component(release_tag)?;
        Ok(self
            .root
            .join("index")
            .join(day)
            .join(format!("{release_tag}.json")))
    }

    /// An extracted trace member, byte-for-byte as published.
    pub fn trace(&self, day: &str, release_tag: &str, icao: &str) -> Result<PathBuf> {
        check_day(day)?;
        check_component(release_tag)?;
        check_component(icao)?;
        Ok(self
            .root
            .join("traces")
            .join(day)
            .join(release_tag)
            .join(format!("{}.json.gz", icao.to_ascii_lowercase())))
    }

    /// Development-only data rebuilt from a committed recipe.
    pub fn fixture(&self, name: &str) -> Result<PathBuf> {
        check_component(name)?;
        Ok(self.root.join("fixtures").join(name))
    }
}

/// Writes `bytes` to `path` via a temporary file in the same directory and a rename,
/// so readers never see a partial file. Creates parent directories.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| Error::Cache(format!("{}: no parent directory", path.display())))?;
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// Lower-case hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn check_day(day: &str) -> Result<()> {
    let b = day.as_bytes();
    let ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(Error::Cache(format!(
            "bad day {day:?}, expected YYYY-MM-DD"
        )))
    }
}

/// A single path component: no separators, no `..`, only `[A-Za-z0-9._~-]`.
fn check_component(s: &str) -> Result<()> {
    let ok = !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'));
    if ok {
        Ok(())
    } else {
        Err(Error::Cache(format!("bad cache key component {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_precedence() {
        let os = Some(PathBuf::from("/os-cache"));
        let env = Some(OsString::from("/env-cache"));
        let explicit = Path::new("/explicit");
        assert_eq!(
            resolve_root_from(Some(explicit), env.clone(), os.clone()).unwrap(),
            PathBuf::from("/explicit")
        );
        assert_eq!(
            resolve_root_from(None, env, os.clone()).unwrap(),
            PathBuf::from("/env-cache")
        );
        assert_eq!(
            resolve_root_from(None, Some(OsString::new()), os).unwrap(),
            PathBuf::from("/os-cache").join("alg")
        );
        assert!(resolve_root_from(None, None, None).is_err());
    }

    #[test]
    fn open_creates_marker_and_tag_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("c");
        Cache::open(&root).unwrap();
        assert!(root.join("CACHEDIR.TAG").is_file());
        let marker = fs::read_to_string(root.join("cache.json")).unwrap();
        assert_eq!(marker, r#"{"layout":1}"#);
        Cache::open(&root).unwrap();
    }

    #[test]
    fn open_refuses_unknown_layout() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("cache.json"), r#"{"layout":99}"#).unwrap();
        let err = Cache::open(dir.path()).unwrap_err().to_string();
        assert!(err.contains("layout 99"), "{err}");
    }

    #[test]
    fn layout_paths() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cache::open(dir.path()).unwrap();
        let tag = "v2026.12.08-planes-readsb-prod-0";
        assert_eq!(
            c.index("2026-12-08", tag).unwrap(),
            dir.path()
                .join("index")
                .join("2026-12-08")
                .join(format!("{tag}.json"))
        );
        assert_eq!(
            c.trace("2026-12-08", tag, "A4417D").unwrap(),
            dir.path()
                .join("traces")
                .join("2026-12-08")
                .join(tag)
                .join("a4417d.json.gz")
        );
        assert_eq!(
            c.aircraft_db(),
            dir.path().join("db").join("aircraft.csv.gz")
        );
        // Non-ICAO addresses keep their "~" prefix.
        assert!(c.trace("2026-12-08", tag, "~2b747d").is_ok());
    }

    #[test]
    fn rejects_path_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cache::open(dir.path()).unwrap();
        assert!(c.index("2026-12-8", "v1").is_err());
        assert!(c.index("../../etc", "v1").is_err());
        assert!(c.index("2026-12-08", "..").is_err());
        assert!(c.trace("2026-12-08", "v1", "a/b").is_err());
        assert!(c.fixture("..\\x").is_err());
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a").join("b.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        let entries: Vec<_> = fs::read_dir(p.parent().unwrap()).unwrap().collect();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn sha256_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
