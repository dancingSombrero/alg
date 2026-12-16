//! Cache usage, clearing and retention. See DESIGN.md, "Cache management".
//!
//! Only what alg itself writes is ever removed: the aircraft DB's two files,
//! `releases/globe_history_*`, and day-named directories under `index/` and
//! `traces/`. So a cache folder that also holds other files is safe to clear.
//! `fixtures/`, `cache.json` and `CACHEDIR.TAG` always stay.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{Cache, write_atomic};
use crate::Result;

/// Per-day file under `index/<day>/` holding when the day was last used (Unix
/// seconds).
const USED_FILE: &str = ".used";

/// One UTC day's data (index and traces).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayUsage {
    pub day: Date,
    pub bytes: u64,
    pub last_used: Timestamp,
}

/// What the cache holds, in bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub root: PathBuf,
    /// Everything below, `fixtures` included.
    pub total: u64,
    pub aircraft_db: u64,
    pub releases: u64,
    pub index: u64,
    pub traces: u64,
    /// Development data; never cleared.
    pub fixtures: u64,
    /// By day, oldest first.
    pub days: Vec<DayUsage>,
    /// Free space on the cache's volume, if it can be told.
    pub free: Option<u64>,
}

/// What to clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClearScope {
    /// Everything alg can fetch again (not `fixtures/`).
    All,
    /// The data of these UTC days, both ends included.
    Days { from: Date, to: Date },
}

/// Optional limits; `None` means no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    /// Drop the least recently used days until the cache (without
    /// `fixtures/`) is at most this big.
    pub max_bytes: Option<u64>,
    /// Drop days not used for this many days.
    pub max_age_days: Option<u32>,
}

/// What was removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Removed {
    pub days: usize,
    pub bytes: u64,
    /// What could not be removed, and why.
    pub failed: Vec<String>,
}

/// Total size of the regular files under `path` (links are not followed).
fn size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    fs::read_dir(path).map_or(0, |entries| {
        entries.flatten().map(|e| size(&e.path())).sum()
    })
}

/// The day-named directories directly under `dir`.
fn day_dirs(dir: &Path) -> Vec<(Date, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            super::check_day(name).ok()?;
            Some((name.parse().ok()?, e.path()))
        })
        .collect()
}

impl Cache {
    fn index_root(&self) -> PathBuf {
        self.root.join("index")
    }

    fn traces_root(&self) -> PathBuf {
        self.root.join("traces")
    }

    /// Records that `day`'s data was used now, for [`Self::prune`].
    pub fn mark_used(&self, day: Date) -> Result<()> {
        self.mark_used_at(day, Timestamp::now())
    }

    pub(crate) fn mark_used_at(&self, day: Date, at: Timestamp) -> Result<()> {
        let path = self.index_root().join(day.to_string()).join(USED_FILE);
        write_atomic(&path, at.as_second().to_string().as_bytes())
    }

