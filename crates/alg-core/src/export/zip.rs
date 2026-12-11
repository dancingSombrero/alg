//! A minimal, deterministic zip writer (deflate, UTF-8 names, no zip64).
//!
//! Every entry gets the same modification time, so the same inputs give the
//! same bytes. Written here rather than taken from the `zip` crate, whose
//! current releases need a newer Rust than the workspace's MSRV (1.85).

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::{Error, Result};

/// One file in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveFile {
    /// Path inside the archive, `/`-separated.
    pub path: String,
    pub data: Vec<u8>,
}

const FLAG_UTF8: u16 = 1 << 11;
const DEFLATE: u16 = 8;
const VERSION: u16 = 20;

/// MS-DOS time and date of `t` in UTC, clamped to the format's 1980–2107 range.
fn dos_time(t: Timestamp) -> (u16, u16) {
    let dt = TimeZone::UTC.to_datetime(t);
    let year = dt.year().clamp(1980, 2107);
    let time = ((dt.hour() as u16) << 11) | ((dt.minute() as u16) << 5) | (dt.second() as u16 / 2);
    let date = (((year - 1980) as u16) << 9) | ((dt.month() as u16) << 5) | dt.day() as u16;
    (time, date)
}

/// Builds a zip archive of `files`, each deflated, all stamped `mtime`.
pub fn write_zip(files: &[ArchiveFile], mtime: Timestamp) -> Result<Vec<u8>> {
    if files.len() > usize::from(u16::MAX) {
        return Err(Error::Export("too many files for a zip".into()));
    }
    let (time, date) = dos_time(mtime);
    let mut out = Vec::new();
    let mut central = Vec::new();
    for f in files {
        let mut crc = flate2::Crc::new();
        crc.update(&f.data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&f.data)?;
        let packed = enc.finish()?;
        let name = f.path.as_bytes();
        let fits = |n: usize| u32::try_from(n).ok().filter(|&n| n < u32::MAX);
        let (Some(size), Some(csize), Some(offset), Ok(name_len)) = (
            fits(f.data.len()),
            fits(packed.len()),
            fits(out.len()),
            u16::try_from(name.len()),
        ) else {
            return Err(Error::Export(format!("{} is too large for a zip", f.path)));
        };
        let common = |b: &mut Vec<u8>| {
            for v in [VERSION, FLAG_UTF8, DEFLATE, time, date] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            for v in [crc.sum(), csize, size] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&name_len.to_le_bytes());
            b.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        };
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name);
        out.extend_from_slice(&packed);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&VERSION.to_le_bytes()); // made by
        common(&mut central);
        for v in [0u16, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes()); // comment, disk, internal attrs
        }
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let (Ok(cd_offset), Ok(cd_size)) = (u32::try_from(out.len()), u32::try_from(central.len()))
    else {
        return Err(Error::Export("archive too large for a zip".into()));
    };
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    let n = files.len() as u16;
    for v in [0u16, 0, n, n] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    Ok(out)
}

/// Reads back an archive written by [`write_zip`] (tests only): walks the
/// central directory, inflates each entry and checks its CRC.
#[cfg(test)]
pub fn read_zip(bytes: &[u8]) -> Vec<ArchiveFile> {
    use std::io::Read;
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let eocd = bytes.len() - 22;
    assert_eq!(u32_at(eocd), 0x0605_4b50);
    let n = u16_at(eocd + 10) as usize;
    let mut cd = u32_at(eocd + 16) as usize;
    let mut files = Vec::new();
    for _ in 0..n {
        assert_eq!(u32_at(cd), 0x0201_4b50);
        let crc = u32_at(cd + 16);
        let csize = u32_at(cd + 20) as usize;
        let name_len = u16_at(cd + 28) as usize;
        let offset = u32_at(cd + 42) as usize;
        let path = String::from_utf8(bytes[cd + 46..cd + 46 + name_len].to_vec()).unwrap();
        assert_eq!(u32_at(offset), 0x0403_4b50);
        let start = offset + 30 + u16_at(offset + 26) as usize + u16_at(offset + 28) as usize;
        let mut data = Vec::new();
        flate2::read::DeflateDecoder::new(&bytes[start..start + csize])
            .read_to_end(&mut data)
            .unwrap();
        let mut c = flate2::Crc::new();
        c.update(&data);
        assert_eq!(c.sum(), crc, "{path}");
        files.push(ArchiveFile { path, data });
        cd += 46 + name_len;
    }
    files
}
