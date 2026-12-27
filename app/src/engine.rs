//! The hidden WebView2 that runs Spotify's Web Playback SDK. Spotify's own player decrypts and
//! plays the audio inside Microsoft's Edge WebView2 runtime; this app never sees audio data.
//!
//! The page (engine.html, built into the exe) is served for https://aux.localhost/ from memory,
//! so it is a secure context without any local server. Messages from the page are queued and the
//! main window is told with WM_ENGINE, so nothing runs inside a WebView2 callback while the app
//! state is borrowed.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const ORIGIN: &str = "https://aux.localhost/";
static PAGE: &str = include_str!("engine.html");

/// Browser switches. Audio must start without a click inside the page (clicks land in the app's
/// own window), the hidden page must keep playing (no occlusion tracking, no background media
/// suspend or timer throttling), and the disk cache stays small.
const BASE_ARGS: &str = "--autoplay-policy=no-user-gesture-required --disk-cache-size=16777216 \
--disable-features=msSmartScreenProtection,msEdgeShoppingAssistant,msWebOOUI,msPdfOOUI,msImplicitSignin,\
CalculateNativeWinOcclusion \
--disable-background-media-suspend --disable-renderer-backgrounding --disable-background-timer-throttling \
--no-pings";

#[derive(Default)]
struct Engine {
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    /// The page said it is listening.
    ready: bool,
    outbox: Vec<String>,
    notify: usize,
    msg: u32,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine::default());
    static INBOX: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    static TROUBLE: RefCell<VecDeque<(Instant, String)>> = const { RefCell::new(VecDeque::new()) };
}

/// Notes something that may be why a song doesn't play.
fn trouble(what: String) {
    TROUBLE.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() == 8 {
            t.pop_front();
        }
        t.push_back((Instant::now(), what));
    });
}

/// What went wrong in the player in the last minute: requests servers refused, and processes that
/// ended. Spotify's player itself only says that a song failed, never why.
pub fn recent_trouble() -> Vec<String> {
    TROUBLE.with(|t| {
        let t = t.borrow();
        t.iter().filter(|(at, _)| at.elapsed() < Duration::from_secs(60)).map(|(at, what)| format!("{what} {} s before", at.elapsed().as_secs())).collect()
    })
}

/// An address's host and the start of its path: what it is for, without what follows the `?`, which
/// can hold a search or a sign-in.
fn service(url: &str) -> String {
    let plain = url.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = plain.split('/').skip(2).take(3).collect();
    parts.join("/").chars().filter(|c| !c.is_control()).take(120).collect()
}

fn post(text: String) {
    INBOX.with(|q| q.borrow_mut().push_back(text));
    let (h, m) = ENGINE.with(|e| {
        let e = e.borrow();
        (e.notify, e.msg)
    });
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), m, WPARAM(0), LPARAM(0));
    }
}

/// The next message from the page, as JSON text.
pub fn next_message() -> Option<String> {
    INBOX.with(|q| q.borrow_mut().pop_front())
}

/// Whether the page is there to answer.
pub fn ready() -> bool {
    ENGINE.with(|e| e.borrow().ready)
}

/// Sends a JSON message to the page, or holds it until the page has loaded.
pub fn send(json: String) {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        match (&e.webview, e.ready) {
            (Some(w), true) => unsafe {
                let _ = w.PostWebMessageAsJson(&HSTRING::from(json));
            },
            _ => e.outbox.push(json),
        }
    });
}

/// The page has loaded: send `first` (its start-up message, which the rest depend on), then
/// what was held.
pub fn set_ready(first: String) {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        e.ready = true;
        let held = std::mem::take(&mut e.outbox);
        if let Some(w) = &e.webview {
            for m in std::iter::once(first).chain(held) {
                unsafe {
                    let _ = w.PostWebMessageAsJson(&HSTRING::from(m));
                }
            }
        }
    });
}

/// Closes the browser processes (on quit, or before starting again after a crash).
pub fn stop() {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        if let Some(c) = e.controller.take() {
            unsafe {
                let _ = c.Close();
            }
        }
        e.webview = None;
        e.ready = false;
        e.outbox.clear();
    });
}

fn args() -> String {
    let mut a = BASE_ARGS.to_string();
    // Debug builds take extra switches from AUX_ARGS, to measure memory settings.
    if cfg!(debug_assertions) {
        if let Ok(extra) = std::env::var("AUX_ARGS") {
            a.push(' ');
            a.push_str(&extra);
        }
    }
    a
}

