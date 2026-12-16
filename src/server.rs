//! Minimal localhost HTTP server (std only) that serves the UI and a small
//! JSON API: `/api/scan`, `/api/browse`, `/api/export.svg`, plus the desktop
//! helpers `/api/caps`, `/api/ping`, `/api/pick`.
//!
//! In desktop mode every request must carry a per-launch random token (passed
//! once in the URL, then kept in a `HttpOnly; SameSite=Strict` cookie).

use crate::desktop;
use crate::json::{arr, esc, model_json};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const INDEX_HTML: &str = include_str!("../assets/index.html");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Plain server; optionally open a tab in the default browser. No token.
    Browser { open: bool },
    /// Standalone app window (falls back to the default browser if none is found). Token-protected.
    Desktop,
}

pub struct Config {
    pub port: u16,
    pub initial: Option<String>,
    pub mode: Mode,
}

pub(crate) struct Shared {
    token: Option<String>,
    native_pick: bool,
    desktop: bool,
    start: Instant,
    /// Milliseconds since `start` of the last UI heartbeat, plus one (0 = never seen).
    last_ping: AtomicU64,
}

impl Shared {
    fn new(token: Option<String>, desktop: bool) -> Shared {
        Shared { token, native_pick: desktop::picker_available(), desktop, start: Instant::now(), last_ping: AtomicU64::new(0) }
    }
    fn ping(&self) {
        self.last_ping.store(self.start.elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
    }
    /// Time since the last heartbeat, if any was ever received.
    fn since_ping(&self) -> Option<Duration> {
        match self.last_ping.load(Ordering::Relaxed) {
            0 => None,
            v => Some(self.start.elapsed().saturating_sub(Duration::from_millis(v - 1))),
        }
    }
}

pub(crate) fn bind(port: u16) -> io::Result<(TcpListener, u16)> {
    for p in port..port.saturating_add(20) {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) {
            let actual = l.local_addr().map(|a| a.port()).unwrap_or(p);
            return Ok((l, actual));
        }
    }
    Err(io::Error::new(io::ErrorKind::AddrInUse, format!("no free port in {port}..{}", port.saturating_add(20))))
}

pub(crate) fn run(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming().flatten() {
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || {
            let _ = handle(stream, &sh);
        });
    }
}

fn make_url(port: u16, initial: Option<&str>, token: Option<&str>) -> String {
    let mut query: Vec<String> = Vec::new();
    if let Some(p) = initial {
        query.push(format!("path={}", url_encode(p)));
    }
    if let Some(t) = token {
        query.push(format!("t={t}"));
    }
    let mut url = format!("http://127.0.0.1:{port}/");
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    url
}

/// Starts a token-protected server on a background thread and returns the URL
/// (token included) to load. For embedding the UI in a native webview window.
pub fn start(port: u16, initial: Option<String>) -> io::Result<String> {
    let (listener, bound) = bind(port)?;
    let token = random_token();
    let url = make_url(bound, initial.as_deref(), Some(&token));
    let shared = Arc::new(Shared::new(Some(token), true));
    std::thread::spawn(move || run(listener, shared));
    Ok(url)
}

pub fn serve(cfg: Config) -> io::Result<()> {
    let (listener, bound) = bind(cfg.port)?;
    let desktop_mode = cfg.mode == Mode::Desktop;
    let token = desktop_mode.then(random_token);
    let shared = Arc::new(Shared::new(token.clone(), desktop_mode));
    let url = make_url(bound, cfg.initial.as_deref(), token.as_deref());

    match cfg.mode {
        Mode::Browser { open } => {
            println!("UMLScope is running at {url}\nPress Ctrl+C to stop.");
            if open {
                open_browser(&url);
            }
        }
        Mode::Desktop => match desktop::launch_app(&url) {
            Ok(child) => {
                println!("UMLScope is running on port {bound}. Close its window to quit.");
                let sh = Arc::clone(&shared);
                std::thread::spawn(move || watch_window(child, sh));
            }
            Err(e) => {
                println!("note: {e}\nOpening your default browser instead.\nUMLScope is running at {url}\nPress Ctrl+C to stop.");
                open_browser(&url);
            }
        },
    }
    run(listener, shared);
    Ok(())
}

