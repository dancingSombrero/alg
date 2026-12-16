//! Rendering a standalone report page with headless Edge or Chrome, driven
//! over the DevTools protocol, as `npm run report` does (P3): load the page,
//! wait for `data-ready`, then either print it (`Page.printToPDF` on Letter
//! with 0.4 in margins, backgrounds and no browser header or footer, so the
//! page's own CSS page numbers apply) or collect the map tiles it loaded, to
//! embed in a saved HTML page. Chromium is also WebView2's engine, so the
//! output matches the page the app shows.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

const START_TIMEOUT: Duration = Duration::from_secs(30);
const READY_TIMEOUT: Duration = Duration::from_secs(90);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);
const MARGIN_IN: f64 = 0.4;

/// How the render went.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Printed {
    /// Some map tiles did not load in time; the maps have gaps.
    pub tiles_incomplete: bool,
}

/// OSM tiles by `z/x/y`, base64 PNG, as the page's `alg-tiles` block holds them.
pub type TileSet = BTreeMap<String, String>;

const TILE_PREFIX: &str = "https://tile.openstreetmap.org/";

/// Candidate browsers, in order: `$ALG_BROWSER`, else Edge, then Chrome or
/// Chromium in their usual places.
pub fn browsers() -> Vec<PathBuf> {
    if let Some(b) = std::env::var_os("ALG_BROWSER").filter(|b| !b.is_empty()) {
        return vec![PathBuf::from(b)];
    }
    let env_dir =
        |k: &str, d: &str| std::env::var_os(k).map_or_else(|| PathBuf::from(d), PathBuf::from);
    let pf = env_dir("ProgramFiles", r"C:\Program Files");
    let pf86 = env_dir("ProgramFiles(x86)", r"C:\Program Files (x86)");
    let mut c = vec![
        pf86.join(r"Microsoft\Edge\Application\msedge.exe"),
        pf.join(r"Microsoft\Edge\Application\msedge.exe"),
        pf.join(r"Google\Chrome\Application\chrome.exe"),
        pf86.join(r"Google\Chrome\Application\chrome.exe"),
    ];
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        c.push(PathBuf::from(l).join(r"Google\Chrome\Application\chrome.exe"));
    }
    c.extend(
        [
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/usr/bin/microsoft-edge",
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ]
        .map(PathBuf::from),
    );
    c.retain(|p| p.is_file());
    c
}

/// Prints the page at `html` (a standalone report file) to `pdf`. `work` is
/// a scratch directory for the browser profiles.
pub fn print(html: &Path, pdf: &Path, work: &Path, user_agent: &str) -> Result<Printed, String> {
    with_page(html, work, user_agent, |b, session, printed| {
        b.print_pdf(session, pdf)?;
        Ok(printed)
    })
}

/// Renders the page at `html` and returns the OSM tiles its maps loaded.
pub fn capture_tiles(
    html: &Path,
    work: &Path,
    user_agent: &str,
) -> Result<(TileSet, Printed), String> {
    with_page(html, work, user_agent, |b, session, printed| {
        Ok((b.tiles(session)?, printed))
    })
}

/// `z/x/y` of an OSM tile URL.
fn tile_key(url: &str) -> Option<String> {
    let path = url.strip_prefix(TILE_PREFIX)?.strip_suffix(".png")?;
    let parts: Vec<&str> = path.split('/').collect();
    let ok = parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()));
    ok.then(|| path.to_string())
}

/// Starts a browser, opens the page and waits until it is ready, then runs `f`.
fn with_page<T>(
    html: &Path,
    work: &Path,
    user_agent: &str,
    f: impl FnOnce(&mut Browser, &str, Printed) -> Result<T, String>,
) -> Result<T, String> {
    let candidates = browsers();
    if candidates.is_empty() {
        return Err(
            "making a PDF needs Microsoft Edge or Google Chrome, and neither was found. Save HTML \
             instead and print it from your browser, or set ALG_BROWSER to a Chromium browser"
                .into(),
        );
    }
    let mut errors = Vec::new();
    for (i, b) in candidates.iter().enumerate() {
        match Browser::launch(b, &work.join(format!("profile-{i}"))) {
            Ok(mut browser) => {
                let r = browser
                    .open(html, user_agent)
                    .and_then(|(session, printed)| f(&mut browser, &session, printed));
                browser.stop();
                return r;
            }
            // Some installs hand off to a running instance and exit at once.
            Err(e) => errors.push(format!("{}: {e}", b.display())),
        }
    }
    Err(format!(
        "no browser could be started headless ({})",
        errors.join("; ")
    ))
}