/// Starts WebView2 inside `host` (a window that is never shown). Messages from the page are
/// announced to `notify` with `msg`; a failure is announced as a message `{"t":"engineFailed"}`.
pub fn start(host: HWND, notify: HWND, msg: u32, data_dir: &std::path::Path) {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        e.notify = notify.0 as usize;
        e.msg = msg;
    });
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe { options.set_additional_browser_arguments(args()) };
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = HSTRING::from(data_dir.join("WebView").as_os_str());
    let host_raw = host.0 as usize;
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
        let env = match (hr, env) {
            (Ok(()), Some(env)) => env,
            _ => {
                failed("WebView2 couldn\u{2019}t start. Install or repair the Microsoft Edge WebView2 Runtime, then try again.");
                return Ok(());
            }
        };
        let env2 = env.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, controller| {
            match (hr, controller) {
                (Ok(()), Some(c)) => {
                    if setup(&env2, c).is_err() {
                        failed("The player page couldn\u{2019}t be set up.");
                    }
                }
                _ => failed("WebView2 couldn\u{2019}t create the player."),
            }
            Ok(())
        }));
        unsafe {
            if env.CreateCoreWebView2Controller(HWND(host_raw as *mut _), &handler).is_err() {
                failed("WebView2 couldn\u{2019}t create the player.");
            }
        }
        Ok(())
    }));
    let started =
        unsafe { CreateCoreWebView2EnvironmentWithOptions(windows::core::PCWSTR::null(), &folder, &options, &handler) };
    if started.is_err() {
        failed("The Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft, then try again.");
    }
}

fn failed(why: &str) {
    post(format!("{{\"t\":\"engineFailed\",\"msg\":{}}}", crate::js(why)));
}

fn setup(env: &ICoreWebView2Environment, controller: ICoreWebView2Controller) -> windows::core::Result<()> {
    unsafe {
        // Chromium holds back media on a page that has never been shown, so the player would
        // report playing in silence. The web view counts as visible (1×1 px, inside a host window
        // that is never shown); window-occlusion tracking is switched off in BASE_ARGS so Chromium
        // doesn't mark it hidden again.
        controller.SetBounds(RECT { left: 0, top: 0, right: 1, bottom: 1 })?;
        controller.SetIsVisible(true)?;
        let webview = controller.CoreWebView2()?;

        let settings = webview.Settings()?;
        settings.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s.SetIsGeneralAutofillEnabled(false);
            let _ = s.SetIsPasswordAutosaveEnabled(false);
        }
        // SmartScreen would send the addresses the page loads to Microsoft.
        if let Ok(s) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = s.SetIsReputationCheckingRequired(false);
        }
        if let Ok(w) = webview.cast::<ICoreWebView2_19>() {
            let _ = w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }

        // The page itself, from memory.
        webview.AddWebResourceRequestedFilter(&HSTRING::from(format!("{ORIGIN}*")), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let env = env.clone();
        let mut token = 0i64;
        webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let path = uri.strip_prefix(ORIGIN).unwrap_or("x");
                let (body, status, reason, headers): (&[u8], i32, &str, &str) =
                    if path.is_empty() || path.starts_with('?') || path == "index.html" {
                        (PAGE.as_bytes(), 200, "OK", "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store")
                    } else {
                        (b"", 404, "Not Found", "Content-Type: text/plain")
                    };
                let stream = SHCreateMemStream(Some(body)).ok_or_else(|| windows::core::Error::from(E_POINTER))?;
                let response = env.CreateWebResourceResponse(&stream, status, &HSTRING::from(reason), &HSTRING::from(headers))?;
                args.SetResponse(&response)?;
                Ok(())
            })),
            &mut token,
        )?;

        // Messages from the page.
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let mut text = PWSTR::null();
                    if args.TryGetWebMessageAsString(&mut text).is_ok() {
                        post(take_pwstr(text));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        // The page stays where it is: no navigation away, no new windows.
        webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    if !take_pwstr(uri).starts_with(ORIGIN) {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Every answer, also those to the frame Spotify's player runs in: refusals are noted. The
        // player starts without this too.
        if let Ok(webview) = webview.cast::<ICoreWebView2_2>() {
            let _ = webview.add_WebResourceResponseReceived(
                &WebResourceResponseReceivedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        let mut status = 0;
                        args.Response()?.StatusCode(&mut status)?;
                        if status >= 400 {
                            let mut uri = PWSTR::null();
                            args.Request()?.Uri(&mut uri)?;
                            trouble(format!("HTTP {status} from {}", service(&take_pwstr(uri))));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        webview.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(a) = args {
                    let _ = a.ProcessFailedKind(&mut kind);
                }
                // Other ones (sound, graphics, content protection) come back by themselves.
                trouble(format!("process failure {}", kind.0));
                // The browser or the page's process ended; the app starts it again.
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                {
                    post("{\"t\":\"engineCrashed\"}".to_string());
                }
                Ok(())
            })),
            &mut token,
        )?;

        webview.Navigate(&HSTRING::from(ORIGIN))?;
        ENGINE.with(|e| {
            let mut e = e.borrow_mut();
            e.controller = Some(controller);
            e.webview = Some(webview);
        });
    }
    Ok(())
}

/// Debug builds: opens DevTools for the hidden page.
#[cfg(debug_assertions)]
pub fn devtools() {
    ENGINE.with(|e| {
        if let Some(w) = &e.borrow().webview {
            unsafe {
                let _ = w.OpenDevToolsWindow();
            }
        }
    });
}
