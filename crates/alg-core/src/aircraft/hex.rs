//! ICAO 24-bit addresses, including readsb's `~` non-ICAO addresses.

use std::fmt;
use std::str::FromStr;

/// An aircraft address as the archives key it.
///
/// Most are ICAO 24-bit addresses. readsb marks addresses that are not ICAO
/// (TIS-B and other anonymous or ground-assigned ones) with a leading `~`, and the
/// archive stores them as `trace_full_~<hex>.json`. Such an address names no
/// aircraft in the registry, so it never appears in the aircraft DB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hex {
    addr: u32,
    non_icao: bool,
}

/// Why a string is not a [`Hex`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{input:?} is not an ICAO hex address (expected 6 hex digits, optionally prefixed with ~)")]
pub struct HexError {
    pub input: String,
}

impl Hex {
    /// An ICAO address. Returns `None` above 0xFFFFFF.
    pub fn icao(addr: u32) -> Option<Self> {
        (addr <= 0xFF_FFFF).then_some(Self {
            addr,
            non_icao: false,
        })
    }

    /// A non-ICAO (`~`) address. Returns `None` above 0xFFFFFF.
    pub fn non_icao(addr: u32) -> Option<Self> {
        (addr <= 0xFF_FFFF).then_some(Self {
            addr,
            non_icao: true,
        })
    }

    /// The 24-bit value.
    pub fn addr(self) -> u32 {
        self.addr
    }

    /// Whether this is a `~` non-ICAO address.
    pub fn is_non_icao(self) -> bool {
        self.non_icao
    }

    /// The archive bucket (`traces/<bucket>/`): the last two hex digits.
    pub fn bucket(self) -> String {
        format!("{:02x}", self.addr & 0xFF)
    }

    /// Whether the address lies in the US civil block (N-numbers, A00001..ADF7C7).
    pub fn is_us_civil(self) -> bool {
        !self.non_icao && (0xA0_0001..=0xAD_F7C7).contains(&self.addr)
    }
}

/// Lower-case, `~` prefix for non-ICAO: the form trace files and the cache use.
impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.non_icao {
            f.write_str("~")?;
        }
        write!(f, "{:06x}", self.addr)
    }
}

/// Accepts exactly 6 hex digits, in either case, with an optional `~` prefix.
/// Surrounding whitespace is ignored.
impl FromStr for Hex {
    type Err = HexError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || HexError {
            input: s.to_owned(),
        };
        let t = s.trim();
        let (non_icao, digits) = match t.strip_prefix('~') {
            Some(rest) => (true, rest),
            None => (false, t),
        };
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err());
        }
        let addr = u32::from_str_radix(digits, 16).map_err(|_| err())?;
        Ok(Self { addr, non_icao })
    }
}

impl serde::Serialize for Hex {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Hex {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_displays() {
        let h: Hex = "A4417D".parse().unwrap();
        assert_eq!(h.addr(), 0xA4417D);
        assert!(!h.is_non_icao());
        assert_eq!(h.to_string(), "a4417d");
        assert_eq!(h.bucket(), "7d");
        assert_eq!(" a4417d\n".parse::<Hex>().unwrap(), h);
        assert_eq!("000000".parse::<Hex>().unwrap().to_string(), "000000");
        assert_eq!("ffffff".parse::<Hex>().unwrap().addr(), 0xFFFFFF);
    }

    #[test]
    fn non_icao_addresses_keep_their_tilde() {
        let h: Hex = "~2B747D".parse().unwrap();
        assert!(h.is_non_icao());
        assert_eq!(h.addr(), 0x2B747D);
        assert_eq!(h.to_string(), "~2b747d");
        assert_eq!(h.bucket(), "7d");
        assert_ne!(h, "2b747d".parse::<Hex>().unwrap());
        assert!(!Hex::non_icao(0xA4417D).unwrap().is_us_civil());
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            "", "~", "a4417", "a4417d0", "g4417d", "0xa4417", "~~a4417d", "a4 17d", "N3731T",
            "+a4417", "-a4417",
        ] {
            assert!(bad.parse::<Hex>().is_err(), "{bad:?} accepted");
        }
        assert!(Hex::icao(0x100_0000).is_none());
    }

    #[test]
    fn us_civil_block() {
        assert!(Hex::icao(0xA00001).unwrap().is_us_civil());
        assert!(Hex::icao(0xADF7C7).unwrap().is_us_civil());
        assert!(!Hex::icao(0xA00000).unwrap().is_us_civil());
        assert!(!Hex::icao(0xADF7C8).unwrap().is_us_civil());
    }

    #[test]
    fn serde_round_trip() {
        let h: Hex = "~abc123".parse().unwrap();
        let json = serde_json::to_string(&h).unwrap();
        assert_eq!(json, r#""~abc123""#);
        assert_eq!(serde_json::from_str::<Hex>(&json).unwrap(), h);
        assert!(serde_json::from_str::<Hex>(r#""xyz""#).is_err());
    }
}
