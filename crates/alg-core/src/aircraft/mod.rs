//! Aircraft identification: the user's input (a registration or an ICAO hex) → the
//! hex address that keys the archives. See DESIGN.md, "Aircraft identification".
//!
//! - A hex address is taken as given (it overrides any lookup).
//! - A US N-number is converted algorithmically, with no database.
//! - Any other registration is looked up in the tar1090-db aircraft DB.
//!
//! Registrations get re-assigned, so the trace's own `r` is checked against the
//! expected registration ([`check_registration`]); a mismatch is a warning.

mod db;
mod fetch;
mod hex;
mod n_number;

pub use db::{AircraftDb, DbFlags, Record, normalize_registration};
pub use fetch::{DB_MAX_AGE, DB_URL, DbMeta, DbOptions, DbStatus, cached_meta, ensure_aircraft_db};
pub use hex::{Hex, HexError};
pub use n_number::n_number_to_hex;

use serde::Serialize;

use crate::trace::Trace;

/// How a [`Resolution`] found its hex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedBy {
    /// The input was a hex address.
    HexInput,
    /// The input was a US N-number, converted algorithmically.
    NNumber,
    /// The input registration was found in the aircraft DB.
    Database,
}

/// The input resolved to an address, with what the aircraft DB knows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolution {
    pub hex: Hex,
    pub by: ResolvedBy,
    /// The registration the user entered, as entered (trimmed), if they entered one.
    pub registration_input: Option<String>,
    /// The aircraft DB row for `hex`, if a DB was available and has one.
    pub record: Option<Record>,
}

impl Resolution {
    /// The registration the trace is expected to carry: the user's input if they
    /// entered one, else the aircraft DB's.
    pub fn expected_registration(&self) -> Option<(&str, RegistrationSource)> {
        match (&self.registration_input, &self.record) {
            (Some(r), _) => Some((r, RegistrationSource::Input)),
            (
                None,
                Some(Record {
                    registration: Some(r),
                    ..
                }),
            ) => Some((r, RegistrationSource::Database)),
            _ => None,
        }
    }

    /// Checks a retrieved trace's `r` against [`Self::expected_registration`].
    pub fn check_trace(&self, trace: &Trace) -> RegistrationCheck {
        check_registration(self.expected_registration(), trace.registration.as_deref())
    }
}

/// Why an input did not resolve.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("no aircraft given")]
    Empty,
    #[error(transparent)]
    InvalidHex(#[from] HexError),
    #[error(
        "{0}: the aircraft database is not available, and only US N-numbers resolve without it"
    )]
    NoDatabase(String),
    #[error("{0}: registration not found in the aircraft database; enter the ICAO hex instead")]
    NotFound(String),
    #[error("{registration}: matches several aircraft ({}); enter the ICAO hex instead",
        candidates.iter().map(|r| r.hex.to_string()).collect::<Vec<_>>().join(", "))]
    Ambiguous {
        registration: String,
        candidates: Vec<Record>,
    },
}

/// Resolves free-form input: a hex address (6 hex digits, optional `~`) is taken
/// as a hex, anything else as a registration. Use [`resolve_hex`] or
/// [`resolve_registration`] when the kind is known (e.g. `--hex` / `--reg`).
pub fn resolve(input: &str, db: Option<&AircraftDb>) -> Result<Resolution, ResolveError> {
    if input.trim().parse::<Hex>().is_ok() {
        resolve_hex(input, db)
    } else {
        resolve_registration(input, db)
    }
}

/// Resolves a hex address, attaching the DB row if there is one.
pub fn resolve_hex(input: &str, db: Option<&AircraftDb>) -> Result<Resolution, ResolveError> {
    if input.trim().is_empty() {
        return Err(ResolveError::Empty);
    }
    let hex: Hex = input.parse()?;
    Ok(Resolution {
        hex,
        by: ResolvedBy::HexInput,
        registration_input: None,
        record: db.and_then(|d| d.get(hex)),
    })
}

/// Resolves a registration: algorithmically for a valid US N-number, else through
/// the aircraft DB.
pub fn resolve_registration(
    input: &str,
    db: Option<&AircraftDb>,
) -> Result<Resolution, ResolveError> {
    let reg = input.trim();
    if reg.is_empty() {
        return Err(ResolveError::Empty);
    }
    if let Some(hex) = n_number_to_hex(reg) {
        return Ok(Resolution {
            hex,
            by: ResolvedBy::NNumber,
            registration_input: Some(reg.to_owned()),
            record: db.and_then(|d| d.get(hex)),
        });
    }
    let db = db.ok_or_else(|| ResolveError::NoDatabase(reg.to_owned()))?;
    let mut hits = db.find_registration(reg);
    match hits.len() {
        0 => Err(ResolveError::NotFound(reg.to_owned())),
        1 => {
            let record = hits.pop().expect("one hit");
            Ok(Resolution {
                hex: record.hex,
                by: ResolvedBy::Database,
                registration_input: Some(reg.to_owned()),
                record: Some(record),
            })
        }
        _ => Err(ResolveError::Ambiguous {
            registration: reg.to_owned(),
            candidates: hits,
        }),
    }
}

/// Where an expected registration came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationSource {
    /// The user entered it.
    Input,
    /// The aircraft DB row for the hex the user entered.
    Database,
}

/// The result of comparing the expected registration with a trace's `r`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum RegistrationCheck {
    /// The trace carries the expected registration (compared case-, hyphen- and
    /// space-insensitively).
    Match,
    /// The trace carries a different registration: the hex may have been
    /// re-assigned, or the input or DB is wrong. A warning.
    Mismatch {
        expected: String,
        found: String,
        source: RegistrationSource,
    },
    /// The trace has no `r`, so there is nothing to compare. Not a warning: many
    /// traces lack it.
    NotInTrace,
    /// Nothing was expected (a hex input with no DB row).
    NothingExpected,
}