/// Exit when the app window closes. If the browser handed our window to an
/// already-running instance (the child exits at once), fall back to the UI heartbeat.
fn watch_window(mut child: std::process::Child, sh: Arc<Shared>) {
    let t0 = Instant::now();
    let _ = child.wait();
    if t0.elapsed() > Duration::from_secs(3) {
        std::process::exit(0);
    }
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let gone = match sh.since_ping() {
            Some(age) => age > Duration::from_secs(120),
            None => t0.elapsed() > Duration::from_secs(180),
        };
        if gone {
            std::process::exit(0);
        }
    }
}

fn random_token() -> String {
    let mut b = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok();
    if !ok {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for (i, chunk) in b.chunks_mut(8).enumerate() {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(nanos);
            h.write_u32(std::process::id());
            h.write_usize(i);
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn open_browser(url: &str) {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    host: String,
    cookie: String,
    /// True if the request carried `X-UMLScope`: a header a cross-site page cannot add without a CORS preflight.
    custom_header: bool,
}

fn read_request(stream: &mut TcpStream) -> Result<Request, (u16, &'static str)> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        let n = stream.read(&mut tmp).map_err(|_| (400, "read error"))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buf.len() > 16 * 1024 {
            return Err((431, "headers too large"));
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let mut lines = text.lines();
    let first = lines.next().ok_or((400, "empty request"))?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/");
    let (mut host, mut cookie, mut custom_header) = (String::new(), String::new(), false);
    for l in lines.take_while(|l| !l.is_empty()) {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        if k.eq_ignore_ascii_case("host") {
            host = v.to_string();
        } else if k.eq_ignore_ascii_case("cookie") {
            cookie = v.to_string();
        } else if k.eq_ignore_ascii_case("x-umlscope") {
            custom_header = true;
        }
    }
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    let query = q
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (url_decode(k), url_decode(v))
        })
        .collect();
    Ok(Request { method, path: path.to_string(), query, host, cookie, custom_header })
}

fn handle(mut stream: TcpStream, sh: &Shared) -> io::Result<()> {
    let req = match read_request(&mut stream) {
        Ok(r) => r,
        Err((code, msg)) => return respond(&mut stream, code, "text/plain", msg.as_bytes(), &[]),
    };
    // DNS-rebinding guard: only answer for loopback host names.
    let hostname = req.host.rsplit_once(':').map(|x| x.0).unwrap_or(&req.host);
    if !matches!(hostname, "127.0.0.1" | "localhost" | "[::1]") {
        return respond(&mut stream, 403, "text/plain", b"forbidden host", &[]);
    }
    if req.method != "GET" {
        return respond(&mut stream, 405, "text/plain", b"method not allowed", &[]);
    }
    let param = |k: &str| req.query.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()).unwrap_or("");

    let mut cookie_hdr: Option<String> = None;
    if let Some(tok) = &sh.token {
        let via_query = ct_eq(param("t"), tok);
        let want = format!("umls={tok}");
        let via_cookie = req.cookie.split(';').any(|c| ct_eq(c.trim(), &want));
        if !(via_query || via_cookie) {
            return respond(&mut stream, 403, "text/plain", b"missing or wrong access token", &[]);
        }
        if via_query && !via_cookie {
            cookie_hdr = Some(format!("{want}; Path=/; HttpOnly; SameSite=Strict"));
        }
    }
    let mut extra: Vec<(&str, &str)> = Vec::new();
    if let Some(c) = &cookie_hdr {
        extra.push(("Set-Cookie", c));
    }
    let needs_header = matches!(req.path.as_str(), "/api/ping" | "/api/pick");
    if needs_header && !req.custom_header {
        return respond(&mut stream, 403, "application/json", b"{\"error\":\"missing X-UMLScope header\"}", &[]);
    }

    match req.path.as_str() {
        "/" | "/index.html" => respond(&mut stream, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes(), &extra),
        "/api/caps" => {
            let body = format!("{{\"desktop\":{},\"nativePick\":{}}}", sh.desktop, sh.native_pick);
            respond(&mut stream, 200, "application/json", body.as_bytes(), &extra)
        }
        "/api/ping" => {
            sh.ping();
            respond(&mut stream, 200, "application/json", b"{\"ok\":true}", &extra)
        }
        "/api/pick" => {
            let start = canonical_dir(param("path")).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            match desktop::pick_folder(&start) {
                Ok(Some(p)) => respond(&mut stream, 200, "application/json", format!("{{\"path\":{}}}", esc(&p)).as_bytes(), &extra),
                Ok(None) => respond(&mut stream, 200, "application/json", b"{\"path\":null}", &extra),
                Err(e) => respond(&mut stream, 400, "application/json", format!("{{\"error\":{}}}", esc(&e)).as_bytes(), &extra),
            }
        }
        "/api/scan" => {
            let body = scan_json(param("path"), param("deps") != "0", param("backend"));
            match body {
                Ok(b) => respond(&mut stream, 200, "application/json", b.as_bytes(), &extra),
                Err(e) => respond(&mut stream, 400, "application/json", format!("{{\"error\":{}}}", esc(&e)).as_bytes(), &extra),
            }
        }
        "/api/browse" => match browse_json(param("path")) {
            Ok(b) => respond(&mut stream, 200, "application/json", b.as_bytes(), &extra),
            Err(e) => respond(&mut stream, 400, "application/json", format!("{{\"error\":{}}}", esc(&e)).as_bytes(), &extra),
        },
        "/api/export.svg" => match canonical_dir(param("path")).and_then(|p| {
            let opts = options(param("deps") != "0", param("backend"))?;
            std::panic::catch_unwind(|| crate::generate_with(&p, &opts))
                .map_err(|_| "internal error while parsing".to_string())?
                .map_err(|e| e.to_string())
        }) {
            Ok(out) => {
                extra.push(("Content-Disposition", "attachment; filename=\"uml.svg\""));
                respond(&mut stream, 200, "image/svg+xml", out.svg.as_bytes(), &extra)
            }
            Err(e) => respond(&mut stream, 400, "text/plain", e.as_bytes(), &extra),
        },
        _ => respond(&mut stream, 404, "text/plain", b"not found", &[]),
    }
}