    /// When `day` was last used: its marker, else (a cache from before the
    /// marker) the newest change of its directories.
    fn last_used(&self, day: Date) -> Timestamp {
        let name = day.to_string();
        let index = self.index_root().join(&name);
        if let Some(t) = fs::read_to_string(index.join(USED_FILE))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .and_then(|s| Timestamp::from_second(s).ok())
        {
            return t;
        }
        [index, self.traces_root().join(&name)]
            .iter()
            .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .filter_map(|t| Timestamp::try_from(t).ok())
            .max()
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// The files of the aircraft DB and the release lists.
    fn shared_files(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let db = vec![self.aircraft_db(), self.aircraft_db_meta()];
        let releases = fs::read_dir(self.root.join("releases"))
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .starts_with("globe_history_")
                    })
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();
        (db, releases)
    }

    /// Measures the cache.
    pub fn usage(&self) -> Usage {
        let mut days: BTreeMap<Date, u64> = BTreeMap::new();
        let mut sum = |root: &Path| -> u64 {
            let mut total = 0;
            for (day, path) in day_dirs(root) {
                let n = size(&path);
                *days.entry(day).or_default() += n;
                total += n;
            }
            total
        };
        let index = sum(&self.index_root());
        let traces = sum(&self.traces_root());
        let (db, releases) = self.shared_files();
        let aircraft_db: u64 = db.iter().map(|p| size(p)).sum();
        let releases: u64 = releases.iter().map(|p| size(p)).sum();
        let fixtures = size(&self.root.join("fixtures"));
        Usage {
            root: self.root.clone(),
            total: aircraft_db + releases + index + traces + fixtures,
            aircraft_db,
            releases,
            index,
            traces,
            fixtures,
            days: days
                .into_iter()
                .map(|(day, bytes)| DayUsage {
                    day,
                    bytes,
                    last_used: self.last_used(day),
                })
                .collect(),
            free: fs4::available_space(&self.root).ok(),
        }
    }

    fn remove_day(&self, d: &DayUsage, out: &mut Removed) {
        let name = d.day.to_string();
        let mut ok = true;
        // Traces first: if that fails, the day still shows as used.
        for dir in [
            self.traces_root().join(&name),
            self.index_root().join(&name),
        ] {
            match fs::remove_dir_all(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    ok = false;
                    out.failed.push(format!("{}: {e}", dir.display()));
                }
            }
        }
        if ok {
            out.days += 1;
            out.bytes += d.bytes;
        }
    }

    /// Clears `scope`. Must not run while a retrieval uses the cache.
    pub fn clear(&self, scope: ClearScope) -> Removed {
        let mut out = Removed::default();
        for d in &self.usage().days {
            let hit = match scope {
                ClearScope::All => true,
                ClearScope::Days { from, to } => (from..=to).contains(&d.day),
            };
            if hit {
                self.remove_day(d, &mut out);
            }
        }
        if scope == ClearScope::All {
            let (db, releases) = self.shared_files();
            for path in db.iter().chain(&releases) {
                let n = size(path);
                match fs::remove_file(path) {
                    Ok(()) => out.bytes += n,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => out.failed.push(format!("{}: {e}", path.display())),
                }
            }
        }
        out
    }

    /// Applies `retention` as of `now`: first the age limit, then the size cap,
    /// least recently used day first. The aircraft DB and the release lists
    /// count towards the size but are never removed.
    pub fn prune(&self, retention: Retention, now: Timestamp) -> Removed {
        let mut out = Removed::default();
        if retention == Retention::default() {
            return out;
        }
        let usage = self.usage();
        let mut days = usage.days;
        days.sort_by_key(|d| (d.last_used, d.day));
        let mut left = usage.total - usage.fixtures;
        for d in &days {
            let idle = now.as_second() - d.last_used.as_second();
            let old = retention
                .max_age_days
                .is_some_and(|n| idle > i64::from(n) * 86_400);
            let over = retention.max_bytes.is_some_and(|max| left > max);
            if old || over {
                self.remove_day(d, &mut out);
                left = left.saturating_sub(d.bytes);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const NOW: i64 = 1_797_000_000;

    fn at(days_ago: i64) -> Timestamp {
        Timestamp::from_second(NOW - days_ago * 86_400).unwrap()
    }

    /// Three days of 1,000-byte traces, used 1, 100 and 10 days ago, the DB, a
    /// release list, a fixture and files that are not alg's.
    fn cache() -> (tempfile::TempDir, Cache) {
        let dir = tempfile::tempdir().unwrap();
        let c = Cache::open(dir.path()).unwrap();
        for (day, ago) in [("2023-05-01", 1), ("2024-07-01", 100), ("2026-12-08", 10)] {
            let t = c.trace(day, "v1", "a4417d").unwrap();
            write_atomic(&t, &[0; 1000]).unwrap();
            c.mark_used_at(day.parse().unwrap(), at(ago)).unwrap();
        }
        write_atomic(&c.aircraft_db(), &[0; 500]).unwrap();
        write_atomic(&c.releases_list(2026), &[0; 50]).unwrap();
        write_atomic(&c.fixture("x.csv").unwrap(), &[0; 7]).unwrap();
        for other in [
            "db/mine.txt",
            "releases/notes.md",
            "traces/keep/a.txt",
            "mine.txt",
        ] {
            write_atomic(&dir.path().join(other), b"mine").unwrap();
        }
        (dir, c)
    }

    fn days(c: &Cache) -> Vec<String> {
        c.usage().days.iter().map(|d| d.day.to_string()).collect()
    }

    fn others_survive(dir: &Path) {
        for f in [
            "db/mine.txt",
            "releases/notes.md",
            "traces/keep/a.txt",
            "mine.txt",
            "fixtures/x.csv",
            "cache.json",
            "CACHEDIR.TAG",
        ] {
            assert!(dir.join(f).is_file(), "{f}");
        }
    }

    #[test]
    fn usage_by_area_and_day() {
        let (_dir, c) = cache();
        let u = c.usage();
        assert_eq!(
            (u.aircraft_db, u.releases, u.traces, u.fixtures),
            (500, 50, 3000, 7)
        );
        assert_eq!(u.total, 500 + 50 + 3000 + 7 + u.index);
        assert_eq!(days(&c), ["2023-05-01", "2024-07-01", "2026-12-08"]);
        assert_eq!(u.days[1].last_used, at(100));
        assert!(u.free.unwrap() > 0);
    }

    #[test]
    fn clears_a_range_of_days() {
        let (dir, c) = cache();
        let r = c.clear(ClearScope::Days {
            from: date(2023, 1, 1),
            to: date(2024, 7, 1),
        });
        assert_eq!((r.days, r.failed.len()), (2, 0));
        assert!(r.bytes >= 2000);
        assert_eq!(days(&c), ["2026-12-08"]);
        assert!(c.aircraft_db().is_file() && c.releases_list(2026).is_file());
        others_survive(dir.path());
    }

    #[test]
    fn clear_all_keeps_what_is_not_algs() {
        let (dir, c) = cache();
        let r = c.clear(ClearScope::All);
        assert_eq!((r.days, r.failed.len()), (3, 0));
        let u = c.usage();
        assert_eq!(u.total, u.fixtures);
        others_survive(dir.path());
        Cache::open(dir.path()).unwrap();
    }

    #[test]
    fn prunes_by_last_use_not_by_date() {
        let (dir, c) = cache();
        let now = at(0);
        assert_eq!(c.prune(Retention::default(), now), Removed::default());
        let age = |n| Retention {
            max_age_days: Some(n),
            ..Retention::default()
        };
        assert_eq!(c.prune(age(100), now).days, 0);
        assert_eq!(c.prune(age(30), now).days, 1);
        assert_eq!(days(&c), ["2023-05-01", "2026-12-08"]);
        // Room for the DB, the list and one day: the 2023 day was used last.
        let cap = Retention {
            max_bytes: Some(1700),
            ..Retention::default()
        };
        assert_eq!(c.prune(cap, now).days, 1);
        assert_eq!(days(&c), ["2023-05-01"]);
        // The DB stays even when it alone is over the cap.
        let none = Retention {
            max_bytes: Some(1),
            ..Retention::default()
        };
        assert_eq!(c.prune(none, now).days, 1);
        assert!(c.aircraft_db().is_file());
        others_survive(dir.path());
    }

    #[test]
    fn a_day_without_a_marker_counts_as_used_when_written() {
        let dir = tempfile::tempdir().unwrap();
        let c = Cache::open(dir.path()).unwrap();
        write_atomic(&c.trace("2026-12-08", "v1", "a4417d").unwrap(), b"x").unwrap();
        let idle = Timestamp::now().as_second() - c.usage().days[0].last_used.as_second();
        assert!(idle.abs() < 60, "{idle}");
    }
}