impl RegistrationCheck {
    /// The warning text for a mismatch; `None` otherwise.
    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Mismatch {
                expected,
                found,
                source: RegistrationSource::Input,
            } => Some(format!(
                "registration mismatch: entered {expected}, but the trace says {found} \
                 (the address may have been re-assigned)"
            )),
            Self::Mismatch {
                expected,
                found,
                source: RegistrationSource::Database,
            } => Some(format!(
                "registration mismatch: the aircraft database says {expected}, but the \
                 trace says {found}"
            )),
            _ => None,
        }
    }
}

/// Compares an expected registration with the trace's `r`.
pub fn check_registration(
    expected: Option<(&str, RegistrationSource)>,
    trace_r: Option<&str>,
) -> RegistrationCheck {
    let Some((expected, source)) = expected.filter(|(e, _)| !e.trim().is_empty()) else {
        return RegistrationCheck::NothingExpected;
    };
    let Some(found) = trace_r.filter(|r| !r.trim().is_empty()) else {
        return RegistrationCheck::NotInTrace;
    };
    if normalize_registration(expected) == normalize_registration(found) {
        RegistrationCheck::Match
    } else {
        RegistrationCheck::Mismatch {
            expected: expected.trim().to_owned(),
            found: found.trim().to_owned(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "\
408027;G-TUKT;B738;00;BOEING 737-800;;;
A4417D;N3731T;B738;00;BOEING 737-800;2000;DELTA AIR LINES INC;
4CA1F4;EI-DUO;B738;00;BOEING 737-800;;;
4CA1F5;EI-DUO;B738;00;BOEING 737-800;;;
";

    fn db() -> AircraftDb {
        AircraftDb::from_csv(CSV.to_owned()).unwrap()
    }

    #[test]
    fn hex_input_wins_and_gets_the_db_row() {
        let db = db();
        let r = resolve(" A4417D ", Some(&db)).unwrap();
        assert_eq!(r.hex.to_string(), "a4417d");
        assert_eq!(r.by, ResolvedBy::HexInput);
        assert_eq!(r.registration_input, None);
        assert_eq!(
            r.expected_registration(),
            Some(("N3731T", RegistrationSource::Database))
        );
        let r = resolve("~a4417d", Some(&db)).unwrap();
        assert!(r.hex.is_non_icao() && r.record.is_none());
        assert_eq!(r.expected_registration(), None);
        assert!(matches!(
            resolve_hex("N3731T", None),
            Err(ResolveError::InvalidHex(_))
        ));
    }

    #[test]
    fn n_numbers_need_no_database() {
        let r = resolve("n3731t", None).unwrap();
        assert_eq!(r.hex.to_string(), "a4417d");
        assert_eq!(r.by, ResolvedBy::NNumber);
        assert!(r.record.is_none());
        let r = resolve("N3731T", Some(&db())).unwrap();
        assert_eq!(r.record.unwrap().type_code.as_deref(), Some("B738"));
    }

    #[test]
    fn other_registrations_use_the_database() {
        let db = db();
        let r = resolve("g-tukt", Some(&db)).unwrap();
        assert_eq!(r.hex.to_string(), "408027");
        assert_eq!(r.by, ResolvedBy::Database);
        assert_eq!(r.registration_input.as_deref(), Some("g-tukt"));
        assert_eq!(resolve("GTUKT", Some(&db)).unwrap().hex, r.hex);

        assert_eq!(
            resolve("G-TUKT", None),
            Err(ResolveError::NoDatabase("G-TUKT".into()))
        );
        assert_eq!(
            resolve("D-ABCD", Some(&db)),
            Err(ResolveError::NotFound("D-ABCD".into()))
        );
        // An invalid N-number falls through to the DB.
        assert!(matches!(
            resolve("N1I", Some(&db)),
            Err(ResolveError::NotFound(_))
        ));
        let err = resolve("EI-DUO", Some(&db)).unwrap_err();
        assert!(
            matches!(&err, ResolveError::Ambiguous { candidates, .. } if candidates.len() == 2)
        );
        assert!(err.to_string().contains("4ca1f4, 4ca1f5"), "{err}");
        assert_eq!(resolve("  ", Some(&db)), Err(ResolveError::Empty));
    }

    #[test]
    fn registration_check() {
        use RegistrationSource::*;
        assert_eq!(
            check_registration(Some(("n3731t", Input)), Some("N3731T")),
            RegistrationCheck::Match
        );
        assert_eq!(
            check_registration(Some(("GTUKT", Input)), Some("G-TUKT")),
            RegistrationCheck::Match
        );
        let m = check_registration(Some(("N3731T", Input)), Some("N3732T"));
        assert_eq!(
            m,
            RegistrationCheck::Mismatch {
                expected: "N3731T".into(),
                found: "N3732T".into(),
                source: Input
            }
        );
        assert!(m.warning().unwrap().contains("entered N3731T"));
        let m = check_registration(Some(("N3731T", Database)), Some("N3732T"));
        assert!(m.warning().unwrap().contains("database says N3731T"));
        assert_eq!(
            check_registration(Some(("N3731T", Input)), None),
            RegistrationCheck::NotInTrace
        );
        assert_eq!(
            check_registration(Some(("N3731T", Input)), Some(" ")),
            RegistrationCheck::NotInTrace
        );
        assert_eq!(
            check_registration(None, Some("N3731T")),
            RegistrationCheck::NothingExpected
        );
        assert_eq!(RegistrationCheck::Match.warning(), None);
        assert_eq!(RegistrationCheck::NotInTrace.warning(), None);
    }
}
