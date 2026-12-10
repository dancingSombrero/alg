//! The tar1090-db aircraft database (`aircraft.csv.gz`, branch `csv`).
//!
//! Format: semicolon-separated, no header,
//! `icao;registration;type;flags;description;year;owner/operator;`.
//! `flags` is a bit string (military, interesting, PIA, LADD) with trailing zeros
//! omitted. The decompressed file is ~650k rows; it is kept as one string with
//! compact sorted indexes rather than one allocation per row.

use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Hex;
use crate::{Error, Result};

/// The database flags, as in tar1090-db and the trace's `dbFlags`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbFlags {
    pub military: bool,
    pub interesting: bool,
    /// Privacy ICAO Address (FAA PIA programme).
    pub pia: bool,
    /// Limiting Aircraft Data Displayed (FAA LADD list).
    pub ladd: bool,
}

impl DbFlags {
    /// Parses the CSV bit string, e.g. `""`, `"00"`, `"10"`, `"0001"`.
    pub fn from_bit_string(s: &str) -> Self {
        let bit = |i: usize| s.as_bytes().get(i) == Some(&b'1');
        Self {
            military: bit(0),
            interesting: bit(1),
            pia: bit(2),
            ladd: bit(3),
        }
    }

    /// From the trace header's `dbFlags`: military 1, interesting 2, PIA 4, LADD 8.
    pub fn from_trace_bits(bits: u32) -> Self {
        Self {
            military: bits & 1 != 0,
            interesting: bits & 2 != 0,
            pia: bits & 4 != 0,
            ladd: bits & 8 != 0,
        }
    }
}

/// One aircraft DB row. Empty fields are `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub hex: Hex,
    pub registration: Option<String>,
    pub type_code: Option<String>,
    pub flags: DbFlags,
    pub description: Option<String>,
    pub year: Option<String>,
    pub owner: Option<String>,
}

/// Normalises a registration for comparison: trimmed, upper-case, with hyphens
/// and whitespace removed (`g-tukt` and `GTUKT` compare equal).
pub fn normalize_registration(reg: &str) -> String {
    reg.chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The loaded aircraft database.
pub struct AircraftDb {
    text: String,
    /// Byte range of each valid row in `text`.
    rows: Vec<(u32, u32)>,
    /// (address, row), sorted.
    by_hex: Vec<(u32, u32)>,
    /// (hash of normalised registration, row), sorted. Hits are verified on lookup.
    by_reg: Vec<(u64, u32)>,
    skipped: usize,
}

impl std::fmt::Debug for AircraftDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AircraftDb")
            .field("rows", &self.rows.len())
            .field("skipped", &self.skipped)
            .finish()
    }
}

fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl AircraftDb {
    /// Reads `aircraft.csv.gz` (or plain CSV) from disk.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    /// Parses gzipped (as downloaded) or plain CSV bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let text = if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut s = String::new();
            flate2::read::GzDecoder::new(bytes)
                .read_to_string(&mut s)
                .map_err(|e| Error::AircraftDb(format!("decompressing: {e}")))?;
            s
        } else {
            String::from_utf8(bytes.to_vec())
                .map_err(|e| Error::AircraftDb(format!("not UTF-8: {e}")))?
        };
        Self::from_csv(text)
    }

    /// Indexes CSV text. Rows whose first field is not a 6-digit hex address are
    /// skipped (and counted); a file with no valid rows is an error.
    pub fn from_csv(text: String) -> Result<Self> {
        if text.len() > u32::MAX as usize {
            return Err(Error::AircraftDb("file too large".into()));
        }
        let mut rows = Vec::new();
        let mut by_hex = Vec::new();
        let mut by_reg = Vec::new();
        let mut skipped = 0;
        let mut start = 0usize;
        for line in text.split_inclusive('\n') {
            let end = start + line.len();
            let body = line.trim_end_matches(['\n', '\r']);
            let mut fields = body.split(';');
            let icao = fields.next().unwrap_or("");
            let reg = fields.next().unwrap_or("");
            match icao.parse::<Hex>() {
                Ok(h) if !h.is_non_icao() => {
                    let row = rows.len() as u32;
                    rows.push((start as u32, (start + body.len()) as u32));
                    by_hex.push((h.addr(), row));
                    let norm = normalize_registration(reg);
                    if !norm.is_empty() {
                        by_reg.push((fnv1a(&norm), row));
                    }
                }
                _ if body.is_empty() => {}
                _ => skipped += 1,
            }
            start = end;
        }
        if rows.is_empty() {
            return Err(Error::AircraftDb(
                "no valid rows; has the format changed?".into(),
            ));
        }
        // Stable sorts keep file order among duplicates, so the first row wins.
        by_hex.sort_by_key(|&(h, _)| h);
        by_reg.sort_by_key(|&(h, _)| h);
        Ok(Self {
            text,
            rows,
            by_hex,
            by_reg,
            skipped,
        })
    }

    /// Number of indexed rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Rows that were skipped as malformed.
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    fn record(&self, row: u32) -> Record {
        let (s, e) = self.rows[row as usize];
        let mut f = self.text[s as usize..e as usize].split(';');
        let mut next = || {
            f.next()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let hex = next()
            .and_then(|h| h.parse().ok())
            .expect("row was validated when indexed");
        let registration = next();
        let type_code = next();
        let flags = DbFlags::from_bit_string(next().as_deref().unwrap_or(""));
        Record {
            hex,
            registration,
            type_code,
            flags,
            description: next(),
            year: next(),
            owner: next(),
        }
    }

    /// The row for an ICAO address. `~` non-ICAO addresses are never in the DB.
    pub fn get(&self, hex: Hex) -> Option<Record> {
        if hex.is_non_icao() {
            return None;
        }
        let i = self.by_hex.partition_point(|&(h, _)| h < hex.addr());
        self.by_hex
            .get(i)
            .filter(|&&(h, _)| h == hex.addr())
            .map(|&(_, row)| self.record(row))
    }

    /// Rows whose registration matches. An exact (case-insensitive) match wins;
    /// otherwise rows that match after [`normalize_registration`] are returned.
    /// Several rows mean the registration is ambiguous in the DB.
    pub fn find_registration(&self, reg: &str) -> Vec<Record> {
        let norm = normalize_registration(reg);
        if norm.is_empty() {
            return Vec::new();
        }
        let key = fnv1a(&norm);
        let i = self.by_reg.partition_point(|&(h, _)| h < key);
        let candidates: Vec<Record> = self.by_reg[i..]
            .iter()
            .take_while(|&&(h, _)| h == key)
            .map(|&(_, row)| self.record(row))
            .filter(|r| {
                r.registration
                    .as_deref()
                    .is_some_and(|x| normalize_registration(x) == norm)
            })
            .collect();
        let wanted = reg.trim();
        let exact: Vec<Record> = candidates
            .iter()
            .filter(|r| {
                r.registration
                    .as_deref()
                    .is_some_and(|x| x.eq_ignore_ascii_case(wanted))
            })
            .cloned()
            .collect();
        if exact.is_empty() { candidates } else { exact }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "\
000001;;;10;;;Miscode - VARIOUS;
408027;G-TUKT;B738;00;BOEING 737-800;;;
A4417D;N3731T;B738;00;BOEING 737-800;2000;DELTA AIR LINES INC;
not-a-hex;X;;;;;;

ABCDEF;GTUKT;C172;;;;;
AE0001;;;1000;;;;
A2A07D;N269AS;DV20;00;;2025;SKYLINE AVIATION INC;
A4417D;DUPLICATE;;;;;;
";

    fn db() -> AircraftDb {
        AircraftDb::from_csv(CSV.to_owned()).unwrap()
    }

    #[test]
    fn indexes_rows_and_skips_malformed() {
        let db = db();
        assert_eq!(db.len(), 7);
        assert_eq!(db.skipped(), 1);
    }

    #[test]
    fn lookup_by_hex() {
        let db = db();
        let r = db.get("a4417d".parse().unwrap()).unwrap();
        assert_eq!(r.registration.as_deref(), Some("N3731T"));
        assert_eq!(r.type_code.as_deref(), Some("B738"));
        assert_eq!(r.description.as_deref(), Some("BOEING 737-800"));
        assert_eq!(r.year.as_deref(), Some("2000"));
        assert_eq!(r.owner.as_deref(), Some("DELTA AIR LINES INC"));
        assert_eq!(r.flags, DbFlags::default());
        let m = db.get("AE0001".parse().unwrap()).unwrap();
        assert!(m.flags.military && !m.flags.ladd);
        assert!(m.registration.is_none());
        let dv20 = db.get("a2a07d".parse().unwrap()).unwrap();
        assert!(dv20.description.is_none());
        assert!(db.get("123456".parse().unwrap()).is_none());
        assert!(db.get("~a4417d".parse().unwrap()).is_none());
    }

    #[test]
    fn lookup_by_registration() {
        let db = db();
        let hits = db.find_registration("n3731t");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].hex.to_string(), "a4417d");
        // Exact match wins over a hyphen-insensitive one.
        let g = db.find_registration("G-TUKT");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].hex.to_string(), "408027");
        let g = db.find_registration("GTUKT");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].hex.to_string(), "abcdef");
        // Neither spelling exact: both are returned (ambiguous).
        assert_eq!(db.find_registration("g tukt").len(), 2);
        assert!(db.find_registration("N1").is_empty());
        assert!(db.find_registration("  ").is_empty());
    }

    #[test]
    fn flags() {
        assert_eq!(
            DbFlags::from_bit_string("0011"),
            DbFlags {
                pia: true,
                ladd: true,
                ..Default::default()
            }
        );
        assert_eq!(DbFlags::from_bit_string("01"), DbFlags::from_trace_bits(2));
        assert_eq!(DbFlags::from_bit_string(""), DbFlags::default());
    }

    #[test]
    fn gzip_and_errors() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(CSV.as_bytes()).unwrap();
        let db = AircraftDb::from_bytes(&gz.finish().unwrap()).unwrap();
        assert_eq!(db.len(), 7);
        assert!(AircraftDb::from_csv("a;b;c\n".into()).is_err());
        assert!(AircraftDb::from_bytes(&[0x1f, 0x8b, 0, 0]).is_err());
    }
}
