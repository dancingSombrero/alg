//! An in-process HTTP/1.1 server for offline tests: static files with Range and
//! `If-None-Match` support, redirects to "signed" URLs whose token can be expired,
//! injected failures, and a request log.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub struct File {
    pub body: Arc<Vec<u8>>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Logged {
    pub method: String,
    pub path: String,
    pub range: Option<String>,
    pub if_none_match: Option<String>,
}

#[derive(Debug, Default)]
pub struct State {
    pub files: HashMap<String, File>,
    /// path → target path; answered with a 302 to `<target>?tok=<token>`.
    pub redirects: HashMap<String, String>,
    /// Paths that need `?tok=<token>`; others get 403.
    pub signed: HashSet<String>,
    pub token: u32,
    /// Statuses to answer with, in order, before serving a path normally.
    pub fail: HashMap<String, VecDeque<u16>>,
    pub log: Vec<Logged>,
}

/// A response body: the file and the byte range to send.
type BodySlice = (Arc<Vec<u8>>, usize, usize);

pub struct TestServer {
    pub base: String,
    pub state: Arc<Mutex<State>>,
}

impl TestServer {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let (st, b) = (state.clone(), base.clone());
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (st, b) = (st.clone(), b.clone());
                tokio::spawn(async move {
                    let _ = handle(sock, st, b).await;
                });
            }
        });
        Self { base, state }
    }

    pub fn file(&self, path: &str, body: Vec<u8>, etag: Option<&str>) {
        self.state.lock().unwrap().files.insert(
            path.to_owned(),
            File {
                body: Arc::new(body),
                etag: etag.map(str::to_owned),
            },
        );
    }

    /// Serves `body` at a signed path, reached by a redirect from `path`.
    pub fn signed_file(&self, path: &str, signed_path: &str, body: Vec<u8>, etag: &str) {
        self.file(signed_path, body, Some(etag));
        let mut s = self.state.lock().unwrap();
        s.redirects.insert(path.to_owned(), signed_path.to_owned());
        s.signed.insert(signed_path.to_owned());
    }

    pub fn fail(&self, path: &str, statuses: &[u16]) {
        self.state
            .lock()
            .unwrap()
            .fail
            .entry(path.to_owned())
            .or_default()
            .extend(statuses);
    }

    /// Invalidates every signed URL handed out so far.
    pub fn expire_signatures(&self) {
        self.state.lock().unwrap().token += 1;
    }

    pub fn log(&self) -> Vec<Logged> {
        self.state.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.state.lock().unwrap().log.clear();
    }
}

async fn handle(
    mut sock: TcpStream,
    state: Arc<Mutex<State>>,
    base: String,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_owned();
    let target = first.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();

    let (head_bytes, body): (String, Option<BodySlice>) = {
        let mut s = state.lock().unwrap();
        s.log.push(Logged {
            method: method.clone(),
            path: path.to_owned(),
            range: headers.get("range").cloned(),
            if_none_match: headers.get("if-none-match").cloned(),
        });
        let status_only = |code: u16| {
            (
                format!(
                    "HTTP/1.1 {code} X\r\nretry-after: 0\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                ),
                None,
            )
        };
        if let Some(code) = s.fail.get_mut(path).and_then(VecDeque::pop_front) {
            status_only(code)
        } else if let Some(to) = s.redirects.get(path) {
            (
                format!(
                    "HTTP/1.1 302 Found\r\nlocation: {base}{to}?tok={}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    s.token
                ),
                None,
            )
        } else if s.signed.contains(path) && query != format!("tok={}", s.token) {
            status_only(403)
        } else if let Some(f) = s.files.get(path) {
            let total = f.body.len();
            let etag_line = f
                .etag
                .as_ref()
                .map(|e| format!("etag: {e}\r\n"))
                .unwrap_or_default();
            if f.etag.is_some() && headers.get("if-none-match") == f.etag.as_ref() {
                (
                    format!("HTTP/1.1 304 Not Modified\r\n{etag_line}connection: close\r\n\r\n"),
                    None,
                )
            } else if let Some(r) = headers.get("range") {
                let spec = r.trim_start_matches("bytes=");
                let (a, b) = spec.split_once('-').unwrap_or((spec, ""));
                let a: usize = a.parse().unwrap_or(0);
                let b: usize = b
                    .parse()
                    .map_or(total.saturating_sub(1), |b: usize| b.min(total - 1));
                if a >= total || b < a {
                    status_only(416)
                } else {
                    (
                        format!(
                            "HTTP/1.1 206 Partial Content\r\n{etag_line}content-range: bytes {a}-{b}/{total}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            b - a + 1
                        ),
                        Some((f.body.clone(), a, b + 1)),
                    )
                }
            } else {
                (
                    format!(
                        "HTTP/1.1 200 OK\r\n{etag_line}content-length: {total}\r\nconnection: close\r\n\r\n"
                    ),
                    Some((f.body.clone(), 0, total)),
                )
            }
        } else {
            status_only(404)
        }
    };
    sock.write_all(head_bytes.as_bytes()).await?;
    if method != "HEAD" {
        if let Some((body, a, b)) = body {
            sock.write_all(&body[a..b]).await?;
        }
    }
    sock.shutdown().await
}