pub(crate) fn canonical_dir(p: &str) -> Result<PathBuf, String> {
    if p.trim().is_empty() {
        return Err("no path given".into());
    }
    let pb = PathBuf::from(expand_home(p.trim()));
    let c = pb.canonicalize().map_err(|e| format!("{}: {}", pb.display(), e))?;
    if !c.is_dir() {
        return Err(format!("{} is not a directory", c.display()));
    }
    Ok(c)
}

fn expand_home(p: &str) -> String {
    if let Some(rest) = p.strip_prefix('~') {
        if let Some(h) = home_dir() {
            return format!("{}{}", h.display(), rest);
        }
    }
    p.to_string()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

fn options(deps: bool, backend: &str) -> Result<crate::Options, String> {
    let backend = crate::Backend::parse(backend).ok_or_else(|| format!("unknown backend '{backend}'"))?;
    Ok(crate::Options { dependencies: deps, backend })
}

fn scan_json(path: &str, deps: bool, backend: &str) -> Result<String, String> {
    let root = canonical_dir(path)?;
    let opts = options(deps, backend)?;
    let t = Instant::now();
    let out = std::panic::catch_unwind(|| crate::generate_with(&root, &opts))
        .map_err(|_| "internal error while parsing this directory".to_string())?
        .map_err(|e| e.to_string())?;
    let extra = [
        ("root", esc(&root.to_string_lossy())),
        ("ms", t.elapsed().as_millis().to_string()),
    ];
    Ok(model_json(&out.diagram, &out.layout, Some(&out.svg), &extra))
}

fn browse_json(path: &str) -> Result<String, String> {
    let start = if path.trim().is_empty() {
        home_dir().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"))
    } else {
        PathBuf::from(expand_home(path.trim()))
    };
    let dir = start.canonicalize().map_err(|e| format!("{}: {}", start.display(), e))?;
    if !dir.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    let exts: Vec<&str> = crate::parser::registry().iter().flat_map(|p| p.extensions().iter().copied()).collect();
    let mut dirs: Vec<String> = vec![];
    let mut sources = 0usize;
    for e in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !name.starts_with('.') {
                dirs.push(name);
            }
        } else if Path::new(&name)
            .extension()
            .and_then(|x| x.to_str())
            .map_or(false, |x| exts.contains(&x.to_ascii_lowercase().as_str()))
        {
            sources += 1;
        }
    }
    dirs.sort_by_key(|d| d.to_lowercase());
    dirs.truncate(1000);
    let parent = dir.parent().map(|p| esc(&p.to_string_lossy())).unwrap_or_else(|| "null".into());
    Ok(format!(
        "{{\"path\":{},\"parent\":{},\"dirs\":{},\"sources\":{}}}",
        esc(&dir.to_string_lossy()),
        parent,
        arr(dirs.iter().map(|d| esc(d))),
        sources
    ))
}

