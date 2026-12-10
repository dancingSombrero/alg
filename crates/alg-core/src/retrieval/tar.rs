//! Just enough tar: 512-byte ustar headers, found by magic and checksum anywhere on
//! a 512-byte boundary.

/// Tar block size.
pub const BLOCK: u64 = 512;

/// A tar member header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Offset of the header block in the (virtual) archive.
    pub offset: u64,
    pub name: String,
    pub size: u64,
    pub typeflag: u8,
}

impl Header {
    /// For `./traces/<bb>/…` (or `traces/<bb>/…`), the bucket `<bb>`.
    pub fn bucket(&self) -> Option<&str> {
        let rest = self
            .name
            .strip_prefix("./traces/")
            .or_else(|| self.name.strip_prefix("traces/"))?;
        let b = rest.get(..2)?;
        (b.bytes().all(|c| c.is_ascii_hexdigit()) && rest[2..].starts_with('/')).then_some(b)
    }

    /// For `…/trace_full_<icao>.json`, the `<icao>` (with `~` for non-ICAO).
    pub fn trace_icao(&self) -> Option<&str> {
        let file = self.name.rsplit('/').next()?;
        file.strip_prefix("trace_full_")?.strip_suffix(".json")
    }

    pub fn is_dir(&self) -> bool {
        self.typeflag == b'5'
    }

    /// Offset of the member's data.
    pub fn data_offset(&self) -> u64 {
        self.offset + BLOCK
    }

    /// Offset of the next header.
    pub fn next(&self) -> u64 {
        self.data_offset() + self.size.div_ceil(BLOCK) * BLOCK
    }
}

fn octal(field: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(field).ok()?;
    let s = s.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        None
    } else {
        u64::from_str_radix(s, 8).ok()
    }
}

fn cstr(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Parses a header block at `offset`: needs the `ustar` magic and a valid checksum.
pub fn parse_header(block: &[u8], offset: u64) -> Option<Header> {
    if block.len() < BLOCK as usize || &block[257..262] != b"ustar" {
        return None;
    }
    let want = octal(&block[148..156])?;
    let sum: u64 = block[..BLOCK as usize]
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                u64::from(b)
            }
        })
        .sum();
    if sum != want {
        return None;
    }
    let prefix = cstr(&block[345..500]);
    let name = cstr(&block[0..100]);
    let name = if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    };
    Some(Header {
        offset,
        name,
        size: octal(&block[124..136]).unwrap_or(0),
        typeflag: block[156],
    })
}

/// The first valid header on a block boundary in `buf`, which starts at `base`
/// (a multiple of [`BLOCK`]).
pub fn first_header(buf: &[u8], base: u64) -> Option<Header> {
    debug_assert_eq!(base % BLOCK, 0);
    buf.chunks_exact(BLOCK as usize)
        .enumerate()
        .find_map(|(i, b)| parse_header(b, base + i as u64 * BLOCK))
}

/// Builds a ustar header block (tests and synthetic archives).
#[cfg(test)]
pub fn make_header(name: &str, size: u64, typeflag: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_checksum() {
        let h = make_header("./traces/7d/trace_full_a4417d.json", 1234, b'0');
        let p = parse_header(&h, 1024).unwrap();
        assert_eq!(p.name, "./traces/7d/trace_full_a4417d.json");
        assert_eq!(p.size, 1234);
        assert_eq!(p.bucket(), Some("7d"));
        assert_eq!(p.trace_icao(), Some("a4417d"));
        assert_eq!(p.data_offset(), 1536);
        assert_eq!(p.next(), 1536 + 1536);
        let mut bad = h;
        bad[0] = b'x';
        assert!(parse_header(&bad, 0).is_none());
        assert!(parse_header(&[0u8; 512], 0).is_none());

        let d = parse_header(&make_header("./traces/7d/", 0, b'5'), 0).unwrap();
        assert!(d.is_dir());
        assert_eq!(d.bucket(), Some("7d"));
        assert_eq!(d.next(), 512);
        let t = parse_header(
            &make_header("traces/~1/trace_full_~2b747d.json", 0, b'0'),
            0,
        );
        assert_eq!(t.unwrap().bucket(), None);
        let t = parse_header(
            &make_header("./traces/7d/trace_full_~2b747d.json", 0, b'0'),
            0,
        );
        assert_eq!(t.unwrap().trace_icao(), Some("~2b747d"));
        let hm = parse_header(&make_header("./heatmap/01.bin.ttf", 9, b'0'), 0).unwrap();
        assert_eq!(hm.bucket(), None);
    }

    /// The recorded header region (fixtures/tar): the end of bucket 28, then the
    /// `./traces/7d/` directory entry and the start of bucket 7d.
    #[test]
    fn recorded_header_region() {
        const BASE: u64 = 2_083_389_440;
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/tar/v2026.12.08-planes-readsb-prod-0_2083389440_262144.bin"
        );
        let buf = std::fs::read(path).unwrap();
        assert_eq!(buf.len(), 262_144);
        let first = first_header(&buf, BASE).expect("a header in the region");
        // Walk member to member from the first header.
        let mut headers = Vec::new();
        let mut h = first;
        loop {
            let next = h.next();
            headers.push(h);
            let rel = (next - BASE) as usize;
            match buf.get(rel..rel + 512).and_then(|b| parse_header(b, next)) {
                Some(n) => h = n,
                None => break,
            }
        }
        let buckets: Vec<&str> = headers.iter().filter_map(Header::bucket).collect();
        assert!(buckets.len() > 3, "{headers:?}");
        let dir = headers
            .iter()
            .position(|h| h.is_dir() && h.name == "./traces/7d/")
            .expect("bucket start marker");
        assert!(dir > 0);
        assert!(buckets[..dir].iter().all(|b| *b == "28"), "{buckets:?}");
        assert!(headers[dir..].iter().all(|h| h.bucket() == Some("7d")));
        assert!(headers[dir + 1..].iter().all(|h| h.trace_icao().is_some()));
    }
}
