//! The full-download fallback: stream the release from the start, walk every tar
//! header, keep only the wanted member, and stop once past the target bucket.
//! Nothing but that member is kept; the archive never touches the disk.

use std::collections::BTreeMap;

use super::archive::Archive;
use super::index::Bucket;
use super::tar::{BLOCK, parse_header};
use crate::{Error, Result};

#[derive(Debug)]
enum State {
    Header,
    Skip(u64),
    Capture { left: u64, pad: u64 },
}

/// A tar walker fed with consecutive chunks of the archive.
#[derive(Debug)]
pub struct StreamWalker {
    target: String,
    want: String,
    pos: u64,
    pending: Vec<u8>,
    state: State,
    start: Option<u64>,
    end: Option<u64>,
    members: BTreeMap<String, (u64, u64)>,
    found: Option<Vec<u8>>,
    done: bool,
}

impl StreamWalker {
    pub fn new(target: &str, want: &str) -> Self {
        Self {
            target: target.to_owned(),
            want: want.to_owned(),
            pos: 0,
            pending: Vec::new(),
            state: State::Header,
            start: None,
            end: None,
            members: BTreeMap::new(),
            found: None,
            done: false,
        }
    }

    /// Whether the walk is finished (past the bucket, or at the end of the archive).
    pub fn done(&self) -> bool {
        self.done
    }

    /// Feeds the next chunk.
    pub fn feed(&mut self, mut chunk: &[u8]) -> Result<()> {
        while !chunk.is_empty() && !self.done {
            match &mut self.state {
                State::Header => {
                    let need = BLOCK as usize - self.pending.len();
                    let take = need.min(chunk.len());
                    self.pending.extend_from_slice(&chunk[..take]);
                    chunk = &chunk[take..];
                    if self.pending.len() < BLOCK as usize {
                        continue;
                    }
                    let block = std::mem::take(&mut self.pending);
                    let at = self.pos;
                    self.pos += BLOCK;
                    if block.iter().all(|&b| b == 0) {
                        self.finish(at);
                        continue;
                    }
                    let h = parse_header(&block, at)
                        .ok_or_else(|| Error::Layout(format!("invalid tar header at {at}")))?;
                    let padded = h.size.div_ceil(BLOCK) * BLOCK;
                    if h.bucket() == Some(self.target.as_str()) {
                        self.start.get_or_insert(at);
                        if let Some(icao) = h.trace_icao() {
                            let icao = icao.to_ascii_lowercase();
                            self.members.insert(icao.clone(), (h.data_offset(), h.size));
                            if icao == self.want {
                                self.found = Some(Vec::with_capacity(h.size as usize));
                                self.state = State::Capture {
                                    left: h.size,
                                    pad: padded - h.size,
                                };
                                continue;
                            }
                        }
                    } else if self.start.is_some() {
                        self.finish(at);
                        continue;
                    }
                    self.state = State::Skip(padded);
                }
                State::Skip(n) => {
                    let take = (*n).min(chunk.len() as u64);
                    *n -= take;
                    self.pos += take;
                    chunk = &chunk[take as usize..];
                    if *n == 0 {
                        self.state = State::Header;
                    }
                }
                State::Capture { left, pad } => {
                    let take = (*left).min(chunk.len() as u64);
                    self.found
                        .as_mut()
                        .expect("capturing")
                        .extend_from_slice(&chunk[..take as usize]);
                    *left -= take;
                    self.pos += take;
                    chunk = &chunk[take as usize..];
                    if *left == 0 {
                        self.state = State::Skip(*pad);
                    }
                }
            }
        }
        if let State::Skip(0) = self.state {
            self.state = State::Header;
        }
        Ok(())
    }

    fn finish(&mut self, at: u64) {
        if self.start.is_some() {
            self.end.get_or_insert(at);
        }
        self.done = true;
    }