fn respond(stream: &mut TcpStream, code: u16, ctype: &str, body: &[u8], extra: &[(&str, &str)]) -> io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(v) = h {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_roundtrip() {
        for s in ["/home/me/my project", "C:\\x y\\z", "/tmp/é-%", "plain"] {
            assert_eq!(url_decode(&url_encode(s)), s);
        }
        assert_eq!(url_decode("a+b%20c%"), "a b c%");
    }

    fn get(port: u16, target: &str, headers: &[&str]) -> (u16, String) {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
        for h in headers {
            req.push_str(h);
            req.push_str("\r\n");
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let code = out.split_whitespace().nth(1).unwrap().parse().unwrap();
        (code, out)
    }

    fn spawn(token: Option<&str>) -> u16 {
        let (l, port) = bind(0).unwrap();
        let sh = Arc::new(Shared::new(token.map(String::from), token.is_some()));
        std::thread::spawn(move || run(l, sh));
        port
    }

    #[test]
    fn token_protects_desktop_mode() {
        let port = spawn(Some("sekrit"));
        assert_eq!(get(port, "/", &[]).0, 403);
        assert_eq!(get(port, "/?t=wrong", &[]).0, 403);
        assert_eq!(get(port, "/api/scan?path=/tmp", &[]).0, 403);
        let (code, resp) = get(port, "/?t=sekrit", &[]);
        assert_eq!(code, 200);
        assert!(resp.contains("Set-Cookie: umls=sekrit; Path=/; HttpOnly; SameSite=Strict"), "{resp}");
        // the cookie alone is enough afterwards
        let (code, resp) = get(port, "/api/caps", &["Cookie: a=b; umls=sekrit"]);
        assert_eq!(code, 200);
        assert!(resp.contains("\"desktop\":true"), "{resp}");
        assert_eq!(get(port, "/api/caps", &["Cookie: umls=nope"]).0, 403);
    }

    #[test]
    fn ping_and_pick_need_the_custom_header_and_loopback_host() {
        let port = spawn(None);
        assert_eq!(get(port, "/", &[]).0, 200, "browser mode needs no token");
        assert_eq!(get(port, "/api/ping", &[]).0, 403);
        assert_eq!(get(port, "/api/pick", &[]).0, 403);
        assert_eq!(get(port, "/api/ping", &["X-UMLScope: 1"]).0, 200);
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn heartbeat_tracking_and_tokens() {
        let sh = Shared::new(None, false);
        assert!(sh.since_ping().is_none());
        sh.ping();
        assert!(sh.since_ping().unwrap() < Duration::from_secs(1));
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(ct_eq("abc", "abc") && !ct_eq("abc", "abd") && !ct_eq("abc", "ab"));
    }

    #[test]
    fn start_returns_a_working_tokenised_url() {
        let url = start(0, Some("/tmp/my proj".into())).unwrap();
        let rest = url.strip_prefix("http://127.0.0.1:").unwrap();
        let port: u16 = rest.split('/').next().unwrap().parse().unwrap();
        assert!(url.contains("?path=/tmp/my%20proj&t="), "{url}");
        let target = &url[url.find("/?").unwrap()..];
        assert_eq!(get(port, target, &[]).0, 200);
        assert_eq!(get(port, "/", &[]).0, 403);
    }
}
