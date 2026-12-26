//! Signing in through the default browser, on a listener at 127.0.0.1:8989.
//!
//! 1. Sign in opens `/setup?k=<key>`, a page that explains how to make a Spotify developer app
//!    and asks for its Client ID (filled in with the one saved, if any). Each person uses their own
//!    app: Spotify lets an app in Development Mode serve only its owner and a few people they add.
//! 2. The page's form goes to `/go`. The app saves the Client ID, the player page builds the
//!    authorization URL for it (with its PKCE challenge), and the browser is sent on to Spotify.
//! 3. Spotify redirects to `/login`, which must match the redirect URI registered for the app.
//!    Only a redirect carrying the state of that URL is taken; the code goes back to the page,
//!    which exchanges it.
//!
//! The key is random for each sign-in, so another page or program can't drive the setup, and a
//! request without the right state can't end a sign-in that is waiting.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

use crate::gfx::Theme;

pub const ADDR: &str = "127.0.0.1:8989";
pub const REDIRECT_URI: &str = "http://127.0.0.1:8989/login";
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
/// How long `/go` waits for the player page to build the authorization URL.
const URL_WAIT: Duration = Duration::from_secs(10);
/// How long a sign-in stays open.
const LIFETIME: Duration = Duration::from_secs(600);
const EXPIRED: (&str, &str) = ("This page has expired", "Click Sign in in Aux on the taskbar to start again.");

/// What the redirect carried: code, state and error, as sent.
#[derive(Default, Clone)]
pub struct Redirect {
    pub code: String,
    pub state: String,
    pub error: String,
}

/// What the listener has for the app, announced by the message given to `begin`.
pub enum Event {
    /// The setup page sent this Client ID: save it and ask the player page for the URL.
    ClientId(String),
    /// Spotify's redirect, with the state that was asked for.
    Redirect(Redirect),
}

pub static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

/// The sign-in under way.
struct Session {
    key: String,
    /// The Client ID the setup page starts with.
    client_id: String,
    /// The authorization URL, once the player page has built it, and its state.
    url: Option<String>,
    state: Option<String>,
    /// What someone already signed in is asked to allow, when it isn't a sign-in.
    more: Option<More>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static URL_READY: Condvar = Condvar::new();
static LISTENING: Mutex<bool> = Mutex::new(false);
/// Set by Cancel: the listener stops and lets go of the port.
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Stops waiting for the browser.
pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    *SESSION.lock().unwrap() = None;
    URL_READY.notify_all();
}

/// Whether the browser may still answer: false once it has, was cancelled, or time ran out.
pub fn under_way() -> bool {
    SESSION.lock().unwrap().is_some()
}

pub fn open_browser(url: &str) {
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
    }
}

/// A Client ID as Spotify shows it: 32 hexadecimal digits. Returned in lower case.
pub fn valid_client_id(id: &str) -> Option<String> {
    let id = id.trim();
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

/// A key nobody can guess, or None if Windows has no random numbers to give.
fn random_key() -> Option<String> {
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok().then(|| crate::update::hex(&b))
}

/// Starts a sign-in: listens (once) and returns the setup page's address to open, or None if the
/// port is taken (or there is no key). Events are posted to `hwnd` as `msg`.
pub fn begin(hwnd: HWND, msg: u32, client_id: &str) -> Option<String> {
    let key = random_key()?;
    {
        let mut l = LISTENING.lock().unwrap();
        // Cleared under the lock, so a listener that is still running keeps going (it checks
        // the flag under the same lock before it stops).
        CANCEL.store(false, Ordering::SeqCst);
        if !*l {
            let listener = TcpListener::bind(ADDR).ok()?;
            *l = true;
            let h = hwnd.0 as usize;
            std::thread::spawn(move || serve(listener, h, msg));
        }
    }
    *SESSION.lock().unwrap() = Some(Session { key: key.clone(), client_id: client_id.to_string(), url: None, state: None, more: None });
    Some(format!("http://{ADDR}/setup?k={key}"))
}

/// What someone already signed in is asked to allow as well.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum More {
    AddSongs,
    LikedSongs,
}

/// Asks someone already signed in to allow `more`: listens for Spotify's redirect from `url`,
/// which the player page built, without the setup page. False if the port is taken.
pub fn begin_more(hwnd: HWND, msg: u32, client_id: &str, url: &str, more: More) -> bool {
    if begin(hwnd, msg, client_id).is_none() {
        return false;
    }
    if let Some(s) = SESSION.lock().unwrap().as_mut() {
        s.more = Some(more);
    }
    provide_url(url);
    true
}