struct Browser {
    child: Child,
    ws: WebSocket<TcpStream>,
    next: u64,
    /// Events that arrived while waiting for answers.
    events: Vec<Value>,
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

impl Browser {
    fn launch(exe: &Path, profile: &Path) -> Result<Self, String> {
        let mut cmd = Command::new(exe);
        cmd.args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-mode",
            // Edge otherwise relaunches itself under a compatibility layer:
            // a second headless browser on the same profile that is never
            // closed. Chrome ignores the flag.
            "--edge-skip-compat-layer-relaunch",
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (tx, rx) = mpsc::channel();
        // Drains stderr to the end, so the browser never blocks on it, and
        // sends the DevTools address once it appears.
        std::thread::spawn(move || {
            let mut tx = Some(tx);
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(url) = line.strip_prefix("DevTools listening on ") {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(url.trim().to_string());
                    }
                }
            }
        });
        let Ok(url) = rx.recv_timeout(START_TIMEOUT) else {
            kill(&mut child);
            return Err("it did not start".into());
        };
        match connect(&url) {
            Ok(ws) => Ok(Self {
                child,
                ws,
                next: 1,
                events: Vec::new(),
            }),
            Err(e) => {
                kill(&mut child);
                Err(e)
            }
        }
    }

    /// Sends a DevTools command and waits for its answer, skipping events.
    fn send(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let fail = |e: tungstenite::Error| format!("{method}: {e}");
        self.ws.send(Message::text(msg.to_string())).map_err(fail)?;
        loop {
            let Message::Text(t) = self.ws.read().map_err(fail)? else {
                continue;
            };
            let v: Value = serde_json::from_str(t.as_str()).map_err(|e| e.to_string())?;
            if v["id"].as_u64() != Some(id) {
                if v.get("method").is_some() {
                    self.events.push(v);
                }
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(format!(
                    "{method}: {}",
                    e["message"].as_str().unwrap_or("failed")
                ));
            }
            return Ok(v["result"].clone());
        }
    }

    fn eval(&mut self, expr: &str, session: &str) -> Result<Value, String> {
        let r = self.send(
            "Runtime.evaluate",
            json!({ "expression": expr, "returnByValue": true }),
            Some(session),
        )?;
        Ok(r["result"]["value"].clone())
    }

    /// Opens the page in a new target and waits for `data-ready`; returns
    /// the target's session.
    fn open(&mut self, html: &Path, user_agent: &str) -> Result<(String, Printed), String> {
        let r = self.send("Target.createTarget", json!({ "url": "about:blank" }), None)?;
        let target = r["targetId"].as_str().ok_or("no target")?.to_string();
        let r = self.send(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
            None,
        )?;
        let session = r["sessionId"].as_str().ok_or("no session")?.to_string();
        // OpenStreetMap's tile policy asks for an identifying User-Agent.
        self.send(
            "Network.setUserAgentOverride",
            json!({ "userAgent": user_agent }),
            Some(&session),
        )?;
        self.send("Network.enable", json!({}), Some(&session))?;
        let url = url::Url::from_file_path(html).map_err(|()| "bad report path".to_string())?;
        self.send(
            "Page.navigate",
            json!({ "url": url.as_str() }),
            Some(&session),
        )?;
        let deadline = Instant::now() + READY_TIMEOUT;
        let ready = loop {
            let v = self.eval(
                "document.body ? document.body.dataset.ready || '' : ''",
                &session,
            )?;
            let v = v.as_str().unwrap_or_default().to_string();
            if !v.is_empty() || Instant::now() >= deadline {
                break v;
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        match ready.as_str() {
            "1" => {}
            "error" => return Err("the report page could not read its data".into()),
            _ => return Err("the report page did not finish rendering in time".into()),
        }
        let tiles = self.eval(
            "[...document.querySelectorAll('.map')].map(m => m.dataset.tiles || '')",
            &session,
        )?;
        let tiles_incomplete = tiles
            .as_array()
            .is_some_and(|a| a.iter().any(|t| t == "incomplete"));
        Ok((session, Printed { tiles_incomplete }))
    }

    /// The OSM tiles the page loaded (Network events since `open`).
    fn tiles(&mut self, session: &str) -> Result<TileSet, String> {
        let requests: Vec<(String, String)> = self
            .events
            .iter()
            .filter(|e| e["method"] == "Network.responseReceived")
            .filter(|e| e["params"]["response"]["status"].as_u64() == Some(200))
            .filter_map(|e| {
                let key = tile_key(e["params"]["response"]["url"].as_str()?)?;
                Some((key, e["params"]["requestId"].as_str()?.to_string()))
            })
            .collect();
        let mut tiles = TileSet::new();
        for (key, id) in requests {
            let r = self.send(
                "Network.getResponseBody",
                json!({ "requestId": id }),
                Some(session),
            )?;
            let body = r["body"].as_str().unwrap_or_default();
            let png = if r["base64Encoded"].as_bool() == Some(true) {
                body.to_string()
            } else {
                base64::engine::general_purpose::STANDARD.encode(body)
            };
            tiles.insert(key, png);
        }
        Ok(tiles)
    }

    fn print_pdf(&mut self, session: &str, pdf: &Path) -> Result<(), String> {
        let r = self.send(
            "Page.printToPDF",
            json!({
                "printBackground": true,
                "paperWidth": 8.5,
                "paperHeight": 11.0,
                "marginTop": MARGIN_IN,
                "marginBottom": MARGIN_IN,
                "marginLeft": MARGIN_IN,
                "marginRight": MARGIN_IN,
            }),
            Some(session),
        )?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().ok_or("no PDF data")?)
            .map_err(|e| e.to_string())?;
        crate::commands::save_file(pdf, &data)
    }

    /// Closes the browser with `Browser.close`, then waits for it to exit,
    /// killing it only as a fallback: a killed browser's helper processes can
    /// outlive it and keep the profile locked.
    fn stop(mut self) {
        let _ = self.send("Browser.close", json!({}), None);
        let _ = self.ws.close(None);
        let deadline = Instant::now() + EXIT_TIMEOUT;
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        kill(&mut self.child);
    }
}