    /// Ends the walk at the end of the stream. Returns the member data, if found,
    /// and the bucket, if it was entered.
    pub fn finish_stream(self) -> Result<(Option<Vec<u8>>, Option<Bucket>)> {
        if let State::Capture { .. } = self.state {
            return Err(Error::Retrieval(
                "archive ended inside the wanted member".into(),
            ));
        }
        let end = self.end.unwrap_or(self.pos);
        let bucket = self.start.map(|start| Bucket {
            start,
            end,
            members: self.members,
        });
        Ok((self.found, bucket))
    }
}

/// Streams `archive` through a [`StreamWalker`].
pub async fn stream_extract(
    archive: &Archive,
    target: &str,
    want: &str,
) -> Result<(Option<Vec<u8>>, Option<Bucket>)> {
    let mut w = StreamWalker::new(target, want);
    'parts: for i in 0..archive.part_count() {
        let mut s = archive.stream_part(i).await?;
        while let Some(chunk) = s.chunk().await? {
            w.feed(&chunk)?;
            if w.done() {
                break 'parts;
            }
        }
    }
    w.finish_stream()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retrieval::tar::make_header;

    fn member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
        out.extend_from_slice(&make_header(name, data.len() as u64, b'0'));
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }

    fn sample() -> (Vec<u8>, Vec<u8>) {
        let want: Vec<u8> = (0..1500u32).map(|i| (i % 251) as u8).collect();
        let mut t = Vec::new();
        member(&mut t, "./heatmap/1.bin.ttf", &[7; 3000]);
        t.extend_from_slice(&make_header("./traces/7c/", 0, b'5'));
        member(&mut t, "./traces/7c/trace_full_aaaa7c.json", b"x");
        t.extend_from_slice(&make_header("./traces/7d/", 0, b'5'));
        member(&mut t, "./traces/7d/trace_full_bbbb7d.json", &[1; 700]);
        member(&mut t, "./traces/7d/trace_full_a4417d.json", &want);
        member(&mut t, "./traces/7d/trace_full_~2b747d.json", b"");
        member(&mut t, "./traces/7e/trace_full_cccc7e.json", b"y");
        t.extend_from_slice(&[0; 1024]);
        (t, want)
    }

    #[test]
    fn finds_member_with_any_chunking() {
        let (tar, want) = sample();
        for chunk in [1, 7, 512, 1000, tar.len()] {
            let mut w = StreamWalker::new("7d", "a4417d");
            for c in tar.chunks(chunk) {
                w.feed(c).unwrap();
                if w.done() {
                    break;
                }
            }
            assert!(w.done(), "chunk {chunk}");
            let (data, bucket) = w.finish_stream().unwrap();
            assert_eq!(data.as_deref(), Some(&want[..]), "chunk {chunk}");
            let b = bucket.unwrap();
            assert_eq!(b.members.len(), 3);
            assert!(b.members.contains_key("~2b747d"));
            let (off, size) = b.members["a4417d"];
            assert_eq!(&tar[off as usize..(off + size) as usize], &want[..]);
            let dir =
                parse_header(&tar[b.start as usize..b.start as usize + 512], b.start).unwrap();
            assert_eq!(dir.name, "./traces/7d/");
            let next = parse_header(&tar[b.end as usize..b.end as usize + 512], b.end).unwrap();
            assert_eq!(next.bucket(), Some("7e"));
        }
    }

    #[test]
    fn absent_member_and_absent_bucket() {
        let (tar, _) = sample();
        let mut w = StreamWalker::new("7d", "dddd7d");
        w.feed(&tar).unwrap();
        let (data, bucket) = w.finish_stream().unwrap();
        assert!(data.is_none());
        assert_eq!(bucket.unwrap().members.len(), 3);

        let mut w = StreamWalker::new("00", "000000");
        w.feed(&tar).unwrap();
        assert!(w.done()); // reached the end-of-archive blocks
        assert_eq!(w.finish_stream().unwrap(), (None, None));
    }

    #[test]
    fn garbage_is_a_layout_error() {
        let mut w = StreamWalker::new("7d", "a4417d");
        let err = w.feed(&[1u8; 512]).unwrap_err();
        assert!(matches!(err, Error::Layout(_)), "{err}");
    }
}