/// The player page built the authorization URL: `/go` sends the browser there.
pub fn provide_url(url: &str) {
    let state = query(url.split_once('?').map_or("", |(_, q)| q), "state");
    let mut s = SESSION.lock().unwrap();
    if let Some(s) = s.as_mut() {
        s.state = Some(state).filter(|v| !v.is_empty());
        s.url = Some(url.to_string());
        URL_READY.notify_all();
    }
}

fn post(h: usize, msg: u32, e: Event) {
    EVENTS.lock().unwrap().push(e);
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(0), LPARAM(0));
    }
}

fn serve(listener: TcpListener, h: usize, msg: u32) {
    let _ = listener.set_nonblocking(true);
    let start = Instant::now();
    while start.elapsed() < LIFETIME {
        if CANCEL.load(Ordering::SeqCst) {
            let mut l = LISTENING.lock().unwrap();
            if CANCEL.load(Ordering::SeqCst) {
                *l = false;
                return;
            }
        }
        match listener.accept() {
            Ok((s, _)) => {
                if handle(s, h, msg) {
                    break;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    *SESSION.lock().unwrap() = None;
    *LISTENING.lock().unwrap() = false;
}

/// The key of the sign-in under way when `q` carries it.
fn current_key(sess: &Option<Session>, q: &str) -> Option<String> {
    sess.as_ref().filter(|x| !x.key.is_empty() && query(q, "k") == x.key).map(|x| x.key.clone())
}

/// Answers one request. True once Spotify's redirect has been taken.
fn handle(mut s: TcpStream, h: usize, msg: u32) -> bool {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 4096];
    let n = s.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]).to_string();
    let mut words = req.split_whitespace();
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    if method != "GET" {
        let _ = s.write_all(&status(405));
        return false;
    }
    match path {
        "/setup" => {
            let reply = {
                let sess = SESSION.lock().unwrap();
                match current_key(&sess, q) {
                    Some(key) => setup_page(&key, &sess.as_ref().unwrap().client_id, None),
                    None => note_page(EXPIRED.0, EXPIRED.1),
                }
            };
            let _ = s.write_all(reply.as_bytes());
            false
        }
        "/go" => {
            let typed = query(q, "id");
            let id = {
                let mut sess = SESSION.lock().unwrap();
                let Some(key) = current_key(&sess, q) else {
                    drop(sess);
                    let _ = s.write_all(note_page(EXPIRED.0, EXPIRED.1).as_bytes());
                    return false;
                };
                let Some(id) = valid_client_id(&typed) else {
                    drop(sess);
                    let msg = "That isn\u{2019}t a Client ID. It has 32 letters and numbers.";
                    let _ = s.write_all(setup_page(&key, &typed, Some(msg)).as_bytes());
                    return false;
                };
                if let Some(x) = sess.as_mut() {
                    x.client_id = id.clone();
                    x.url = None;
                    x.state = None;
                }
                id
            };
            post(h, msg, Event::ClientId(id));
            let deadline = Instant::now() + URL_WAIT;
            let mut sess = SESSION.lock().unwrap();
            let url = loop {
                if let Some(url) = sess.as_ref().and_then(|x| x.url.clone()) {
                    break Some(url);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() || sess.is_none() {
                    break None;
                }
                sess = URL_READY.wait_timeout(sess, left).unwrap().0;
            };
            drop(sess);
            let reply = match url {
                Some(url) => redirect_to(&url),
                None => note_page("Aux didn\u{2019}t answer", "Check that Aux is running, then click Sign in there again."),
            };
            let _ = s.write_all(reply.as_bytes());
            false
        }
        "/login" => {
            let (expected, more) = SESSION.lock().unwrap().as_ref().map_or((None, None), |x| (x.state.clone(), x.more));
            let r = Redirect { code: query(q, "code"), state: query(q, "state"), error: query(q, "error") };
            // Only the redirect for this sign-in counts; anything else is turned away and the
            // listener keeps waiting.
            if expected.is_none() || expected.as_deref() != Some(r.state.as_str()) {
                let _ = s.write_all(&status(400));
                return false;
            }
            let allowed = r.error.is_empty() && !r.code.is_empty();
            let reply = match more {
                Some(More::AddSongs) if allowed => note_page("Aux can add songs now", "The song is on its way to your playlist. You can close this tab."),
                Some(More::LikedSongs) if allowed => note_page("Aux can show your liked songs", "They\u{2019}re in Aux on the taskbar. You can close this tab."),
                Some(More::AddSongs) => note_page("Nothing was changed", "Press + in Aux on the taskbar to try again."),
                Some(More::LikedSongs) => note_page("Nothing was changed", "Open Liked Songs in Aux on the taskbar to try again."),
                None if allowed => note_page("You\u{2019}re signed in", "Your playlists are ready in Aux on the taskbar. You can close this tab."),
                None if r.error == "access_denied" => note_page("Sign-in was cancelled", "Click Sign in in Aux on the taskbar to try again."),
                None => note_page("Sign-in didn\u{2019}t finish", "Go back to Aux on the taskbar and try again."),
            };
            let _ = s.write_all(reply.as_bytes());
            post(h, msg, Event::Redirect(r));
            true
        }
        _ => {
            let _ = s.write_all(&status(404));
            false
        }
    }
}

/// The value of `name` in a query string, decoded ("" when missing).
fn query(q: &str, name: &str) -> String {
    q.split('&')
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| decode(v))
        .unwrap_or_default()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn status(code: u16) -> Vec<u8> {
    let text = match code {
        400 => "Bad Request",
        405 => "Method Not Allowed",
        _ => "Not Found",
    };
    format!("HTTP/1.1 {code} {text}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
}

fn redirect_to(url: &str) -> String {
    format!(
        "HTTP/1.1 303 See Other\r\nLocation: {url}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    )
}

/// Text made safe for HTML.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// A page in the flyout's look: its theme, text colours, corners and typeface (inline, since the
/// listener serves one file per page).
fn html(title: &str, body: &str) -> String {
    let font = base64(crate::gfx::GEIST);
    let t = Theme::new(crate::store::dark(crate::store::theme()), 0);
    let vars: String = [
        ("bg", t.bg),
        ("text", t.text),
        ("muted", t.muted),
        ("faint", t.faint),
        ("track", t.track),
        ("dock", t.dock),
        ("bad", t.bad),
        ("edge", t.edge.mix(t.text, 0.12)),
        // The solid button under the pointer and pressed, then the outlined one.
        ("solid-hot", t.text.mix(t.bg, 0.15)),
        ("solid-held", t.text.mix(t.bg, 0.3)),
        ("hot", t.bg.mix(t.text, 0.07)),
        ("held", t.bg.mix(t.text, 0.14)),
    ]
    .iter()
    .map(|(name, c)| format!("--{name}:#{:06x};", c.0))
    .collect();
    let scheme = if t.dark { "dark" } else { "light" };
    let title = esc(title);
    let doc = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
<meta name=\"referrer\" content=\"no-referrer\"><title>{title} \u{b7} Aux</title><style>\
@font-face{{font-family:Geist;font-weight:100 900;src:url(data:font/woff2;base64,{font}) format('woff2')}}\
:root{{{vars}color-scheme:{scheme}}}*{{box-sizing:border-box}}\
body{{margin:0;background:var(--bg);color:var(--text);font:14px/20px Geist,'Segoe UI Variable Text','Segoe UI',sans-serif;\
padding:min(16vh,144px) 20px 40px}}\
main{{max-width:440px;margin:0 auto}}h1{{font-size:20px;line-height:28px;font-weight:600;margin:0 0 4px}}\
h2{{font-size:14px;line-height:20px;font-weight:500;margin:0}}p{{margin:0;color:var(--muted)}}\
a{{color:inherit;text-underline-offset:3px}}\
ol{{margin:28px 0 0;padding:0;list-style:none;counter-reset:s}}\
ol>li{{counter-increment:s;position:relative;padding:4px 0 0 38px;margin-bottom:20px}}\
ol>li::before{{content:counter(s);position:absolute;left:0;top:0;width:28px;height:28px;border-radius:6px;\
background:var(--track);font-size:12px;font-weight:500;display:grid;place-items:center}}\
dl{{margin:8px 0;display:grid;grid-template-columns:auto 1fr;gap:4px 16px;align-items:center}}\
dt{{color:var(--muted)}}dd{{margin:0;min-height:28px;display:flex;flex-wrap:wrap;align-items:center;gap:4px 8px}}\
code,input{{font:13px ui-monospace,Consolas,monospace}}code{{user-select:all}}\
button{{font:500 12px/16px Geist,'Segoe UI Variable Text','Segoe UI',sans-serif;height:28px;padding:0 12px;border-radius:6px;\
border:1px solid var(--edge);background:none;color:var(--text);cursor:pointer}}\
button:hover{{background:var(--hot)}}button:active{{background:var(--held)}}.copy{{min-width:64px}}\
form{{margin-top:16px;display:flex;gap:8px}}li form{{margin-top:12px}}\
input{{flex:1;min-width:0;height:36px;padding:0 10px;border-radius:6px;border:1px solid var(--edge);background:var(--dock);color:var(--text)}}\
input::placeholder{{color:var(--faint);opacity:1}}\
.go{{font-size:14px;height:36px;padding:0 16px;border:0;background:var(--text);color:var(--bg)}}\
.go:hover{{background:var(--solid-hot)}}.go:active{{background:var(--solid-held)}}\
:focus-visible{{outline:2px solid var(--text);outline-offset:2px}}input:focus-visible{{outline-offset:-1px}}\
.err{{color:var(--bad);margin-top:8px}}\
details{{margin-top:28px}}summary{{color:var(--muted);cursor:pointer;width:fit-content;border-radius:4px}}\
summary:hover,details[open]>summary{{color:var(--text)}}details>ol{{margin-top:16px}}\
@media(max-width:480px){{dl{{display:block}}dt{{margin-top:8px}}}}\
</style></head><body><main><h1>{title}</h1>{body}</main></body></html>"
    );
    // form-action covers where the form's answer redirects too: /go sends the browser on to
    // Spotify's sign-in, which a bare 'self' blocks without a word.
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; font-src data:; script-src 'unsafe-inline'; \
form-action 'self' https://accounts.spotify.com\r\n\
X-Frame-Options: DENY\r\nConnection: close\r\n\r\n{doc}",
        doc.len()
    )
}

fn note_page(title: &str, text: &str) -> String {
    html(title, &format!("<p>{}</p>", esc(text)))
}

/// The setup page: how to make the Spotify app, and the box for its Client ID. Someone who has
/// one already only sees the box, with the steps folded away under it.
fn setup_page(key: &str, client_id: &str, error: Option<&str>) -> String {
    let (key, id) = (esc(key), esc(client_id));
    let (invalid, err) = match error {
        Some(e) => (" aria-invalid=\"true\" aria-describedby=\"err\"", format!("<p class=\"err\" id=\"err\" role=\"alert\">{}</p>", esc(e))),
        None => ("", String::new()),
    };
    let form = format!(
        "<form action=\"/go\" method=\"get\" autocomplete=\"off\"><input type=\"hidden\" name=\"k\" value=\"{key}\">\
<input name=\"id\" aria-label=\"Client ID\" placeholder=\"Client ID\" spellcheck=\"false\" required value=\"{id}\" autofocus{invalid}>\
<button class=\"go\" type=\"submit\">Continue</button></form>{err}"
    );
    let make = format!(
        "<li><h2>Open the <a href=\"{DASHBOARD}\" target=\"_blank\" rel=\"noopener\">Spotify dashboard</a></h2>\
<p>Log in with your Premium account.</p></li>\
<li><h2>Click Create app and fill it in</h2><dl>\
<dt>Name, description</dt><dd>Anything</dd>\
<dt>Redirect URI</dt><dd><code id=\"uri\">{REDIRECT_URI}</code><button class=\"copy\" type=\"button\" aria-live=\"polite\">Copy</button></dd>\
<dt>APIs</dt><dd>Web API and Web Playback SDK</dd></dl>\
<p>Click Add after the URI, agree to the terms and click Save.</p></li>"
    );
    let body = if client_id.is_empty() || error.is_some() {
        format!(
            "<p>Aux plays through a Spotify app you make, free and only once.</p>\
<ol>{make}<li><h2>Paste the app\u{2019}s Client ID</h2><p>It\u{2019}s on the app\u{2019}s page, and isn\u{2019}t a password.</p>{form}</li></ol>"
        )
    } else {
        format!(
            "<p>Using the Spotify app from last time.</p>{form}\
<details><summary>Use another Spotify app</summary><ol>{make}<li><h2>Paste the app\u{2019}s Client ID above</h2></li></ol></details>"
        )
    };
    html(
        "Connect to Spotify",
        &format!(
            "{body}<script>{{const b=document.querySelector('.copy');b.onclick=()=>\
navigator.clipboard.writeText(document.getElementById('uri').textContent).then(()=>{{b.textContent='Copied';\
setTimeout(()=>b.textContent='Copy',1500)}})}}</script>"
        ),
    )
}

/// Standard base64 (with padding), for the font in the page.
fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
