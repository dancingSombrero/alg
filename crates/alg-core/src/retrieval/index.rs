//! The per-day bucket index, cached as `index/<day>/<release-tag>.json`.
//!
//! It records every probe made into a release (offset → what the first header at
//! or after it belongs to) and, for each bucket walked so far, its exact bounds and
//! members. Later lookups on the same day skip probing; a lookup in a walked
//! bucket needs one range request for the member, or none if the member is absent.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::archive::PartInfo;
use crate::Result;
use crate::cache::{Cache, write_atomic};

/// Index format this code reads and writes.
pub const INDEX_VERSION: u32 = 1;

/// What a probe found: the class of the first header at or after its offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// A trace member or directory of this bucket (two lower-case hex digits).
    Bucket(String),
    /// A header outside `traces/` (heatmap, acas, licence files, …).
    Other,
    /// No header within the bytes read.
    Unknown,
}

impl Class {
    pub fn bucket(&self) -> Option<&str> {
        match self {
            Self::Bucket(b) => Some(b),
            _ => None,
        }
    }

    fn encode(&self) -> &str {
        match self {
            Self::Bucket(b) => b,
            Self::Other => "*",
            Self::Unknown => "",
        }
    }

    fn decode(s: &str) -> Self {
        match s {
            "*" => Self::Other,
            "" => Self::Unknown,
            b => Self::Bucket(b.to_owned()),
        }
    }
}

/// A walked bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bucket {
    /// Offset of the bucket's first header (its directory entry, when present).
    pub start: u64,
    /// Offset just past the bucket's last member.
    pub end: u64,
    /// `icao` (with `~` for non-ICAO) → (data offset, size) of `trace_full_<icao>.json`.
    pub members: BTreeMap<String, (u64, u64)>,
}

/// The index for one release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayIndex {
    pub version: u32,
    pub tag: String,
    pub parts: Vec<PartInfo>,
    pub len: u64,
    /// Probes sorted by offset, as `[offset, class]`; class is a bucket, `"*"` for
    /// a non-trace header, `""` when no header was found within the bytes read.
    #[serde(with = "probe_list")]
    pub probes: Vec<(u64, Class)>,
    pub buckets: BTreeMap<String, Bucket>,
}

mod probe_list {
    use super::Class;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &[(u64, Class)], s: S) -> Result<S::Ok, S::Error> {
        v.iter()
            .map(|(o, c)| (*o, c.encode()))
            .collect::<Vec<_>>()
            .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(u64, Class)>, D::Error> {
        let raw: Vec<(u64, String)> = Vec::deserialize(d)?;
        Ok(raw
            .into_iter()
            .map(|(o, c)| (o, Class::decode(&c)))
            .collect())
    }
}

impl DayIndex {
    pub fn new(tag: &str, parts: Vec<PartInfo>, len: u64) -> Self {
        Self {
            version: INDEX_VERSION,
            tag: tag.to_owned(),
            parts,
            len,
            probes: Vec::new(),
            buckets: BTreeMap::new(),
        }
    }

    /// Loads the cached index, if present, readable, of this version and for `tag`.
    pub fn load(cache: &Cache, day: Date, tag: &str) -> Result<Option<Self>> {
        let path = cache.index(&day.to_string(), tag)?;
        let Ok(bytes) = std::fs::read(&path) else {
            return Ok(None);
        };
        Ok(serde_json::from_slice::<Self>(&bytes)
            .ok()
            .filter(|i| i.version == INDEX_VERSION && i.tag == tag))
    }

    pub fn save(&self, cache: &Cache, day: Date) -> Result<()> {
        let path = cache.index(&day.to_string(), &self.tag)?;
        write_atomic(&path, &serde_json::to_vec(self)?)
    }

    /// Adds probe results, keeping the list sorted; a new result replaces an old
    /// one at the same offset.
    pub fn add_probes(&mut self, new: impl IntoIterator<Item = (u64, Class)>) {
        let mut map: BTreeMap<u64, Class> = std::mem::take(&mut self.probes).into_iter().collect();
        map.extend(new);
        self.probes = map.into_iter().collect();
    }

    pub fn has_probe(&self, at: u64) -> bool {
        self.probes.binary_search_by_key(&at, |(o, _)| *o).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_merge() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path()).unwrap();
        let day = jiff::civil::date(2026, 12, 8);
        let tag = "v2026.12.08-planes-readsb-prod-0";
        let mut i = DayIndex::new(
            tag,
            vec![PartInfo {
                name: format!("{tag}.tar.aa"),
                size: 10,
                etag: Some("\"e\"".into()),
            }],
            10,
        );
        i.add_probes([(4096, Class::Bucket("7d".into())), (0, Class::Other)]);
        i.add_probes([(2048, Class::Unknown), (4096, Class::Bucket("7e".into()))]);
        assert_eq!(
            i.probes,
            [
                (0, Class::Other),
                (2048, Class::Unknown),
                (4096, Class::Bucket("7e".into()))
            ]
        );
        assert!(i.has_probe(2048) && !i.has_probe(1));
        i.buckets.insert(
            "7d".into(),
            Bucket {
                start: 1,
                end: 2,
                members: [("a4417d".to_owned(), (1, 2))].into(),
            },
        );
        i.save(&cache, day).unwrap();
        let json = std::fs::read_to_string(cache.index("2026-12-08", tag).unwrap()).unwrap();
        assert!(
            json.contains(r#"[[0,"*"],[2048,""],[4096,"7e"]]"#),
            "{json}"
        );
        assert_eq!(DayIndex::load(&cache, day, tag).unwrap(), Some(i.clone()));
        assert_eq!(DayIndex::load(&cache, day, "other").unwrap(), None);
    }
}