fn connect(url: &str) -> Result<WebSocket<TcpStream>, String> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    let addr = parsed
        .socket_addrs(|| None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
        .ok_or("no DevTools address")?;
    let stream = TcpStream::connect_timeout(&addr, START_TIMEOUT).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|e| e.to_string())?;
    // A combined report with several maps is a few MB of base64.
    let config = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(512 << 20))
        .max_frame_size(Some(512 << 20));
    let (ws, _) = tungstenite::client::client_with_config(url, stream, Some(config))
        .map_err(|e| e.to_string())?;
    Ok(ws)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_keys() {
        assert_eq!(
            tile_key("https://tile.openstreetmap.org/10/277/429.png").as_deref(),
            Some("10/277/429")
        );
        assert_eq!(tile_key("https://tile.openstreetmap.org/10/277.png"), None);
        assert_eq!(tile_key("https://example.org/10/277/429.png"), None);
        assert_eq!(tile_key("https://tile.openstreetmap.org/a/b/c.png"), None);
    }

    #[test]
    fn browsers_lists_only_existing_files() {
        assert!(browsers().iter().all(|p| p.is_file()));
    }

    /// Prints a tiny page with the installed browser (opt-in: needs Edge or
    /// Chrome).
    #[test]
    #[ignore]
    fn prints_a_page() {
        let dir = std::env::temp_dir().join(format!("alg-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let html = dir.join("page.html");
        std::fs::write(
            &html,
            "<html><body><p>hello</p><script>document.body.dataset.ready='1'</script></body></html>",
        )
        .unwrap();
        let pdf = dir.join("out.pdf");
        let r = print(&html, &pdf, &dir, "alg-test").unwrap();
        assert!(!r.tiles_incomplete);
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
        // The browser has really gone: nothing holds its profile.
        std::thread::sleep(Duration::from_secs(1));
        std::fs::remove_dir_all(&dir).expect("the browser still holds its profile");
    }
}
