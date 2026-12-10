//! US N-number → ICAO address, computed without a database.
//!
//! The FAA assigns the block A00001..ADF7C7 to N-numbers in a fixed order:
//! `N1`, `N1A`, `N1AA`, `N1AB`, …, `N1Z`, `N1ZZ`, `N10`, `N10A`, …, `N99999`.
//! A registration is `N`, a digit 1–9, then up to four more characters: digits,
//! optionally ended by one or two letters (the fifth character may be a letter
//! too). Letters exclude I and O. Ported from the P0 spike, which checked it
//! against 370 real US registrations.

use super::Hex;

const LETTERS: &[u8; 24] = b"ABCDEFGHJKLMNPQRSTUVWXYZ"; // no I, O
/// Codes taken by the letter suffixes after a digit: none, 24 one-letter, 24×24 two-letter.
const SUFFIX_SIZE: u32 = 1 + 24 * (1 + 24); // 601
/// Codes under each choice of the fifth character: none, 24 letters, 10 digits.
const B4: u32 = 1 + 24 + 10; // 35
const B3: u32 = 10 * B4 + SUFFIX_SIZE; // 951
const B2: u32 = 10 * B3 + SUFFIX_SIZE; // 10111
const B1: u32 = 10 * B2 + SUFFIX_SIZE; // 101711

fn letter(c: u8) -> Option<u32> {
    LETTERS.iter().position(|&l| l == c).map(|i| i as u32)
}

/// Converts a US N-number (case-insensitive, surrounding whitespace ignored) to its
/// ICAO address. Returns `None` for anything that is not a valid N-number.
pub fn n_number_to_hex(registration: &str) -> Option<Hex> {
    let reg = registration.trim().to_ascii_uppercase();
    let c = reg.strip_prefix('N')?.as_bytes();
    if c.is_empty() || c.len() > 5 || !(b'1'..=b'9').contains(&c[0]) {
        return None;
    }
    let mut out = 0xA0_0001 + u32::from(c[0] - b'1') * B1;
    let mut i = 1;
    while i < c.len() {
        let ch = c[i];
        if i == 4 {
            // The fifth character: a letter (1..=24) or a digit (25..=34).
            out += match (letter(ch), ch) {
                (Some(l), _) => l + 1,
                (None, b'0'..=b'9') => 24 + u32::from(ch - b'0') + 1,
                _ => return None,
            };
            i += 1;
            break;
        }
        if let Some(l) = letter(ch) {
            // A letter suffix: one or two letters, and it must end the registration.
            let mut off = 25 * l + 1;
            if let Some(&ch2) = c.get(i + 1) {
                off += letter(ch2)? + 1;
                if c.len() != i + 2 {
                    return None;
                }
            }
            out += off;
            i = c.len();
            break;
        }
        if !ch.is_ascii_digit() {
            return None;
        }
        out += u32::from(ch - b'0') * [0, B2, B3, B4][i] + SUFFIX_SIZE;
        i += 1;
    }
    if i != c.len() {
        return None;
    }
    Hex::icao(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(reg: &str) -> Option<u32> {
        n_number_to_hex(reg).map(Hex::addr)
    }

    #[test]
    fn known_values() {
        assert_eq!(h("N1"), Some(0xA00001));
        assert_eq!(h("N1A"), Some(0xA00002));
        assert_eq!(h("N1AA"), Some(0xA00003));
        assert_eq!(h("N1Z"), Some(0xA00001 + 25 * 23 + 1));
        assert_eq!(h("N10"), Some(0xA0025A));
        assert_eq!(h("N99999"), Some(0xADF7C7));
        // Fixture aircraft and rows of the aircraft DB slice.
        assert_eq!(h("N3731T"), Some(0xA4417D));
        assert_eq!(h("N269AS"), Some(0xA2A07D));
        assert_eq!(h("N1UK"), Some(0xA001CE));
        assert_eq!(h("N9826H"), Some(0xADB5C4));
        assert_eq!(h("N65001"), Some(0xA88F2C));
    }

    #[test]
    fn case_and_whitespace_insensitive() {
        assert_eq!(h(" n3731t "), Some(0xA4417D));
    }

    #[test]
    fn invalid_forms() {
        for bad in [
            "", "N", "N0", "N01", "N1I", "N1O", "N1AB2", "N1ABC", "NA1", "N123456", "N12345A",
            "N1234I", "N1-23", "N 123", "G-ABCD", "3731T", "N1a!",
        ] {
            assert_eq!(h(bad), None, "{bad:?} accepted");
        }
    }

    /// Every valid N-number, in FAA order: `N`, 1–9, then up to four more characters
    /// that are digits optionally ended by one or two letters (the fifth may be a letter).
    fn all_n_numbers() -> Vec<String> {
        fn grow(prefix: &mut String, out: &mut Vec<String>) {
            out.push(prefix.clone());
            let len = prefix.len() - 1; // characters after "N"
            if len == 5 {
                return;
            }
            for &l in LETTERS {
                prefix.push(l as char);
                out.push(prefix.clone());
                if len + 1 < 5 {
                    for &l2 in LETTERS {
                        prefix.push(l2 as char);
                        out.push(prefix.clone());
                        prefix.pop();
                    }
                }
                prefix.pop();
            }
            for d in b'0'..=b'9' {
                prefix.push(d as char);
                grow(prefix, out);
                prefix.pop();
            }
        }
        let mut out = Vec::new();
        for d in b'1'..=b'9' {
            let mut p = format!("N{}", d as char);
            grow(&mut p, &mut out);
        }
        out
    }

    #[test]
    fn bijective_onto_the_us_block() {
        let all = all_n_numbers();
        assert_eq!(all.len(), 0xADF7C7 - 0xA00001 + 1);
        // Generated in FAA order, so the codes must be exactly consecutive.
        for (i, reg) in all.iter().enumerate() {
            assert_eq!(h(reg), Some(0xA00001 + i as u32), "{reg}");
        }
    }
}
