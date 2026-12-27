//! Aux: a tray app that plays your Spotify playlists. Click the icon for the flyout: your playlists, with the
//! player docked below. Spotify's own Web Playback SDK plays the audio in a
//! hidden Microsoft Edge WebView2 (see engine.rs); everything you see is drawn by this app.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod access;
mod auth;
mod band;
mod engine;
mod field;
mod gfx;
mod glass;
mod http;
mod install;
mod json;
mod keys;
mod look;
mod panel;
#[cfg(debug_assertions)]
mod preview;
mod shortcuts;
mod store;
mod update;
mod updating;

use std::cell::RefCell;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{ID2D1HwndRenderTarget, ID2D1RenderTarget};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use gfx::{Gfx, Paint, Surface, Theme};
use json::Value;
use panel::{Act, Found, Playlist, Status, Track, Tracks, Ui, View};

const WM_TRAY: u32 = WM_APP + 1;
const WM_ENGINE: u32 = WM_APP + 2;
const WM_AUTH: u32 = WM_APP + 3;
const WM_SHOW: u32 = WM_APP + 4;
/// A media key, from the keyboard hook (wParam: the virtual-key code).
const WM_MEDIAKEY: u32 = WM_APP + 5;
/// The taskbar widget's lookup of the taskbar's buttons finished (band.rs).
pub const WM_BUTTONS: u32 = WM_APP + 6;
/// Quit, asked for while the app's state is in use (Settings' Quit button).
const WM_QUIT_APP: u32 = WM_APP + 7;
/// An update check finished (main window).
const WM_UPDATED: u32 = WM_APP + 8;
/// To the flyout, debug builds only: the colour it draws at a pixel (x and y in lParam), after
/// drawing afresh when wParam is 1.
#[cfg(debug_assertions)]
const WM_COLOUR: u32 = WM_APP + 11;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Repaints the progress while the flyout is open and music plays.
const T_TICK: usize = 1;
const T_TOAST: usize = 2;
const T_FADE: usize = 3;
/// Starts the player again after its browser process ended.
const T_RESTART: usize = 4;
/// Moves the taskbar widget's progress line while music plays.
const T_BAND: usize = 6;
/// Places the taskbar widget again shortly after an app window opened or closed (the taskbar's
/// buttons move then).
const T_RELAYOUT: usize = 7;
/// A cheap check, while the widget shows, for other windows in the taskbar moving.
const T_WATCH: usize = 8;
/// Sends one jump for a burst of skips, once the presses stop.
const T_SKIP: usize = 9;
/// Searches once the typing pauses.
const T_SEARCH: usize = 10;
/// Blinks the search box's caret.
const T_CARET: usize = 11;

/// How long typing pauses before Aux asks Spotify.
const SEARCH_PAUSE: u32 = 350;

/// How long a change shown ahead of Spotify outlasts Spotify's states that disagree with it.
const AHEAD_FOR: Duration = Duration::from_secs(3);
/// How long the taskbar widget may take to find its place before the tray icon stands in.
const BAND_GRACE: Duration = Duration::from_secs(5);
/// A player that ran this long before its browser process ended had not been crashing in a loop.
const ENGINE_STABLE: Duration = Duration::from_secs(60);

const MAIN_CLASS: PCWSTR = w!("AuxMain");
const PANEL_CLASS: PCWSTR = w!("AuxPanel");
const HOST_CLASS: PCWSTR = w!("AuxHost");
/// The taskbar widget's art is fetched at the docked player's size, so both share one copy.
const COVER_DIP: f32 = 40.0;
/// How many covers are kept while scrolling Liked Songs before those out of view are freed.
const COVERS_KEPT: usize = 400;

const FADE_S: f32 = 0.16;
const LIFT: f32 = 10.0;

/// What the flyout and widget show ahead of Spotify: a song, shuffle or repeat just asked for.
/// Spotify's states that disagree are passed over until one agrees or the guess is AHEAD_FOR
/// old; the page sends the real state again when a command fails.
#[derive(Default)]
struct Ahead {
    uri: Option<String>,
    shuffle: Option<bool>,
    repeat: Option<u8>,
    at: Option<Instant>,
}

impl Ahead {
    fn touch(&mut self) {
        self.at = Some(Instant::now());
    }
}

/// A song of a playlist and its place there.
struct Jump {
    ctx: String,
    at: usize,
    track: Track,
}

/// What the flyout is drawn on.
enum Canvas {
    Window(ID2D1HwndRenderTarget),
    /// Made of glass: a window with its own shape, whose pixels each have their own opacity.
    Glass(Surface),
}

struct App {
    main: HWND,
    panel: HWND,
    host: HWND,
    gfx: Gfx,
    canvas: Option<Canvas>,
    /// The flyout's window is set up for glass.
    glass: bool,
    /// The glass flyout's shadow: a window of its own under the flyout, which clicks pass through, and
    /// what it shows.
    shadow: Option<(HWND, Option<Surface>)>,
    theme: Theme,
    taskbar_light: bool,
    ui: Ui,
    /// The playlist played last, for the taskbar widget to start again when nothing plays.
    last: Option<store::LastPlayed>,
    icon: Option<HICON>,
    taskbar_created: u32,
    /// Shell notifications (app windows opening and closing), for the taskbar widget.
    shell_hook: u32,
    hidden_at: Instant,
    shown_at: Instant,
    anchor: POINT,
    /// The flyout's final place; while it fades in it rises the last few pixels into it.
    target: RECT,
    grow_up: bool,
    fading: bool,
    tracking_leave: bool,
    playlists_at: Option<Instant>,
    restarts: u32,
    /// The tray icon is shown: only when the taskbar widget can't be (it is the way in).
    tray: bool,
    /// When the list last moved a frame of its glide.
    glide_at: Instant,
    /// When the last skip (next or previous) was pressed.
    skip_at: Instant,
    /// During a burst of skips: the jump to make once the presses stop.
    skip_to: Option<Jump>,
    ahead: Ahead,
    /// When the player page was last started.
    engine_at: Instant,
    /// When the taskbar widget was created.
    tip: String,
    /// Where the next flyout opens, when not at the tray icon (the taskbar widget).
    anchor_at: Option<POINT>,
    inst: HINSTANCE,
    /// The taskbar widget, while it is switched on.
    band: Option<band::Band>,
    /// A screen reader has asked for the flyout, so changes are announced to it.
    access_used: bool,
    /// Where Windows was last told the search box's caret is, in the flyout's pixels.
    caret: Option<POINT>,
    /// What screen readers were last told.
    access: access::Announcements,
    update: updating::State,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|c| c.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// A JSON string literal.
pub fn js(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn debug_log(s: &str) {
    if cfg!(debug_assertions) {
        eprintln!("[aux] {s}");
    }
}

// ---- Theme and tray ---------------------------------------------------------------------------

/// The flyout's theme from the Settings choices, and whether the taskbar is light (the widget
/// always matches the taskbar it sits on).
fn read_theme(flags: &panel::Flags) -> (Theme, bool) {
    (Theme::new(store::dark(flags.theme), flags.accent), store::taskbar_light())
}

/// Applies a change of theme or accent (from Settings or from Windows) to the flyout and widget.
fn apply_theme(app: &mut App) {
    let (t, light) = read_theme(&app.ui.flags);
    let glyph = light != app.taskbar_light;
    app.theme = t;
    app.taskbar_light = light;
    app.ui.frosted = !store::transparency_on();
    apply_dwm(app.panel, &app.theme, app.glass);
    if glyph && app.tray {
        update_tray(app, false, true);
    }
    invalidate(app.panel);
    sync_band(app);
}

/// The corners and edge Windows gives the flyout; glass has its own.
fn apply_dwm(hwnd: HWND, t: &Theme, glass: bool) {
    unsafe {
        let corner: u32 = if glass { 1 } else { 2 }; // DWMWCP_DONOTROUND, DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(33), &corner as *const _ as _, 4);
        let dark: u32 = t.dark as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &dark as *const _ as _, 4);
        let c = t.edge.0;
        let colorref: u32 = if glass { 0xFFFF_FFFE } else { ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF) }; // DWMWA_COLOR_NONE
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(34), &colorref as *const _ as _, 4);
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let v: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..v.len()].copy_from_slice(&v);
    dst[v.len()] = 0;
}

fn nid(app: &App) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: app.main, uID: 1, ..Default::default() }
}

fn tray_tip(app: &App) -> String {
    let n = &app.ui.now;
    if n.active && !n.name.is_empty() {
        let s = if n.artists.is_empty() { n.name.clone() } else { format!("{} \u{00B7} {}", n.name, n.artists) };
        if s.encode_utf16().count() > 120 {
            let cut: String = s.chars().take(110).collect();
            format!("{cut}\u{2026}")
        } else {
            s
        }
    } else {
        "Aux".to_string()
    }
}

/// Adds the icon, or refreshes its glyph and tooltip.
fn update_tray(app: &mut App, add: bool, redraw_glyph: bool) {
    if app.icon.is_none() || redraw_glyph {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        // The app icon (res\auxplayer.ico, resource 1), at the tray's size. A resource number goes in
        // the name's place (MAKEINTRESOURCE), so this pointer is never read.
        #[allow(clippy::manual_dangling_ptr)]
        let id = PCWSTR(1 as *const u16);
        let icon = unsafe { LoadImageW(Some(app.inst), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) }
            .ok()
            .map(|h| HICON(h.0));
        if let Some(old) = std::mem::replace(&mut app.icon, icon) {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
    }
    app.tip = tray_tip(app);
    let mut n = nid(app);
    n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = app.icon.unwrap_or_default();
    copy_wide(&mut n.szTip, &app.tip);
    unsafe {
        if add {
            let _ = Shell_NotifyIconW(NIM_ADD, &n);
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &n);
        } else {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
        }
    }
}

/// The tray icon is a fallback: shown only while the taskbar widget can't be, so the app can
/// always be opened.
fn set_tray(app: &mut App, on: bool) {
    if on == app.tray {
        return;
    }
    app.tray = on;
    if on {
        update_tray(app, true, true);
    } else {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid(app));
        }
    }
}

fn refresh_tip(app: &mut App) {
    if app.tray && tray_tip(app) != app.tip {
        update_tray(app, false, false);
    }
}

// ---- The flyout -------------------------------------------------------------------------------

fn scale_of(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

pub fn panel_scale(hwnd: HWND) -> f32 {
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) }.is_ok() && client.right > 0 {
        scale_of(hwnd).min(client.right as f32 / panel::WIDTH)
    } else {
        scale_of(hwnd)
    }
}

fn flyout_rect(work: RECT, point: POINT, scale: f32, content_height: f32) -> (RECT, f32) {
    let avail_w = (work.right - work.left).max(1);
    let avail_h = (work.bottom - work.top).max(1);
    let margin = ((12.0 * scale) as i32).min((avail_w.min(avail_h) - 1) / 2);
    let w = ((panel::WIDTH * scale).round() as i32).clamp(1, avail_w - margin * 2);
    let scale = scale.min(w as f32 / panel::WIDTH);
    let h = ((content_height * scale).round() as i32).clamp(1, avail_h - margin * 2);
    let left = work.left + margin;
    let right = work.left + avail_w - w - margin;
    let top = work.top + margin;
    let bottom = work.top + avail_h - h - margin;
    let x = if point.x >= work.right { right } else if point.x <= work.left { left } else { (point.x - w / 2).clamp(left, right) };
    let y = if point.y >= work.bottom { bottom } else if point.y <= work.top { top } else { (point.y - h / 2).clamp(top, bottom) };
    (RECT { left: x, top: y, right: x + w, bottom: y + h }, scale)
}

fn panel_visible(app: &App) -> bool {
    unsafe { IsWindowVisible(app.panel).as_bool() }
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn animations_on() -> bool {
    // The tests can't turn Windows' own setting on: it is the user's.
    if cfg!(debug_assertions) && std::env::var_os("AUX_ANIMATIONS").is_some() {
        return true;
    }
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut windows::core::BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

/// Sizes, places and shows the flyout by its anchor (the widget, or the fallback tray icon).
fn place_panel(app: &mut App) {
    unsafe {
        let mon = MonitorFromPoint(app.anchor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut info).as_bool() {
            return;
        }
        let (mut dx, mut dy) = (96, 96);
        let scale = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() { dx as f32 / 96.0 } else { scale_of(app.panel) };
        let (r, layout_scale) = flyout_rect(info.rcWork, app.anchor, scale, panel::HEIGHT);
        app.target = r;
        app.grow_up = app.anchor.y > (info.rcWork.top + info.rcWork.bottom) / 2;
        app.ui.viewport = (r.bottom - r.top) as f32 / layout_scale;
        app.ui.scale = layout_scale;
        app.ui.scroll_to(app.ui.scroll);
        app.fading = animations_on();
        app.shown_at = Instant::now();
        app.ui.glow = 0.0;
        app.ui.sheet = look_behind(app, r, layout_scale);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if app.ui.sheet.is_some() {
            // Drawn before it shows, as working out the glass takes a moment. Placed twice: moving to a
            // screen with another scale, Windows first gives it a size of its own.
            for _ in 0..2 {
                let _ = SetWindowPos(app.panel, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE);
            }
            draw(app);
            app.shown_at = Instant::now();
        }
        // Drawing drops the sheet if the glass can't be made.
        if app.ui.sheet.is_some() {
            let _ = SetWindowPos(app.panel, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        } else {
            dress(app, false);
            let _ = SetLayeredWindowAttributes(app.panel, COLORREF(0), if app.fading { 0 } else { 255 }, LWA_ALPHA);
            let _ = SetWindowPos(app.panel, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_SHOWWINDOW);
        }
    }
}

fn show_panel(app: &mut App) {
    stop_recording(app);
    end_search(app); // it can be asked to show while it is open on the search
    app.ui.view = View::Main;
    app.ui.vol_open = false;
    app.ui.scroll_to(0.0);
    app.ui.main_scroll = 0.0;
    app.ui.hover = None;
    app.ui.pressed = None;
    app.ui.focus = None;
    app.ui.keyboard = false;
    app.ui.drag = None;
    app.ui.flags.startup = store::starts_with_windows();
    unsafe {
        let ident = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: app.main, uID: 1, ..Default::default() };
        let icon = Shell_NotifyIconGetRect(&ident).map(|r| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
        app.anchor = app.anchor_at.take().map(Ok).unwrap_or(icon).unwrap_or_else(|_| {
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            point
        });
        place_panel(app);
        start_fade(app);
        let _ = SetForegroundWindow(app.panel);
        let _ = SetFocus(Some(app.panel));
        show_shadow(app);
    }
    // Playlists change rarely; check again when the flyout opens after a while.
    if app.ui.signed_in() && app.playlists_at.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
        app.playlists_at = Some(Instant::now());
        engine::send("{\"t\":\"playlists\"}".into());
    }
    know_songs(app);
    sync_tick(app);
    invalidate(app.panel);
}

fn hide_panel(app: &mut App) {
    app.canvas = None; // released while hidden, and the picture of the screen with it
    app.ui.sheet = None;
    app.ui.drop_bitmaps();
    hide_shadow(app);
    app.ui.view = View::Main;
    stop_recording(app);
    end_search(app);
    app.ui.hover = None;
    app.ui.drag = None;
    app.ui.grab = None;
    app.ui.vol_open = false;
    unsafe {
        let _ = KillTimer(Some(app.panel), T_TICK);
        let _ = KillTimer(Some(app.panel), T_FADE);
        // Only its own: the taskbar widget may hold the mouse, for the drag that closed this.
        if GetCapture() == app.panel {
            let _ = ReleaseCapture();
        }
        let _ = ShowWindow(app.panel, SW_HIDE);
    }
    app.hidden_at = Instant::now();
    save_volume(app);
}

/// Sets the opening fade going, if there is one.
fn start_fade(app: &App) {
    if app.fading {
        unsafe {
            SetTimer(Some(app.panel), T_FADE, 8, None);
        }
    }
}

/// How solid the flyout is just now, and how far from its place, as it opens.
fn opening(app: &App) -> (u8, i32) {
    if !app.fading {
        return (255, 0);
    }
    let t = (app.shown_at.elapsed().as_secs_f32() / FADE_S).min(1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    let lift = ((1.0 - ease) * LIFT * app.ui.scale).round() as i32;
    ((ease * 255.0).round() as u8, if app.grow_up { lift } else { -lift })
}

/// One step of the opening fade and rise.
fn fade_step(app: &mut App) {
    let (alpha, dy) = opening(app);
    if alpha == 255 {
        app.fading = false;
        unsafe {
            let _ = KillTimer(Some(app.panel), T_FADE);
        }
    }
    let r = app.target;
    if let Some(Canvas::Glass(s)) = &app.canvas {
        s.show(app.panel, Some(POINT { x: r.left, y: r.top + dy }), alpha);
        show_shadow(app);
    } else {
        unsafe {
            let _ = SetLayeredWindowAttributes(app.panel, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(app.panel, None, r.left, r.top + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Sets the flyout's window up for glass, or back. Windows won't take pixels with their own opacity
/// from a window that was given one for the whole of it, until it stops being layered.
fn dress(app: &mut App, glass: bool) {
    if app.glass == glass {
        return;
    }
    app.glass = glass;
    let layered = WS_EX_LAYERED.0 as isize;
    unsafe {
        let style = GetWindowLongPtrW(app.panel, GWL_EXSTYLE);
        SetWindowLongPtrW(app.panel, GWL_EXSTYLE, style & !layered);
        SetWindowLongPtrW(app.panel, GWL_EXSTYLE, style | layered);
        if !glass {
            let _ = SetLayeredWindowAttributes(app.panel, COLORREF(0), opening(app).0, LWA_ALPHA);
            hide_shadow(app);
        }
    }
    apply_dwm(app.panel, &app.theme, glass);
}

/// The glass for a flyout at `r`, if it is to be made of it. A flyout already showing is made clear
/// first, or it would be in the picture of what is behind it.
fn look_behind(app: &mut App, r: RECT, scale: f32) -> Option<glass::Sheet> {
    if !app.ui.flags.glass {
        return None;
    }
    if panel_visible(app) {
        unsafe {
            match &app.canvas {
                Some(Canvas::Glass(s)) => s.show(app.panel, None, 0),
                _ => _ = SetLayeredWindowAttributes(app.panel, COLORREF(0), 0, LWA_ALPHA),
            }
            hide_shadow(app);
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
    }
    glass::Sheet::over(r, scale)
}

/// Glass was turned on or off in Settings, or the flyout changed size: makes the flyout again where it
/// is, fading in as when it opens.
fn remake(app: &mut App) {
    unsafe {
        let _ = GetWindowRect(app.panel, &mut app.target);
    }
    app.ui.sheet = look_behind(app, app.target, panel_scale(app.panel));
    app.canvas = None;
    if app.ui.flags.glass {
        app.fading = animations_on();
        app.shown_at = Instant::now();
        draw(app);
        start_fade(app);
        fade_step(app);
    }
    invalidate(app.panel);
}

/// The glass flyout's shadow follows it, just beneath it.
fn show_shadow(app: &App) {
    let Some((hwnd, Some(s))) = &app.shadow else { return };
    if !panel_visible(app) {
        return;
    }
    let (alpha, dy) = opening(app);
    let m = glass::Sheet::around(app.ui.scale);
    s.show(*hwnd, Some(POINT { x: app.target.left - m, y: app.target.top - m + dy }), alpha);
    unsafe {
        let _ = SetWindowPos(*hwnd, Some(app.panel), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

fn hide_shadow(app: &mut App) {
    if let Some((hwnd, surface)) = &mut app.shadow {
        *surface = None;
        unsafe {
            let _ = ShowWindow(*hwnd, SW_HIDE);
        }
    }
}

/// Gives the shadow new pixels, making its window the first time.
fn change_shadow(app: &mut App, w: i32, h: i32, px: &[[u8; 4]]) {
    if app.shadow.is_none() {
        let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let made = unsafe { CreateWindowExW(style, HOST_CLASS, w!("Aux shadow"), WS_POPUP, 0, 0, w, h, None, None, Some(app.inst), None) };
        app.shadow = made.ok().map(|hwnd| (hwnd, None));
    }
    let Some((_, surface)) = &mut app.shadow else { return };
    if surface.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
        *surface = Surface::new(&app.gfx, w, h);
    }
    if let Some(s) = surface {
        s.fill(px);
    }
    show_shadow(app);
}

/// Keeps the progress ticking only while it can be seen and is moving.
fn sync_tick(app: &App) {
    unsafe {
        if panel_visible(app) && app.ui.now.active && !app.ui.now.paused {
            SetTimer(Some(app.panel), T_TICK, 500, None);
        } else {
            let _ = KillTimer(Some(app.panel), T_TICK);
        }
    }
}

/// What's playing changed: the flyout, the widget, the progress timers and the tray tooltip
/// all follow it.
fn now_changed(app: &mut App) {
    know_songs(app);
    refresh_tip(app);
    sync_tick(app);
    sync_band(app);
    invalidate(app.panel);
}

/// Glides the list by `dy` (wheel and arrow keys) instead of jumping. The glide moves a step
/// each time the flyout is drawn and asks for the next frame until it arrives (see paint), so it
/// keeps to the screen's refresh rather than to a timer's 16 ms tick.
fn glide(app: &mut App, dy: f32) {
    if !app.ui.gliding() {
        app.glide_at = Instant::now();
    }
    app.ui.glide_by(dy);
    if !animations_on() {
        app.ui.glide_end();
    }
    invalidate(app.panel);
}

/// How far one wheel notch moves a list: Windows' "lines to scroll" setting (3 unless changed), a
/// row per line, and a whole list's height for its "one screen at a time" choice.
fn wheel_step(app: &App) -> f32 {
    let mut lines = 3u32;
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    if lines == u32::MAX { app.ui.list_height.max(panel::STEP) } else { panel::STEP * lines.clamp(1, 10) as f32 }
}

/// Hover follows the list as it moves under a still pointer.
fn hover_at_cursor(app: &mut App) {
    if app.ui.drag.is_some() {
        return;
    }
    let s = app.ui.scale.max(0.1);
    let mut p = POINT::default();
    unsafe {
        app.ui.hover = if GetCursorPos(&mut p).is_ok() && ScreenToClient(app.panel, &mut p).as_bool() {
            app.ui.hit(p.x as f32 / s, p.y as f32 / s)
        } else {
            None
        };
    }
}

/// Asks for a playlist's songs unless they are loaded or loading.
fn load_tracks(app: &mut App, i: usize) {
    let Some(pl) = app.ui.playlist(i).cloned() else { return };
    let stale = app.ui.tracks.get(&pl.id).is_none_or(|t| !t.loading && (t.msg.is_some() || t.ask || !t.readable && pl.own));
    if stale {
        app.ui.tracks.insert(pl.id.clone(), Tracks { loading: true, ..Default::default() });
        engine::send(format!("{{\"t\":\"tracks\",\"id\":{}}}", js(&pl.id)));
    }
}

/// While the flyout is open, loads the songs of the playlist playing (once), so it can tell a song
/// Spotify added after them. A list that failed to load is left for opening the playlist to retry.
fn know_songs(app: &mut App) {
    if !app.ui.now.ctx.is_empty() {
        app.ui.home = app.ui.now.ctx.clone();
    } else if app.ui.home.is_empty() {
        app.ui.home = app.last.as_ref().map(|l| l.uri.clone()).unwrap_or_default();
    }
    if !panel_visible(app) {
        return;
    }
    let Some(i) = app.ui.source() else { return };
    if app.ui.playlist(i).is_some_and(|p| !app.ui.tracks.contains_key(&p.id)) {
        load_tracks(app, i);
    }
}

/// Shows a song as playing at once, before Spotify confirms it (that takes up to a second or
/// two while the audio loads). Spotify's next state replaces this guess.
fn show_playing(app: &mut App, ctx: &str, tr: &Track) {
    let now = &mut app.ui.now;
    now.active = true;
    now.paused = false;
    now.pos_ms = 0.0;
    now.at = Instant::now();
    now.dur_ms = tr.ms as f64;
    now.name = tr.name.clone();
    now.artists = tr.artists.clone();
    now.uri = tr.uri.clone();
    now.from.clear();
    now.ctx = ctx.to_string();
    // The album art comes with Spotify's state; until then the note stands in.
    now.img.clear();
    tidy_art(app);
    app.ahead.uri = Some(tr.uri.clone());
    app.ahead.touch();
}

/// Frees the covers that nothing shows any more.
fn tidy_art(app: &mut App) {
    let last = app.last.as_ref().map_or("", |l| &l.img);
    app.ui.tidy_art(last);
}

/// Next (`step` 1) or previous (-1). The first press goes straight to Spotify. Presses that
/// follow within a moment show each song at once but send nothing until they stop; then one
/// jump goes to the last song, so a burst costs Spotify one song load instead of one each.
fn skip(app: &mut App, step: isize) {
    let burst = app.skip_to.is_some() || app.skip_at.elapsed() < Duration::from_millis(400);
    app.skip_at = Instant::now();
    match neighbour(app, step) {
        Some(j) if burst => {
            show_playing(app, &j.ctx, &j.track);
            app.skip_to = Some(j);
            unsafe {
                SetTimer(Some(app.main), T_SKIP, 300, None);
            }
        }
        // The end of the playlist, mid-burst: stay on the last song shown.
        _ if app.skip_to.is_some() => unsafe {
            SetTimer(Some(app.main), T_SKIP, 300, None);
        },
        guess => {
            engine::send(if step > 0 { "{\"t\":\"next\"}" } else { "{\"t\":\"prev\"}" }.into());
            if let Some(j) = guess {
                show_playing(app, &j.ctx, &j.track);
            }
        }
    }
}

/// Makes the jump a burst of skips ended on.
fn jump(app: &mut App) {
    let Some(j) = app.skip_to.take() else { return };
    app.ahead.touch();
    // By its address, which still finds it if the playlist has changed since; a song in there twice
    // only by its place.
    let twice = songs_of(app, &j.ctx).is_some_and(|s| s.iter().filter(|t| t.uri == j.track.uri).count() > 1);
    play(app, &j.ctx, if twice { From::Index(j.at) } else { From::Song(&j.track.uri) });
}

/// Drops the jump a burst of skips is waiting to make: something newer was asked for. What plays
/// is shown again with Spotify's next state.
fn drop_jump(app: &mut App) {
    if app.skip_to.take().is_some() {
        app.ahead.uri = None;
        unsafe {
            let _ = KillTimer(Some(app.main), T_SKIP);
        }
    }
}

/// The loaded songs of the playlist with this address.
fn songs_of<'a>(app: &'a App, ctx: &str) -> Option<&'a [Track]> {
    let pl = app.ui.playlists.as_ref()?.iter().find(|p| p.uri == ctx)?;
    app.ui.tracks.get(&pl.id).map(|t| t.items.as_slice())
}

/// The song `step` places from the current one in its playlist, passing over those that can't
/// play, when that is certain: the playlist's songs are loaded, shuffle and repeat-one are off, and
/// the current song is in there once, or is one a burst of skips has come to.
fn neighbour(app: &App, step: isize) -> Option<Jump> {
    let n = &app.ui.now;
    if !n.active || n.shuffle || n.repeat == 2 {
        return None;
    }
    let items = songs_of(app, &n.ctx)?;
    let mut at = match &app.skip_to {
        Some(j) if j.ctx == n.ctx => j.at,
        _ => {
            let mut places = items.iter().enumerate().filter(|(_, t)| t.uri == n.uri).map(|(i, _)| i);
            match (places.next(), places.next()) {
                (Some(i), None) => i,
                _ => return None,
            }
        }
    } as isize;
    for _ in 0..items.len() {
        at += step;
        if n.repeat == 1 {
            at = at.rem_euclid(items.len() as isize);
        }
        let track = items.get(usize::try_from(at).ok()?)?;
        if !track.uri.is_empty() {
            return Some(Jump { ctx: n.ctx.clone(), at: at as usize, track: track.clone() });
        }
    }
    None
}

// ---- Searching for songs ----------------------------------------------------------------------

/// Empties the search and forgets what it found: nothing of it outlives its screen.
fn end_search(app: &mut App) {
    unsafe {
        let _ = KillTimer(Some(app.panel), T_SEARCH);
        let _ = KillTimer(Some(app.panel), T_CARET);
    }
    app.ui.search.end();
    app.ui.sifting = false;
    tidy_art(app);
    app.ui.caret_at = None;
    tell_caret(app);
}

/// While the search is open, loads the songs of the user's own playlists that aren't here yet, one
/// playlist at a time, so they can be searched. They stay until Aux closes or the playlist changes.
fn read_library(app: &mut App) {
    if app.ui.view != View::Search {
        return;
    }
    if let Some(i) = app.ui.next_unread() {
        load_tracks(app, i);
    }
}

/// Plays the `j`th song of a playlist, which then goes on from there.
fn play_song(app: &mut App, pl: &Playlist, j: usize) {
    let tr = app.ui.tracks.get(&pl.id).and_then(|t| t.items.get(j)).cloned();
    // A newly liked song goes to the top and moves the others down, but each is in there once. A
    // playlist may have a song twice, so there its place counts.
    let from = match &tr {
        Some(tr) if panel::is_liked(&pl.uri) => From::Song(&tr.uri),
        _ => From::Index(j),
    };
    play(app, &pl.uri, from);
    if let Some(tr) = tr {
        show_playing(app, &pl.uri, &tr);
    }
}

/// The text in the search box changed: looks through the songs already here at once, and asks
/// Spotify once the typing pauses.
fn typed(app: &mut App) {
    let query = app.ui.search.query();
    app.ui.look();
    app.ui.scroll_to(0.0);
    app.ui.hover = None;
    if app.ui.sifting {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(app.panel), T_SEARCH);
        if query == app.ui.search.asked {
            return;
        }
        if query.chars().count() < panel::SEARCH_MIN {
            app.ui.search.forget();
            tidy_art(app);
        } else {
            SetTimer(Some(app.panel), T_SEARCH, SEARCH_PAUSE, None);
        }
    }
}

/// Searches for what is typed, unless that is what was asked for last.
fn search(app: &mut App) {
    unsafe {
        let _ = KillTimer(Some(app.panel), T_SEARCH);
    }
    if app.ui.sifting {
        return; // the open playlist's songs are all here
    }
    let s = &mut app.ui.search;
    let query = s.query();
    if query.is_empty() || (query == s.asked && s.msg.is_none()) {
        return;
    }
    s.number += 1;
    s.loading = true;
    s.msg = None;
    engine::send(format!("{{\"t\":\"search\",\"n\":{},\"q\":{}}}", s.number, js(&query)));
    s.asked = query;
    app.ui.look();
    if app.ui.status == Status::Failed && !engine::ready() {
        app.ui.forget_pending(); // there is no player page to answer
    }
    invalidate(app.panel);
}

/// The caret moved: it shows, and starts its blink again.
fn caret_moved(app: &mut App) {
    app.ui.search.caret = true;
    unsafe {
        let blink = GetCaretBlinkTime();
        if blink == u32::MAX || blink == 0 {
            let _ = KillTimer(Some(app.panel), T_CARET);
        } else {
            SetTimer(Some(app.panel), T_CARET, blink, None);
        }
    }
    invalidate(app.panel);
}

/// Tells Windows where the caret is: input methods open their windows there, and Magnifier follows
/// it. Windows' own caret stays hidden; the flyout draws one.
fn tell_caret(app: &mut App) {
    let s = app.ui.scale;
    let at = app.ui.caret_at.filter(|_| app.ui.editing()).map(|(x, y)| POINT { x: (x * s).round() as i32, y: (y * s).round() as i32 });
    if at == app.caret {
        return;
    }
    unsafe {
        match at {
            Some(p) => {
                if app.caret.is_none() {
                    caret_moved(app);
                    let _ = CreateCaret(app.panel, None, 1, (18.0 * s) as i32);
                }
                let _ = SetCaretPos(p.x, p.y);
                let context = ImmGetContext(app.panel);
                if !context.is_invalid() {
                    let _ = ImmSetCompositionWindow(context, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: p, ..Default::default() });
                    let _ = ImmReleaseContext(app.panel, context);
                }
            }
            None => {
                let _ = KillTimer(Some(app.panel), T_CARET);
                let _ = DestroyCaret();
            }
        }
    }
    app.caret = at;
}

/// A key in the search box that moves the caret, deletes or searches. False for the keys that do
/// what they do everywhere (Tab, Escape, the page keys).
fn box_key(app: &mut App, key: VIRTUAL_KEY, shift: bool, ctrl: bool) -> bool {
    let line = app.ui.search.line(&app.gfx);
    let f = &mut app.ui.search.field;
    let step = |f: &field::Field, back: bool| match &line {
        _ if ctrl => f.word(back),
        Some(l) => l.step(f.caret(), back),
        None => f.caret(),
    };
    match key {
        VK_TAB | VK_ESCAPE | VK_PRIOR | VK_NEXT | VK_F12 => return false,
        VK_LEFT | VK_RIGHT => {
            let back = key == VK_LEFT;
            let selection = f.selection();
            // Without Shift, an arrow goes to that end of what was selected.
            let to = match (selection.is_empty() || shift || ctrl, back) {
                (true, _) => step(f, back),
                (false, true) => selection.start,
                (false, false) => selection.end,
            };
            f.go(to, shift);
        }
        VK_HOME => f.go(0, shift),
        VK_END => f.go(usize::MAX, shift),
        VK_DELETE => {
            let to = step(f, false);
            f.delete(to);
            typed(app);
        }
        VK_RETURN => search(app),
        VK_DOWN => app.ui.first_found(),
        _ => return true,
    }
    caret_moved(app);
    true
}

/// A character typed in the flyout. Letters go to the search box from anywhere a list shows, opening
/// it first; Space stays play and pause until the box is in use.
fn panel_char(app: &mut App, unit: u16) {
    let text = unit >= 0x20 && unit != 0x7F;
    if !app.ui.editing() {
        let searches = app.ui.searchable() && !app.ui.vol_open;
        if !text || unit == 0x20 || !searches {
            return;
        }
        if !app.ui.box_open() {
            act(app, Act::Search);
        }
        app.ui.focus = Some(Act::SearchBox);
    }
    let hwnd = app.panel;
    let line = app.ui.search.line(&app.gfx);
    let s = &mut app.ui.search;
    let high = s.high.take();
    let f = &mut s.field;
    match unit {
        // Ctrl+A, C, V and X, Backspace, and Ctrl+Backspace, as Windows sends them.
        0x01 => f.select_all(),
        0x03 => field::copy(hwnd, f.selected()),
        0x16 => f.insert(&field::paste(hwnd)),
        0x18 if !f.selection().is_empty() => {
            field::copy(hwnd, f.selected());
            f.delete(0);
        }
        0x08 => {
            let to = line.map_or(0, |l| l.step(f.caret(), true));
            f.delete(to);
        }
        0x7F => {
            let to = f.word(true);
            f.delete(to);
        }
        0xD800..0xDC00 => {
            s.high = Some(unit);
            return;
        }
        0xDC00..0xE000 => match high {
            Some(high) => f.insert(&[high, unit]),
            None => return,
        },
        // Not the Space that pressed the button which opened or emptied the box.
        0x20 if f.is_empty() => return,
        _ if text => f.insert(&[unit]),
        _ => return,
    }
    typed(app);
    caret_moved(app);
}

fn toast(app: &mut App, msg: impl Into<String>) {
    app.ui.toast = Some(msg.into());
    unsafe {
        SetTimer(Some(app.panel), T_TOAST, 4000, None);
    }
    invalidate(app.panel);
}

fn paint(app: &mut App) {
    unsafe {
        let _ = ValidateRect(Some(app.panel), None);
    }
    if panel_visible(app) {
        draw(app);
    }
}

fn draw(app: &mut App) {
    let hwnd = app.panel;
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
        let scale = panel_scale(hwnd);
        app.ui.scale = scale;
        app.ui.allowing &= auth::under_way();
        app.ui.viewport = h as f32 / scale;
        let dpi = scale * 96.0;
        if app.ui.sheet.as_ref().is_some_and(|s| !s.fits(w, h, scale)) {
            app.ui.sheet = None;
        }
        let glass = app.ui.sheet.is_some();
        let fits = match &app.canvas {
            Some(Canvas::Glass(s)) => glass && (s.w, s.h) == (w as i32, h as i32),
            Some(Canvas::Window(_)) => !glass,
            None => false,
        };
        if !fits {
            app.ui.drop_bitmaps();
            app.canvas = if glass {
                Surface::new(&app.gfx, w as i32, h as i32).map(Canvas::Glass)
            } else {
                dress(app, false);
                app.gfx.target(hwnd, w, h, dpi).ok().map(Canvas::Window)
            };
        }
        let rt: ID2D1RenderTarget = match &app.canvas {
            Some(Canvas::Window(rt)) => {
                let size = rt.GetPixelSize();
                if size.width != w || size.height != h {
                    let _ = rt.Resize(&D2D_SIZE_U { width: w, height: h });
                }
                (**rt).clone()
            }
            Some(Canvas::Glass(s)) if s.begin() => (*s.rt).clone(),
            _ => {
                // Glass can't be drawn: the plain flyout next time.
                if app.ui.sheet.take().is_some() {
                    app.canvas = None;
                    invalidate(hwnd);
                }
                return;
            }
        };
        rt.SetDpi(dpi, dpi);
        // A glide moves on by the time since the last frame.
        let dt = app.glide_at.elapsed().as_secs_f32().min(0.05);
        app.glide_at = Instant::now();
        let gliding = app.ui.glide_step(dt);
        // With Windows' animations off, the light under a press changes at once.
        let changing = app.ui.glow_step(if animations_on() { dt } else { 1.0 });
        if gliding {
            hover_at_cursor(app);
        }
        rt.BeginDraw();
        rt.Clear(Some(&if glass { D2D1_COLOR_F::default() } else { app.theme.bg.f(1.0) }));
        if let Ok(p) = Paint::new(&rt, &app.gfx) {
            app.ui.render(&p, &app.theme, Instant::now());
        }
        #[cfg(debug_assertions)]
        preview::keep_frame(&rt);
        // In a plain window EndDraw waits for the screen's refresh, so asking again draws the glide's
        // next frame at the refresh rate.
        let failed = rt.EndDraw(None, None).is_err() || glass && app.ui.sheet.is_none();
        if failed {
            app.canvas = None;
        } else if glass {
            dress(app, true);
            if let Some(Canvas::Glass(s)) = &app.canvas {
                s.show(hwnd, None, opening(app).0);
            }
            if let Some((w, h, px)) = app.ui.sheet.as_mut().and_then(|s| s.take_shadow()) {
                change_shadow(app, w, h, &px);
            }
            if gliding || changing {
                let _ = DwmFlush(); // the wait that EndDraw does for a plain window
            }
        }
        if failed || gliding || changing {
            invalidate(hwnd);
        }
    }
    flush_images(app);
    tell_caret(app);
    access::publish(app);
}

/// Opens the flyout, or closes it if open. A click that closed it by taking the focus away
/// doesn't open it again straight after.
fn toggle_panel(app: &mut App) {
    if panel_visible(app) {
        hide_panel(app);
    } else if app.hidden_at.elapsed() > Duration::from_millis(300) {
        show_panel(app);
    }
}

// ---- The taskbar widget -------------------------------------------------------------------------

fn band_shows(app: &App) -> band::Shown {
    band::shown(&app.ui.now, app.last.as_ref(), !app.ui.library())
}

/// A press on one of the widget's controls.
fn band_act(app: &mut App, hit: band::Hit) {
    match hit {
        band::Hit::Toggle => act(app, Act::Toggle),
        band::Hit::Prev => act(app, Act::Prev),
        band::Hit::Next => act(app, Act::Next),
        band::Hit::Resume => resume_last(app),
        band::Hit::Open => {
            let r = app.band.as_ref().map(|b| b.screen_rect()).unwrap_or_default();
            app.anchor_at = Some(POINT { x: (r.left + r.right) / 2, y: r.top });
            toggle_panel(app);
        }
    }
    sync_band(app);
}

/// Shows and draws the taskbar widget to match what's playing. It is always there: it is how
/// the app is opened (the tray icon stands in only while it can't be shown).
fn sync_band(app: &mut App) {
    if app.band.as_ref().is_none_or(|b| !b.alive()) {
        let saved = store::get_u32("BandX", u32::MAX);
        app.band = band::Band::create(app.inst, app.main, WM_BUTTONS, (saved != u32::MAX).then_some(saved), store::band_display());
        unsafe {
            SetTimer(Some(app.main), T_WATCH, 3000, None);
        }
    } else if app.band.as_ref().is_some_and(|b| !b.visible() && !b.knows_buttons()) {
        if let Some(b) = app.band.as_mut() {
            b.relayout();
        }
    }
    let shown = band_shows(app);
    let px = (COVER_DIP * app.band.as_ref().map_or(1.0, |b| b.scale())).ceil() as u32;
    app.ui.request_cover(&shown.img, px);
    let cover = app.ui.images.get(&shown.img).filter(|i| !i.px.is_empty()).map(|i| (i.size, i.px.as_slice()));
    if let Some(b) = app.band.as_mut() {
        let style = band::Style { light: app.taskbar_light, accent: app.theme.accent, text: app.ui.flags.band_text };
        b.update(&app.gfx, &app.ui.now, &shown, cover, style);
    }
    // The widget is placed once the taskbar's buttons are known (so it never covers them). If
    // that takes too long, or it can't be made, the tray icon stands in so the app can be opened.
    let placed = app.band.as_ref().is_some_and(|b| b.alive() && (b.placed() || b.arrived_within(BAND_GRACE)));
    set_tray(app, !placed);
    flush_images(app);
    unsafe {
        // The progress line comes with the song's name; without it nothing on the widget moves.
        if app.ui.now.active && !app.ui.now.paused && app.ui.flags.band_text {
            SetTimer(Some(app.main), T_BAND, 1000, None);
        } else {
            let _ = KillTimer(Some(app.main), T_BAND);
        }
    }
}

/// Where a playlist starts.
enum From<'a> {
    Index(usize),
    /// The song with this URI.
    Song(&'a str),
    /// The song it was on last, or its first song if Spotify refuses that one (it may have left
    /// the playlist, or never have been in it).
    Last(&'a str),
    /// The song in this place, with shuffle on. Without one (the playlist's length isn't known)
    /// the page goes on from the first song to a random one.
    Shuffled(Option<usize>),
}

/// A random place in a playlist to start shuffling from: of a song that can play, once they are all
/// loaded. None when its length isn't known.
fn random_start(pl: &Playlist, songs: Option<&Tracks>) -> Option<usize> {
    let count = usize::try_from(pl.count).unwrap_or(0);
    let pick = |n: usize| (n > 0).then(|| (RandomState::new().hash_one(n) % n as u64) as usize);
    match songs.filter(|t| t.readable && !t.items.is_empty() && t.items.len() >= count) {
        Some(t) => {
            let can: Vec<usize> = (0..t.items.len()).filter(|&i| !t.items[i].uri.is_empty()).collect();
            pick(can.len()).map(|i| can[i])
        }
        None => pick(count),
    }
}

/// Asks the page to play a playlist.
fn play(app: &mut App, playlist: &str, from: From) {
    drop_jump(app);
    let from = match from {
        From::Index(i) => format!("\"offset\":{i}"),
        From::Song(uri) => format!("\"uri\":{}", js(uri)),
        From::Last(uri) => format!("\"uri\":{},\"last\":true", js(uri)),
        From::Shuffled(Some(i)) => format!("\"shuffle\":true,\"offset\":{i}"),
        From::Shuffled(None) => "\"shuffle\":true".to_string(),
    };
    engine::send(format!("{{\"t\":\"play\",\"context\":{},{from}}}", js(playlist)));
}

/// The widget's play button while nothing plays: the last playlist again, from the song it was
/// on. Before the player is ready it opens the flyout instead, where the state shows.
fn resume_last(app: &mut App) {
    match app.last.clone() {
        Some(l) if app.ui.status == Status::Ready => play(app, &l.uri, if l.track.is_empty() { From::Index(0) } else { From::Last(&l.track) }),
        _ => show_panel(app),
    }
}

/// Keeps the last playlist up to date: the one playing (when it is one of the user's), with its
/// name and cover from the library and the song it is on. Spotify still names the playlist while
/// it plays songs of its own choice after it, so a song known not to be in it isn't kept. Written
/// only when something changed.
fn remember_last(app: &mut App) {
    let now = &app.ui.now;
    if !now.active || now.ctx.is_empty() {
        return;
    }
    let Some(pl) = app.ui.playlists.as_ref().and_then(|l| l.iter().find(|p| p.uri == now.ctx)) else { return };
    let track = match app.ui.plays_in(pl) {
        Some(false) => app.last.as_ref().filter(|l| l.uri == pl.uri && l.track != now.uri).map(|l| l.track.clone()).unwrap_or_default(),
        _ => now.uri.clone(),
    };
    let l = store::LastPlayed { uri: pl.uri.clone(), name: pl.name.clone(), img: pl.img.clone(), track };
    if app.last.as_ref() != Some(&l) {
        l.save();
        app.last = Some(l);
    }
}

fn save_band_place(app: &App) {
    let Some(b) = app.band.as_ref() else { return };
    if let Some(x) = b.left_dip() {
        store::set_u32("BandX", x);
        store::set_band_display(b.home());
    }
}

/// In a mouse message's wParam: the left button is down.
const MK_LBUTTON: usize = 1;

extern "system" fn band_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let x = (lparam.0 & 0xFFFF) as i16 as i32;
        // The pointer on screen when this message was made (GetCursorPos would say where it is
        // by now). A drag follows it in screen terms, as the widget moves under it.
        let screen = || {
            let mut p = POINT { x, y: (lparam.0 >> 16 & 0xFFFF) as i16 as i32 };
            let _ = ClientToScreen(hwnd, &mut p);
            p
        };
        match msg {
            WM_MOUSEMOVE => {
                let p = screen();
                // The button is up but its release never came (another program took it): without
                // this the widget would follow the pointer until the next click.
                if wparam.0 & MK_LBUTTON == 0 && with(|a| a.band.as_ref().is_some_and(|b| b.pressed())) == Some(true) {
                    let _ = ReleaseCapture(); // ends the press, in WM_CAPTURECHANGED
                }
                with(|a| {
                    if a.band.as_mut().is_some_and(|b| b.mouse_move(x, p)) {
                        // Lifted: the flyout, open where the widget was, would be left behind.
                        if panel_visible(a) && a.band.as_ref().is_some_and(|b| b.dragging) {
                            hide_panel(a);
                        }
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|a| {
                    if a.band.as_mut().is_some_and(|b| b.mouse_leave()) {
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let p = screen();
                with(|a| {
                    if let Some(b) = a.band.as_mut() {
                        b.mouse_down(x, p);
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let p = screen();
                with(|a| {
                    let Some((hit, dragged)) = a.band.as_mut().map(|b| b.mouse_up(x, p)) else { return };
                    if dragged {
                        save_band_place(a);
                    }
                    match hit {
                        Some(hit) => band_act(a, hit),
                        None => sync_band(a),
                    }
                });
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                // Capture was taken away mid-press: forget the press (a drag is let go where it got to),
                // or the next pointer move over the widget would start dragging it.
                with(|a| {
                    let Some((pressed, dragged)) = a.band.as_mut().map(|b| b.cancel_press()) else { return };
                    if dragged {
                        save_band_place(a);
                    }
                    if pressed {
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            WM_GETOBJECT if lparam.0 as i32 == OBJID_CLIENT.0 && !band::LOOKING.load(Ordering::SeqCst) => {
                with(|a| access::object_result(a, hwnd, wparam)).unwrap_or(LRESULT(0))
            }
            access::WM_ACCESS_ACTION => {
                if let Some(hit) = band::Hit::ALL.into_iter().find(|h| h.child_id() == wparam.0 as i32) {
                    with(|a| band_act(a, hit));
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == band::T_GLIDE => {
                with(|a| {
                    if a.band.as_mut().is_some_and(|b| b.glide_step()) {
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            // Right-click offers only Quit. Handled here: left to DefWindowProc, it would reach
            // the taskbar's own menu.
            WM_RBUTTONUP => {
                // Not in the middle of a press or drag.
                if with(|a| a.band.as_ref().is_some_and(|b| b.pressed())) == Some(false) {
                    quit_menu();
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN | WM_CONTEXTMENU => LRESULT(0),
            // Left to DefWindowProc, a click would activate the taskbar and take the keyboard from
            // the program in use. Opening the flyout activates that by itself.
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                LRESULT(1)
            }
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn flush_images(app: &mut App) {
    for (url, size) in std::mem::take(&mut app.ui.want) {
        engine::send(format!("{{\"t\":\"image\",\"key\":{},\"url\":{},\"size\":{size}}}", js(&url), js(&url)));
    }
}

// ---- Messages from the player page ------------------------------------------------------------

/// A song as the page sends it.
fn track(v: &Value) -> Track {
    Track {
        name: text(v, "name"),
        artists: text(v, "artists"),
        uri: text(v, "uri"),
        ms: v.get("ms").and_then(Value::f64).unwrap_or(0.0) as u64,
        img: text(v, "img"),
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::str).unwrap_or("").to_string()
}

fn on_engine(app: &mut App, raw: &str) {
    let Some(v) = json::parse(raw) else { return };
    let kind = text(&v, "t");
    match kind.as_str() {
        "loaded" => {
            let refresh = store::refresh_token();
            let init = format!(
                "{{\"t\":\"init\",\"refresh\":{},\"client\":{},\"volume\":{},\"autoplay\":{}}}",
                refresh.as_deref().map(js).unwrap_or_else(|| "null".into()),
                js(&store::client_id()),
                app.ui.volume,
                // Debug builds only: AUX_AUTOPLAY=1 plays the first playlist once the player
                // is ready, so playback can be checked without clicking.
                cfg!(debug_assertions) && std::env::var_os("AUX_AUTOPLAY").is_some()
            );
            // Ahead of anything asked for while the page loaded, which needs the sign-in.
            engine::set_ready(init);
        }
        "status" => {
            let msg = text(&v, "msg");
            let s = text(&v, "s");
            app.ui.status_msg = msg.clone();
            match s.as_str() {
                "signedOut" => {
                    // A sign-in still open in the browser keeps "Waiting" unless it failed.
                    if !(app.ui.status == Status::Waiting && msg.is_empty()) {
                        app.ui.status = Status::SignedOut;
                    }
                    app.ui.remembered = false;
                    app.ui.playlists = None;
                    app.ui.tracks.clear();
                    end_search(app);
                    app.ui.now = panel::Playing::default();
                    app.ui.adding = false;
                    app.playlists_at = None;
                }
                "connecting" => {
                    if app.ui.status != Status::Ready {
                        app.ui.status = Status::Connecting;
                    }
                }
                // Spotify dropped the player for a moment; the SDK connects it again.
                "reconnecting" => app.ui.status = Status::Connecting,
                // The player can't run (no Premium, or this PC can't run it): say why and offer Retry.
                "failed" => app.ui.status = Status::Failed,
                "ready" => {
                    app.ui.status = Status::Ready;
                    app.restarts = 0;
                }
                _ => {
                    // An error from the player: keep the panel usable and say what happened.
                    if app.ui.signed_in() {
                        toast(app, msg);
                    } else {
                        app.ui.status = Status::Failed;
                    }
                }
            }
            if app.ui.status == Status::Connecting && app.playlists_at.is_none() {
                app.playlists_at = Some(Instant::now());
            }
            sync_keys(app);
            now_changed(app);
        }
        "refresh" => {
            let token = v.get("token").and_then(Value::str);
            app.ui.remembered = token.is_some();
            store::set_refresh_token(token);
        }
        "authUrl" => {
            // The setup page is waiting to send the browser on to Spotify.
            let url = text(&v, "url");
            // It goes into a reply's header and to the browser, so nothing that could end either early.
            let plain = url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'));
            if !plain || !url.starts_with("https://accounts.spotify.com/authorize?") {
                return;
            }
            let (more, msg) = match text(&v, "more").as_str() {
                "add" => (auth::More::AddSongs, "Allow adding songs in your browser"),
                "liked" => (auth::More::LikedSongs, "Allow liked songs in your browser"),
                _ => return auth::provide_url(&url),
            };
            if auth::begin_more(app.main, WM_AUTH, &store::client_id(), &url, more) {
                app.ui.allowing = more == auth::More::LikedSongs;
                toast(app, msg);
                open_in_browser(&url);
            } else {
                toast(app, format!("Another program is using {}.", auth::ADDR));
            }
        }
        "added" => {
            app.ui.adding = false;
            if v.get("ok").and_then(Value::bool) == Some(true) {
                let id = text(&v, "id");
                // The playlists may have loaded again with the song in them before this came.
                let snapshot = text(&v, "snapshot");
                let counted = app.ui.playlists.iter().flatten().any(|p| p.id == id && !snapshot.is_empty() && p.snapshot == snapshot);
                if let Some(t) = app.ui.tracks.get_mut(&id).filter(|t| !counted && t.readable && !t.loading) {
                    t.items.push(track(&v));
                    app.ui.look();
                }
                if let Some(p) = app.ui.playlists.as_mut().and_then(|l| l.iter_mut().find(|p| p.id == id)) {
                    if !counted && p.count >= 0 {
                        p.count += 1;
                    }
                    p.snapshot = snapshot;
                    let msg = format!("Added to {}", p.name);
                    toast(app, msg);
                }
            } else if let Some(msg) = v.get("msg").and_then(Value::str).filter(|m| !m.is_empty()) {
                toast(app, msg);
            }
            invalidate(app.panel);
        }
        "playlists" => {
            match v.get("items") {
                Some(Value::Array(items)) => {
                    app.ui.plan = text(&v, "plan");
                    // An open playlist is followed by id: the new list may be in another order.
                    let open = match app.ui.view {
                        View::Playlist(i) => app.ui.playlist(i).map(|p| p.id.clone()),
                        _ => None,
                    };
                    let before = app.ui.playlists.replace(
                        items
                            .iter()
                            .map(|p| Playlist {
                                id: text(p, "id"),
                                uri: text(p, "uri"),
                                name: text(p, "name"),
                                own: p.get("own").and_then(Value::bool).unwrap_or(false),
                                count: p.get("count").and_then(Value::f64).map(|n| n as i64).unwrap_or(-1),
                                img: text(p, "img"),
                                snapshot: text(p, "snapshot"),
                            })
                            .collect(),
                    );
                    // Songs changed elsewhere (on a phone, say) are loaded again when next needed.
                    for p in app.ui.playlists.iter().flatten() {
                        if before.iter().flatten().any(|b| b.id == p.id && b.snapshot != p.snapshot) {
                            app.ui.tracks.remove(&p.id);
                        }
                    }
                    app.ui.playlists_msg = None;
                    // The last playlist takes its current name and cover, and is forgotten once it
                    // is no longer in the library.
                    if let Some(l) = app.last.take() {
                        let found = app.ui.playlists.as_ref().and_then(|ls| ls.iter().find(|p| p.uri == l.uri));
                        match found {
                            Some(p) => {
                                let fresh = store::LastPlayed { name: p.name.clone(), img: p.img.clone(), ..l.clone() };
                                if fresh != l {
                                    fresh.save();
                                }
                                app.last = Some(fresh);
                            }
                            None => store::LastPlayed::forget(),
                        }
                    }
                    remember_last(app);
                    sync_band(app);
                    if let Some(id) = open {
                        let at = app.ui.playlists.as_ref().and_then(|l| l.iter().position(|p| p.id == id));
                        app.ui.view = at.map_or(View::Main, View::Playlist);
                        app.ui.hover = None;
                        app.ui.pressed = None;
                        match at {
                            Some(i) => load_tracks(app, i),
                            None => end_search(app),
                        }
                    }
                    app.ui.look();
                    read_library(app);
                    know_songs(app);
                }
                _ => {
                    if app.ui.playlists.is_none() {
                        app.ui.playlists_msg = Some(text(&v, "msg"));
                    }
                    app.playlists_at = None;
                }
            }
            invalidate(app.panel);
        }
        "tracks" => {
            let id = text(&v, "id");
            let items = v
                .get("items")
                .map(|a| a.array())
                .unwrap_or(&[])
                .iter()
                .map(track)
                .collect();
            let msg = v.get("msg").and_then(Value::str).map(str::to_string);
            let readable = v.get("readable").and_then(Value::bool).unwrap_or(false);
            let ask = v.get("ask").and_then(Value::bool).unwrap_or(false);
            let more = v.get("more").and_then(Value::bool).unwrap_or(false);
            app.ui.tracks.insert(id, Tracks { items, readable, loading: false, more, ask, msg });
            app.ui.look();
            read_library(app);
            remember_last(app);
            invalidate(app.panel);
        }
        "found" => {
            let s = &mut app.ui.search;
            if v.get("n").and_then(Value::u64) != Some(s.number as u64) || !s.loading {
                return;
            }
            s.loading = false;
            s.msg = v.get("msg").and_then(Value::str).map(str::to_string);
            let song = |f: &Value| Found { track: track(f), album: text(f, "album") };
            s.found = v.get("items").map(|a| a.array()).unwrap_or(&[]).iter().map(song).collect();
            app.ui.spotify_changed();
            tidy_art(app);
            invalidate(app.panel);
        }
        "state" => {
            if app.ahead.at.is_some_and(|t| t.elapsed() > AHEAD_FOR) {
                app.ahead = Ahead::default();
            }
            // A song is shown ahead of Spotify: states for other songs (the one before, or those
            // passed on the way in a burst of skips) would flick back to them.
            let arrived = |u: &String| v.get("active").and_then(Value::bool) == Some(true) && (*u == text(&v, "uri") || *u == text(&v, "from"));
            if app.ahead.uri.as_ref().is_some_and(|u| !arrived(u)) {
                return;
            }
            app.ahead.uri = None;
            let n = &mut app.ui.now;
            let was_img = n.img.clone();
            n.active = v.get("active").and_then(Value::bool).unwrap_or(false);
            if n.active {
                n.paused = v.get("paused").and_then(Value::bool).unwrap_or(true);
                n.pos_ms = v.get("pos").and_then(Value::f64).unwrap_or(0.0);
                n.dur_ms = v.get("dur").and_then(Value::f64).unwrap_or(0.0);
                n.at = Instant::now();
                n.shuffle = v.get("shuffle").and_then(Value::bool).unwrap_or(false);
                n.repeat = v.get("repeat").and_then(Value::f64).unwrap_or(0.0) as u8;
                n.ctx = text(&v, "ctx");
                n.name = text(&v, "name");
                n.artists = text(&v, "artists");
                n.uri = text(&v, "uri");
                n.from = text(&v, "from");
                n.img = text(&v, "img");
                if n.img.is_empty() {
                    // This song has no cover, rather than one on its way.
                    app.ui.tint = None;
                }
            } else {
                n.paused = true;
            }
            if let Some(s) = app.ahead.shuffle {
                if n.shuffle == s {
                    app.ahead.shuffle = None;
                } else {
                    n.shuffle = s;
                }
            }
            if let Some(r) = app.ahead.repeat {
                if n.repeat == r {
                    app.ahead.repeat = None;
                } else {
                    n.repeat = r;
                }
            }
            if app.ui.now.img != was_img {
                tidy_art(app);
            }
            remember_last(app);
            now_changed(app);
        }
        // A command failed; the page sends the real state next, which replaces any guess.
        "error" => {
            app.ahead = Ahead::default();
            toast(app, text(&v, "msg"));
        }
        // Spotify's player couldn't play a song: the guess goes at once, and a moment later the page
        // says what came of it.
        "playFailing" => app.ahead = Ahead::default(),
        "playFailed" => {
            toast(app, text(&v, "msg"));
            log_play_failure(&text(&v, "why"));
        }
        "image" => {
            let key = text(&v, "key");
            // Spotify's script shares the page, so the size is checked before anything is worked out from it.
            let size = v.get("size").and_then(Value::u64).filter(|s| *s <= panel::COVER_MAX as u64).unwrap_or(0) as u32;
            let px = v.get("px").and_then(Value::str).and_then(update::base64).unwrap_or_default();
            if let Some(img) = app.ui.images.get_mut(&key) {
                if size > 0 && px.len() == (size * size * 4) as usize {
                    img.size = size;
                    img.px = px;
                    img.bmp = None;
                    img.failed = None;
                    invalidate(app.panel);
                    if app.ui.images.len() > COVERS_KEPT {
                        tidy_art(app);
                    }
                    if key == app.ui.now.img {
                        sync_band(app);
                    }
                } else {
                    // Asked for again a little later, rather than left blank until a restart.
                    img.failed = Some(Instant::now());
                }
            }
        }
        "log" => debug_log(&text(&v, "msg")),
        "engineFailed" => {
            app.ui.status = Status::Failed;
            app.ui.status_msg = text(&v, "msg");
            app.ui.forget_pending();
            invalidate(app.panel);
        }
        "engineCrashed" => {
            debug_log("player process ended; restarting");
            // Only crashes in quick succession count towards giving up.
            if app.engine_at.elapsed() > ENGINE_STABLE {
                app.restarts = 0;
            }
            app.restarts += 1;
            stop_engine(app);
            if app.restarts <= 5 {
                unsafe {
                    SetTimer(Some(app.main), T_RESTART, 2000 * app.restarts, None);
                }
            } else {
                app.ui.status = Status::Failed;
                app.ui.status_msg = "The player keeps stopping. Try again in a moment.".into();
            }
            sync_keys(app);
            now_changed(app);
        }
        _ => {}
    }
}

fn start_engine(app: &mut App) {
    app.engine_at = Instant::now();
    engine::start(app.host, app.main, WM_ENGINE, &store::data_dir());
}

/// Closes the player page. Nothing it was doing survives: what's playing is cleared, and covers
/// and songs on their way are asked for again once it is back.
fn stop_engine(app: &mut App) {
    engine::stop();
    if app.ui.status == Status::Waiting {
        // The sign-in's secret was in the page.
        auth::cancel();
    }
    if app.ui.status != Status::SignedOut {
        app.ui.status = Status::Starting;
    }
    app.ui.now = panel::Playing::default();
    app.ui.adding = false;
    app.ui.forget_pending();
    app.ahead = Ahead::default();
    app.skip_to = None;
    app.playlists_at = None;
}

/// The app takes the media keys while signed in, unless they are switched off in Settings, and the
/// user's own shortcuts.
fn sync_keys(app: &mut App) {
    let on = app.ui.signed_in();
    keys::set_live(on && app.ui.flags.keys);
    app.ui.shortcuts.sync(app.main, on);
}

/// Leaves a shortcut that was waiting for its keys as it was.
fn stop_recording(app: &mut App) {
    if app.ui.shortcuts.recording() {
        app.ui.shortcuts.stop();
        sync_keys(app);
        invalidate(app.panel);
    }
}

/// A key pressed while the flyout has the focus: true when a shortcut being recorded took it.
fn record_key(app: &mut App, key: VIRTUAL_KEY, repeat: bool) -> bool {
    let recording = app.ui.shortcuts.recording();
    let taken = app.ui.shortcuts.key(app.main, key, repeat);
    if recording {
        sync_keys(app);
        invalidate(app.panel);
    }
    taken
}

/// A key let go in the flyout: true on the shortcuts screen, which shows the modifiers held.
fn key_let_go(app: &mut App) -> bool {
    if app.ui.shortcuts.released() {
        invalidate(app.panel);
    }
    app.ui.view == View::Shortcuts
}

/// One of the user's own shortcuts was pressed, in any program.
fn shortcut(app: &mut App, i: usize) {
    match i {
        shortcuts::PLAY => media_key(app, VK_MEDIA_PLAY_PAUSE),
        shortcuts::NEXT => media_key(app, VK_MEDIA_NEXT_TRACK),
        shortcuts::PREVIOUS => media_key(app, VK_MEDIA_PREV_TRACK),
        _ => {
            nudge_volume(app, if i == shortcuts::VOLUME_UP { 1.0 } else { -1.0 });
            // Closing the flyout saves the volume, but here it may not be open.
            save_volume(app);
        }
    }
}

fn media_key(app: &mut App, key: VIRTUAL_KEY) {
    match key {
        // With nothing playing it plays the last playlist again, like the widget.
        VK_MEDIA_PLAY_PAUSE if !app.ui.now.active && app.last.is_some() && app.ui.status == Status::Ready => resume_last(app),
        VK_MEDIA_PLAY_PAUSE => act(app, Act::Toggle),
        VK_MEDIA_NEXT_TRACK => act(app, Act::Next),
        VK_MEDIA_PREV_TRACK => act(app, Act::Prev),
        VK_MEDIA_STOP if app.ui.now.active && !app.ui.now.paused => act(app, Act::Toggle),
        _ => {}
    }
}

// ---- Actions ----------------------------------------------------------------------------------

/// Opens a sign-in page. Debug builds log its address, and AUX_NO_BROWSER leaves opening it to a
/// test.
fn open_in_browser(url: &str) {
    if cfg!(debug_assertions) {
        eprintln!("[aux] setup page {url}");
    }
    if !(cfg!(debug_assertions) && std::env::var_os("AUX_NO_BROWSER").is_some()) {
        auth::open_browser(url);
    }
}

fn act(app: &mut App, a: Act) {
    if matches!(a, Act::Toggle | Act::SignOut) {
        drop_jump(app);
    }
    let n = &app.ui.now;
    match a {
        Act::SignIn => {
            // The browser opens Aux's setup page, which asks for the person's own Spotify app
            // (filled in with the one saved) and then goes on to Spotify's sign-in.
            match auth::begin(app.main, WM_AUTH, &store::client_id()) {
                Some(url) => {
                    open_in_browser(&url);
                    app.ui.status = Status::Waiting;
                    app.ui.status_msg.clear();
                }
                None => {
                    app.ui.status = Status::SignedOut;
                    app.ui.status_msg = format!("Another program is using {}. Close it and try again.", auth::ADDR);
                }
            }
        }
        Act::Retry => {
            app.restarts = 0;
            stop_engine(app);
            app.ui.status = Status::Starting;
            start_engine(app);
        }
        Act::Toggle => {
            engine::send("{\"t\":\"toggle\"}".into());
            if n.active {
                // Show the change at once; Spotify's state confirms it a moment later.
                let pos = n.position(Instant::now());
                let now = &mut app.ui.now;
                now.pos_ms = pos;
                now.at = Instant::now();
                now.paused = !now.paused;
                sync_tick(app);
            }
        }
        // Early in a song, previous goes to the song before; later it may restart this one, so
        // only the first case is shown ahead of Spotify.
        Act::Prev if n.active && n.position(Instant::now()) >= 3000.0 && app.skip_to.is_none() => {
            engine::send("{\"t\":\"prev\"}".into());
        }
        Act::Prev if n.active => skip(app, -1),
        Act::Next if n.active => skip(app, 1),
        // Shown at once and sent as the value shown, so the app alone decides what comes next.
        Act::Shuffle if n.active => {
            let on = !n.shuffle;
            app.ui.now.shuffle = on;
            app.ahead.shuffle = Some(on);
            app.ahead.touch();
            engine::send(format!("{{\"t\":\"shuffle\",\"on\":{on}}}"));
        }
        Act::Repeat if n.active => {
            // Off, the playlist, the song.
            let mode = (n.repeat + 1) % 3;
            app.ui.now.repeat = mode;
            app.ahead.repeat = Some(mode);
            app.ahead.touch();
            engine::send(format!("{{\"t\":\"repeat\",\"mode\":{mode}}}"));
        }
        Act::VolumeMenu => app.ui.vol_open = !app.ui.vol_open,
        Act::AllowLiked => engine::send("{\"t\":\"liked\"}".into()),
        Act::AddSong if !app.ui.adding => {
            if let Some(pl) = app.ui.add_to() {
                engine::send(format!(
                    "{{\"t\":\"add\",\"id\":{},\"uri\":{},\"name\":{},\"artists\":{},\"ms\":{}}}",
                    js(&pl.id), js(&n.uri), js(&n.name), js(&n.artists), n.dur_ms.round()
                ));
                app.ui.adding = true;
            }
        }
        Act::Mute => {
            let v = match app.ui.muted_from.take() {
                Some(before) if app.ui.volume <= 0.001 => before.max(0.05),
                _ => {
                    app.ui.muted_from = Some(app.ui.volume);
                    0.0
                }
            };
            set_volume(app, v);
        }
        Act::Playlist(i) => {
            if app.ui.playlist(i).is_none() {
                return;
            }
            app.ui.main_scroll = app.ui.scroll;
            app.ui.scroll_to(0.0);
            app.ui.view = View::Playlist(i);
            load_tracks(app, i);
        }
        Act::Search => {
            if let View::Playlist(_) = app.ui.view {
                app.ui.songs_scroll = app.ui.scroll;
                app.ui.sifting = true;
            } else {
                app.ui.main_scroll = app.ui.scroll;
                app.ui.view = View::Search;
                // The playlists that didn't load last time are tried again.
                app.ui.tracks.retain(|_, t| t.msg.is_none());
                read_library(app);
            }
            app.ui.scroll_to(0.0);
            app.ui.focus = Some(Act::SearchBox);
            caret_moved(app);
        }
        Act::ClearSearch => {
            app.ui.search.field = field::Field::default();
            app.ui.focus = Some(Act::SearchBox);
            typed(app);
            caret_moved(app);
        }
        Act::Back if app.ui.view == View::Shortcuts => {
            stop_recording(app);
            app.ui.view = View::Settings;
        }
        // From the search in a playlist to all of its songs.
        Act::Back if app.ui.sifting => {
            end_search(app);
            app.ui.scroll_to(app.ui.songs_scroll);
        }
        Act::Back => {
            app.ui.view = View::Main;
            end_search(app);
            app.ui.scroll_to(app.ui.main_scroll);
        }
        Act::PlayAll => {
            // From the first song.
            if let View::Playlist(i) = app.ui.view {
                if let Some(uri) = app.ui.playlist(i).map(|p| p.uri.clone()) {
                    play(app, &uri, From::Index(0));
                }
            }
        }
        Act::ShuffleAll => {
            if let View::Playlist(i) = app.ui.view {
                if let Some(pl) = app.ui.playlist(i).cloned() {
                    let start = random_start(&pl, app.ui.tracks.get(&pl.id));
                    play(app, &pl.uri, From::Shuffled(start));
                }
            }
        }
        Act::Settings => {
            if app.ui.view == View::Main {
                app.ui.main_scroll = app.ui.scroll;
            }
            app.ui.scroll_to(0.0);
            app.ui.flags.startup = store::starts_with_windows();
            app.ui.view = View::Settings;
        }
        Act::Theme(i) => {
            app.ui.flags.theme = i;
            store::set_u32("Theme", i as u32);
            apply_theme(app);
        }
        Act::Accent(i) => {
            app.ui.flags.accent = i;
            store::set_u32("Accent", i as u32);
            apply_theme(app);
        }
        Act::CoverColour => {
            app.ui.flags.cover_colour = !app.ui.flags.cover_colour;
            store::set_u32("CoverColour", app.ui.flags.cover_colour as u32);
        }
        Act::Glass => {
            app.ui.flags.glass = !app.ui.flags.glass;
            store::set_u32("Glass", app.ui.flags.glass as u32);
            remake(app);
        }
        Act::BandText => {
            app.ui.flags.band_text = !app.ui.flags.band_text;
            store::set_u32("BandText", app.ui.flags.band_text as u32);
        }
        Act::Startup => {
            store::set_start_with_windows(!store::starts_with_windows());
            app.ui.flags.startup = store::starts_with_windows();
        }
        Act::MediaKeys => {
            app.ui.flags.keys = !app.ui.flags.keys;
            store::set_u32("MediaKeys", app.ui.flags.keys as u32);
            sync_keys(app);
        }
        Act::Shortcuts => {
            app.ui.view = View::Shortcuts;
            sync_keys(app); // tries again those another program had
        }
        Act::Shortcut(i) => {
            app.ui.shortcuts.record(i);
            sync_keys(app);
        }
        Act::ClearShortcut(i) => {
            app.ui.shortcuts.clear(i);
            app.ui.focus = Some(Act::Shortcut(i));
            sync_keys(app);
        }
        Act::SignOut => {
            app.ui.view = View::Main;
            // Forgotten here as well as in the page, which may be restarting and would otherwise
            // be handed the old sign-in when it is back.
            store::set_refresh_token(None);
            store::LastPlayed::forget();
            let _ = std::fs::remove_file(store::data_dir().join(PLAYBACK_LOG));
            app.last = None;
            app.ui.remembered = false;
            engine::send("{\"t\":\"signOut\"}".into());
        }
        Act::Cancel => {
            // Stop waiting for the browser: the listener lets go of its port.
            auth::cancel();
            app.ui.status = Status::SignedOut;
            app.ui.status_msg.clear();
        }
        Act::CheckUpdates => updating::start(app, true),
        Act::Quit => unsafe {
            // Posted: the window's teardown needs the app's state, which is in use here.
            let _ = PostMessageW(Some(app.main), WM_QUIT_APP, WPARAM(0), LPARAM(0));
        },
        // From its album: the only list a found song is known to be in.
        Act::Track(j) if app.ui.view == View::Search => {
            if let Some(f) = app.ui.search.found.get(j).cloned() {
                play(app, &f.album, From::Song(&f.track.uri));
                show_playing(app, &f.album, &f.track);
            }
        }
        Act::Track(j) => {
            if let View::Playlist(i) = app.ui.view {
                if let Some(pl) = app.ui.playlist(i).cloned() {
                    play_song(app, &pl, j);
                }
            }
        }
        Act::Own(j) => {
            if let Some(o) = app.ui.search.own.get(j).cloned() {
                if let Some(pl) = app.ui.own_song(&o).map(|s| s.0.clone()) {
                    play_song(app, &pl, o.at);
                }
            }
        }
        Act::AllOwn => {
            app.ui.search.all = true;
            // The button is gone: the keyboard goes on from the first song it showed.
            app.ui.focus = app.ui.keyboard.then_some(Act::Own(panel::OWN_SHOWN));
            app.ui.reveal_focus();
        }
        _ => {}
    }
    now_changed(app);
}

/// The volume a step up or down (or several): 5%.
fn nudge_volume(app: &mut App, steps: f32) {
    set_volume(app, app.ui.volume + steps * 0.05);
}

fn save_volume(app: &App) {
    store::set_u32("Volume", (app.ui.volume * 100.0).round() as u32);
}

fn set_volume(app: &mut App, v: f32) {
    let v = v.clamp(0.0, 1.0);
    app.ui.volume = v;
    if v > 0.001 {
        app.ui.muted_from = None;
    }
    engine::send(format!("{{\"t\":\"volume\",\"v\":{v}}}"));
    invalidate(app.panel);
}

/// The flyout's keys. Tab and Shift+Tab move between the controls, Up and Down between the rows
/// of a list, Enter presses the focused control and Space too (play or pause when nothing is
/// focused). Left and Right move a focused slider, else go to the previous or next song; Home and
/// End go to the first and last control; Escape closes the volume pop-up, empties the search box,
/// goes back or hides. While the search box has the focus its own keys come first. Held down
/// (`repeat`), a key moves or scrolls on, but presses nothing again.
fn panel_key(a: &mut App, key: VIRTUAL_KEY, shift: bool, ctrl: bool, repeat: bool) {
    if a.ui.editing() && !a.ui.vol_open && box_key(a, key, shift, ctrl) {
        return;
    }
    match key {
        VK_RETURN | VK_SPACE if repeat => {}
        VK_ESCAPE => {
            if a.ui.vol_open {
                a.ui.vol_open = false;
                a.ui.focus = Some(Act::VolumeMenu);
            } else if a.ui.box_open() && !a.ui.search.field.is_empty() {
                act(a, Act::ClearSearch);
            } else if a.ui.view != View::Main {
                act(a, Act::Back);
                a.ui.focus = None;
            } else {
                hide_panel(a);
            }
        }
        VK_TAB => a.ui.move_focus(shift),
        VK_RETURN | VK_SPACE => match a.ui.focus.filter(|f| !f.slider()) {
            Some(f) if a.ui.keyboard => {
                act(a, f);
                // The view changed under the focus: the new one starts at its first control.
                if matches!(f, Act::Playlist(_) | Act::Back | Act::Settings | Act::Shortcuts) {
                    a.ui.focus = None;
                } else if f == Act::VolumeMenu && a.ui.vol_open {
                    a.ui.focus = None;
                    a.ui.move_focus(false);
                }
            }
            _ if key == VK_SPACE => act(a, Act::Toggle),
            _ => {}
        },
        VK_DOWN | VK_UP if a.ui.keyboard && a.ui.move_row(key == VK_UP) => {}
        VK_DOWN => glide(a, panel::STEP),
        VK_UP => glide(a, -panel::STEP),
        VK_NEXT => {
            let d = a.ui.viewport * 0.6;
            glide(a, d);
        }
        VK_PRIOR => {
            let d = -a.ui.viewport * 0.6;
            glide(a, d);
        }
        VK_RIGHT | VK_LEFT => {
            let sign = if key == VK_RIGHT { 1.0 } else { -1.0 };
            match a.ui.focus.filter(|f| f.slider() && a.ui.keyboard) {
                Some(Act::Seek) if a.ui.now.dur_ms > 0.0 => {
                    let pos = a.ui.now.position(Instant::now());
                    let ms = (pos + sign * 5000.0).clamp(0.0, a.ui.now.dur_ms);
                    engine::send(format!("{{\"t\":\"seek\",\"ms\":{}}}", ms.round()));
                    a.ui.now.pos_ms = ms;
                    a.ui.now.at = Instant::now();
                }
                Some(Act::Volume) => nudge_volume(a, sign as f32),
                Some(_) => {}
                None if repeat => {}
                None => act(a, if key == VK_RIGHT { Act::Next } else { Act::Prev }),
            }
        }
        VK_HOME | VK_END => {
            a.ui.focus = None;
            a.ui.move_focus(key == VK_END);
        }
        #[cfg(debug_assertions)]
        VK_F12 => engine::devtools(),
        _ => return,
    }
    invalidate(a.panel);
}

fn finish_drag(app: &mut App) {
    let Some((a, v)) = app.ui.drag.take() else { return };
    unsafe {
        let _ = ReleaseCapture();
    }
    match a {
        Act::Seek => {
            let ms = v as f64 * app.ui.now.dur_ms;
            engine::send(format!("{{\"t\":\"seek\",\"ms\":{}}}", ms.round()));
            app.ui.now.pos_ms = ms;
            app.ui.now.at = Instant::now();
        }
        Act::Volume => set_volume(app, v),
        _ => {}
    }
    invalidate(app.panel);
}

/// The widget's and tray icon's right-click menu, which holds only Quit. A native menu, like the
/// taskbar's own, drawn light or dark to match the taskbar. Not called while the app's state is
/// borrowed: the menu runs its own message loop.
fn quit_menu() {
    let Some((main, dark)) = with(|a| {
        if panel_visible(a) {
            hide_panel(a);
        }
        (a.main, !a.taskbar_light)
    }) else {
        return;
    };
    const QUIT: usize = 1;
    unsafe {
        menu_theme(dark);
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quit Aux"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // The menu closes when focus leaves it only if its owner is in front.
        let _ = SetForegroundWindow(main);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, main, None);
        let _ = PostMessageW(Some(main), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if cmd.0 as usize == QUIT {
            let _ = PostMessageW(Some(main), WM_QUIT_APP, WPARAM(0), LPARAM(0));
        }
    }
}

/// Sets the app's popup menus light or dark. Windows has no public switch for this: uxtheme's
/// SetPreferredAppMode (ordinal 135) and FlushMenuThemes (136), present since Windows 10 1903.
/// Where they are missing the menu keeps Windows' light look.
fn menu_theme(dark: bool) {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    unsafe {
        let Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let mode = GetProcAddress(ux, PCSTR(135 as *const u8));
        let flush = GetProcAddress(ux, PCSTR(136 as *const u8));
        if let (Some(mode), Some(flush)) = (mode, flush) {
            let mode: extern "system" fn(i32) -> i32 = std::mem::transmute(mode);
            let flush: extern "system" fn() = std::mem::transmute(flush);
            mode(if dark { 2 } else { 3 }); // ForceDark, ForceLight
            flush();
        }
    }
}

// ---- Window procedures ------------------------------------------------------------------------

extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAY => {
                let event = (lparam.0 & 0xFFFF) as u32;
                match event {
                    // A click opens the flyout; right-click offers Quit, as on the widget.
                    NIN_SELECT | NIN_KEYSELECT => {
                        with(toggle_panel);
                    }
                    WM_CONTEXTMENU => quit_menu(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_ENGINE => {
                while let Some(m) = engine::next_message() {
                    with(|a| on_engine(a, &m));
                }
                LRESULT(0)
            }
            WM_AUTH => {
                let events = std::mem::take(&mut *auth::EVENTS.lock().unwrap());
                for e in events {
                    match e {
                        auth::Event::ClientId(id) => {
                            store::set_client_id(&id);
                            engine::send(format!("{{\"t\":\"authUrl\",\"client\":{}}}", js(&id)));
                        }
                        auth::Event::Redirect(r) => {
                            engine::send(format!(
                                "{{\"t\":\"code\",\"code\":{},\"state\":{},\"error\":{}}}",
                                js(&r.code),
                                js(&r.state),
                                js(&r.error)
                            ));
                            // The browser has the focus now, so Windows wouldn't let the flyout take
                            // it (and it could not close by itself). The taskbar widget shows the
                            // progress.
                            with(|a| {
                                // (Already signed in, letting Aux add songs: nothing connects again.)
                                if r.error.is_empty() && a.ui.status != Status::Ready {
                                    a.ui.status = Status::Connecting;
                                }
                                a.ui.allowing = false;
                                invalidate(a.panel);
                            });
                        }
                    }
                }
                LRESULT(0)
            }
            WM_SHOW => {
                with(show_panel);
                LRESULT(0)
            }
            WM_QUIT_APP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_UPDATED => {
                with(updating::on_done);
                LRESULT(0)
            }
            WM_BUTTONS => {
                with(|a| {
                    let landing = a.band.as_ref().is_some_and(|b| b.landing);
                    if a.band.as_mut().is_some_and(|b| b.take_buttons()) {
                        if landing {
                            save_band_place(a); // only now is it known where that is
                        }
                        sync_band(a);
                    }
                });
                LRESULT(0)
            }
            WM_MEDIAKEY => {
                with(|a| media_key(a, VIRTUAL_KEY(wparam.0 as u16)));
                LRESULT(0)
            }
            WM_HOTKEY => {
                with(|a| {
                    if let Some(i) = a.ui.shortcuts.pressed(wparam.0, lparam.0 as u32) {
                        shortcut(a, i);
                    }
                });
                LRESULT(0)
            }
            WM_TIMER if updating::on_timer(hwnd, wparam.0) => LRESULT(0),
            WM_TIMER => {
                if wparam.0 == T_SKIP {
                    let _ = KillTimer(Some(hwnd), T_SKIP);
                    with(jump);
                } else if wparam.0 == T_RESTART {
                    let _ = KillTimer(Some(hwnd), T_RESTART);
                    with(start_engine);
                } else if wparam.0 == T_BAND {
                    with(sync_band);
                } else if wparam.0 == T_RELAYOUT || wparam.0 == T_WATCH {
                    if wparam.0 == T_RELAYOUT {
                        let _ = KillTimer(Some(hwnd), T_RELAYOUT);
                    }
                    with(|a| {
                        let watch = wparam.0 == T_WATCH;
                        if let Some(b) = a.band.as_mut().filter(|b| b.visible()) {
                            if !watch || b.taskbar_changed() {
                                b.relayout();
                                sync_band(a);
                            }
                        } else if watch && !a.band.as_ref().is_some_and(|b| b.placed()) {
                            // Not placed yet: past the grace time the tray icon stands in.
                            sync_band(a);
                        }
                    });
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                with(apply_theme);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // Only Quit (in Settings) ends the app: a stray WM_CLOSE, such as Alt+F4 while this hidden
            // window has the focus, would otherwise quit without a word.
            WM_CLOSE => LRESULT(0),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                with(|a| {
                    save_volume(a);
                    a.ui.shortcuts.sync(hwnd, false);
                    if a.tray {
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid(a));
                    }
                });
                engine::stop();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => {
                let (created, shell) = with(|a| (a.taskbar_created, a.shell_hook)).unwrap_or((0, 0));
                if shell != 0 && msg == shell {
                    // An app window opened, closed or was replaced: its taskbar button came or
                    // went, after a short animation.
                    if matches!(wparam.0 as u32, HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED) {
                        SetTimer(Some(hwnd), T_RELAYOUT, 600, None);
                    }
                    return LRESULT(0);
                }
                if created != 0 && msg == created {
                    // Explorer restarted: the taskbar widget (or the fallback icon) goes back in.
                    with(|a| {
                        if a.tray {
                            update_tray(a, true, false);
                        }
                        if let Some(b) = a.band.as_mut().filter(|b| b.alive()) {
                            b.attach();
                        }
                        sync_band(a);
                    });
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }
}

fn dip_point(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let s = panel_scale(hwnd);
    (x / s, y / s)
}

extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                if with(paint).is_none() {
                    let _ = ValidateRect(Some(hwnd), None);
                }
                LRESULT(0)
            }
            #[cfg(debug_assertions)]
            WM_COLOUR => {
                if wparam.0 == 1 {
                    preview::want_frame();
                    with(paint);
                }
                LRESULT(preview::colour_at(lparam.0 as u32 & 0xFFFF, lparam.0 as u32 >> 16))
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CLOSE => {
                if with(hide_panel).is_none() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    with(|a| {
                        if panel_visible(a) {
                            hide_panel(a);
                        }
                    });
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = dip_point(hwnd, lparam);
                with(|a| {
                    if !a.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        a.tracking_leave = true;
                    }
                    if a.ui.drag.is_some() || a.ui.pressed.is_some() {
                        a.ui.touched = (x, y);
                    }
                    if let Some((d, _)) = a.ui.drag {
                        let v = a.ui.slider_value(d, x);
                        a.ui.drag = Some((d, v));
                        if d == Act::Volume {
                            set_volume(a, v);
                        }
                        invalidate(hwnd);
                        return;
                    }
                    if a.ui.grab.is_some() {
                        a.ui.drag_bar(y);
                        invalidate(hwnd);
                        return;
                    }
                    if a.ui.search.selecting {
                        let to = a.ui.search.at(&a.gfx, x);
                        a.ui.search.field.go(to, true);
                        caret_moved(a);
                        return;
                    }
                    if wparam.0 & 1 == 0 {
                        // Let go outside the flyout, which isn't told of that.
                        a.ui.pressed = None;
                    }
                    let h = a.ui.hit(x, y);
                    if h != a.ui.hover {
                        a.ui.hover = h;
                        // Pointing at a playlist starts loading its songs, so they are usually
                        // there by the time it is clicked.
                        if let Some(Act::Playlist(i)) = h {
                            load_tracks(a, i);
                        }
                        invalidate(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|a| {
                    a.tracking_leave = false;
                    if a.ui.drag.is_none() && a.ui.hover.take().is_some() {
                        invalidate(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let shape = with(|a| match a.ui.hover {
                    _ if a.ui.search.selecting => IDC_IBEAM,
                    Some(Act::SearchBox) => IDC_IBEAM,
                    Some(Act::ScrollBar) => IDC_ARROW,
                    None if a.ui.drag.is_none() => IDC_ARROW,
                    _ => IDC_HAND,
                });
                let cur = LoadCursorW(None, shape.unwrap_or(IDC_ARROW)).ok();
                SetCursor(cur);
                LRESULT(1)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = dip_point(hwnd, lparam);
                with(|a| {
                    // A press on a shortcut starts again as it is let go; one on its clear button is for it.
                    let clearing = matches!(a.ui.hit(x, y), Some(Act::ClearShortcut(_)));
                    if !clearing {
                        stop_recording(a);
                    }
                    // The pointer is in use: the focus ring hides (the focus moves to what was
                    // clicked, so Tab goes on from there).
                    a.ui.keyboard = false;
                    a.ui.touched = (x, y);
                    if let Some(h) = a.ui.hit(x, y).filter(|h| *h != Act::ScrollBar && !clearing) {
                        a.ui.focus = Some(h);
                    }
                    // A click away from the volume pop-up only closes it.
                    if a.ui.vol_open && a.ui.off_volume_menu(x, y) {
                        a.ui.vol_open = false;
                        a.ui.hover = a.ui.hit(x, y);
                        invalidate(hwnd);
                        return;
                    }
                    let h = a.ui.hit(x, y);
                    match h {
                        Some(s) if s.slider() => {
                            let v = a.ui.slider_value(s, x);
                            a.ui.drag = Some((s, v));
                            SetCapture(hwnd);
                            if s == Act::Volume {
                                set_volume(a, v);
                            }
                        }
                        Some(Act::ScrollBar) => {
                            a.ui.grab_bar(y);
                            SetCapture(hwnd);
                        }
                        Some(Act::SearchBox) => {
                            let to = a.ui.search.at(&a.gfx, x);
                            a.ui.search.field.go(to, wparam.0 & 4 != 0); // MK_SHIFT
                            a.ui.search.selecting = true;
                            SetCapture(hwnd);
                            caret_moved(a);
                        }
                        _ => a.ui.pressed = h,
                    }
                    invalidate(hwnd);
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = dip_point(hwnd, lparam);
                with(|a| {
                    if a.ui.drag.is_some() {
                        finish_drag(a);
                        return;
                    }
                    if a.ui.grab.take().is_some() {
                        let _ = ReleaseCapture();
                        a.ui.hover = a.ui.hit(x, y);
                        invalidate(hwnd);
                        return;
                    }
                    if std::mem::take(&mut a.ui.search.selecting) {
                        let _ = ReleaseCapture();
                        return;
                    }
                    let pressed = a.ui.pressed.take();
                    if let Some(hit) = a.ui.hit(x, y).filter(|&h| pressed == Some(h)) {
                        act(a, hit);
                        a.ui.hover = a.ui.hit(x, y);
                    }
                    invalidate(hwnd);
                });
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                with(|a| {
                    a.ui.search.selecting = false;
                    if a.ui.grab.take().is_some() {
                        invalidate(hwnd);
                    }
                    if a.ui.drag.is_some() {
                        finish_drag(a);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                let mut pt = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut pt);
                let s = panel_scale(hwnd);
                with(|a| {
                    if a.ui.in_dock(pt.x as f32 / s, pt.y as f32 / s) {
                        // Over the player: the wheel sets the volume, a step a notch.
                        nudge_volume(a, delta);
                    } else {
                        let step = wheel_step(a);
                        glide(a, -delta * step);
                    }
                });
                LRESULT(0)
            }
            // With Alt, and for F10, the message is the SYS one.
            WM_KEYDOWN | WM_SYSKEYDOWN if with(|a| record_key(a, VIRTUAL_KEY(wparam.0 as u16), lparam.0 >> 30 & 1 != 0)) == Some(true) => LRESULT(0),
            // What follows those: Windows would beep, or look for a menu.
            WM_SYSCHAR | WM_SYSKEYUP | WM_KEYUP if with(key_let_go) == Some(true) => LRESULT(0),
            WM_KILLFOCUS => {
                with(stop_recording);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                let repeat = lparam.0 >> 30 & 1 != 0;
                with(|a| panel_key(a, key, shift, ctrl, repeat));
                LRESULT(0)
            }
            WM_CHAR => {
                with(|a| panel_char(a, wparam.0 as u16));
                LRESULT(0)
            }
            WM_GETOBJECT if lparam.0 as i32 == OBJID_CLIENT.0 => {
                with(|a| access::object_result(a, hwnd, wparam)).unwrap_or(LRESULT(0))
            }
            access::WM_ACCESS_ACTION | access::WM_ACCESS_FOCUS => {
                with(|a| {
                    let id = wparam.0 as i32;
                    let Some(c) = a.ui.controls().into_iter().find(|c| c.action.child_id() == id) else { return };
                    a.ui.focus = Some(c.action);
                    if msg == access::WM_ACCESS_ACTION && !c.action.slider() {
                        act(a, c.action);
                    }
                    invalidate(a.panel);
                });
                LRESULT(0)
            }
            WM_TIMER => {
                match wparam.0 {
                    T_TICK => invalidate(hwnd),
                    T_FADE => {
                        with(fade_step);
                    }
                    T_TOAST => {
                        let _ = KillTimer(Some(hwnd), T_TOAST);
                        with(|a| a.ui.toast = None);
                        invalidate(hwnd);
                    }
                    T_SEARCH => {
                        with(search);
                    }
                    T_CARET => {
                        with(|a| {
                            a.ui.search.caret = !a.ui.search.caret;
                            invalidate(hwnd);
                        });
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                with(|a| {
                    if panel_visible(a) {
                        remake(a);
                    }
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE => LRESULT(0),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Release builds abort on a panic; record it first.
fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_line("crash.log", &info.to_string());
        default(info);
    }));
}

/// The songs Spotify's player couldn't play, and what may be why. It stays on this PC, for the user
/// to look at or attach to a report, and goes with the sign-in.
const PLAYBACK_LOG: &str = "playback.log";

/// `why` is from the page, which Spotify's script shares: one line of plain text, kept short.
fn log_play_failure(why: &str) {
    let why: String = why.chars().filter(|c| !c.is_control()).take(400).collect();
    let trouble = engine::recent_trouble();
    log_line(PLAYBACK_LOG, &format!("{why}; {}", if trouble.is_empty() { "no refused request seen".into() } else { trouble.join(", ") }));
}

/// Adds a line to a log in the data folder, which starts again at 64 KB.
fn log_line(file: &str, line: &str) {
    let path = store::data_dir().join(file);
    let _ = std::fs::create_dir_all(store::data_dir());
    let append = std::fs::metadata(&path).map_or(true, |m| m.len() < 64 * 1024);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(&path) {
        use std::io::Write;
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{secs} aux {} {line}", env!("CARGO_PKG_VERSION"));
    }
}

/// A copy started from anywhere but the install folder installs itself there and starts that
/// copy instead. True when this process should now exit.
fn install_self() -> bool {
    let Some(target) = install::exe() else { return false };
    // Never replace a newer installed copy with this one.
    let newer = target.exists() && update::file_version(&target).is_some_and(|v| v > update::Version::current());
    if !newer {
        stop_running_copy(&target);
        if let Err(e) = install::place_self() {
            message_box(&format!("{e} It will run from where it is for now."));
            return false;
        }
    }
    let me = unsafe { windows::Win32::System::Threading::GetCurrentProcessId() }.to_string();
    std::process::Command::new(&target).args(["--updated", &me, "--open"]).spawn().is_ok()
}

/// Asks a running copy of the installed app to quit, so its file can be replaced. Only a copy
/// whose window answers and whose file is `exe` is asked.
fn stop_running_copy(exe: &std::path::Path) {
    unsafe {
        let Ok(h) = FindWindowW(MAIN_CLASS, PCWSTR::null()) else { return };
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let running = process_image(pid);
        if running.is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(exe.as_os_str())) {
            let _ = PostMessageW(Some(h), WM_QUIT_APP, WPARAM(0), LPARAM(0));
            install::wait_for_exit(pid, Duration::from_secs(10));
        }
    }
}

/// The executable a process runs.
fn process_image(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]).into())
    }
}

fn message_box(text: &str) {
    let text = windows::core::HSTRING::from(text);
    unsafe {
        MessageBoxW(None, &text, w!("Aux"), MB_OK | MB_ICONWARNING);
    }
}

fn main() {
    log_panics();
    let args: Vec<String> = std::env::args().collect();
    // After an update or an install, the copy that started this one is still on its way out.
    if let Some(pid) = args.iter().position(|a| a == "--updated").and_then(|i| args.get(i + 1)?.parse().ok()) {
        install::wait_for_exit(pid, Duration::from_secs(10));
    }
    let tool = args.iter().any(|a| a == "--preview" || a == "--update-test" || a == "--setup-test");
    if install::enabled() && !tool {
        if install::is_installed() {
            install::clean_up();
            // Startup set from a copy that ran from elsewhere now starts the installed one.
            store::repoint_start_with_windows();
        } else if !args.iter().any(|a| a == "--portable") && install_self() {
            return;
        }
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        if install::enabled() && !tool && install::is_installed() {
            install::add_to_start_menu();
        }
        #[cfg(debug_assertions)]
        {
            let args: Vec<String> = std::env::args().collect();
            if let Some(i) = args.iter().position(|a| a == "--preview") {
                preview::run(args.get(i + 1));
                return;
            }
            // The browser setup page and the sign-in listener, with this mode standing in for the
            // player and Spotify: the Client ID it is given "signs in" straight back to /login.
            if args.iter().any(|a| a == "--setup-test") {
                let saved = args.iter().position(|a| a == "--setup-test").and_then(|i| args.get(i + 1)).cloned();
                let Some(url) = auth::begin(HWND::default(), 0, saved.as_deref().unwrap_or("")) else {
                    println!("setup-test: port in use");
                    return;
                };
                println!("setup-test: {url}");
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(300) {
                    for e in std::mem::take(&mut *auth::EVENTS.lock().unwrap()) {
                        match e {
                            auth::Event::ClientId(id) => {
                                println!("setup-test: client id {id}");
                                auth::provide_url(&format!("{}?code=test-code&state=test-state", auth::REDIRECT_URI));
                            }
                            auth::Event::Redirect(r) => {
                                println!("setup-test: redirect code={} state={} error={}", r.code, r.state, r.error);
                                std::thread::sleep(Duration::from_secs(1));
                                return;
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                return;
            }
            // The updater's whole path (latest version, download, signature and hash checks, swap
            // into AUX_INSTALL_DIR) against AUX_UPDATE_FEED, without the app: what a click on the
            // version does.
            if args.iter().any(|a| a == "--update-test") {
                let result = (|| {
                    let exe = install::exe().ok_or("AUX_INSTALL_DIR isn't set")?;
                    let current = update::file_version(&exe).unwrap_or_else(update::Version::current);
                    let Some(latest) = update::latest_version()?.filter(|v| *v > current) else {
                        return Ok(format!("up to date ({current})"));
                    };
                    let bytes = update::download_release(latest)?;
                    update::replace(&exe, &bytes, latest)?;
                    Ok::<_, String>(format!("installed {latest} over {current}"))
                })();
                match result {
                    Ok(s) => println!("update-test: {s}"),
                    Err(e) => println!("update-test: failed: {e}"),
                }
                return;
            }
        }
        // One copy only: a second launch opens the running copy's flyout.
        let _mutex = CreateMutexW(None, true, &windows::core::HSTRING::from(format!("Local\\AuxTrayApp-5C1E{}", store::profile_suffix())));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(MAIN_CLASS, PCWSTR::null()) {
                let _ = PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0));
            }
            return;
        }
        let inst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
        let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        for (class, proc_) in [
            (MAIN_CLASS, main_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            (PANEL_CLASS, panel_proc),
            (HOST_CLASS, host_proc),
            (band::CLASS, band_proc),
        ] {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc_),
                hInstance: inst,
                lpszClassName: class,
                hCursor: arrow,
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
        let Ok(main) = CreateWindowExW(WINDOW_EX_STYLE(0), MAIN_CLASS, w!("Aux"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst), None)
        else {
            return;
        };
        let Ok(panel) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED, PANEL_CLASS, w!("Aux"), WS_POPUP, 0, 0, 300, 600,
            None, None, Some(inst), None)
        else {
            return;
        };
        // The player's window: never shown.
        let Ok(host) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, HOST_CLASS, w!("Aux player"), WS_POPUP, 0, 0, 1, 1,
            None, None, Some(inst), None)
        else {
            return;
        };
        let Ok(gfx) = Gfx::new() else { return };
        let flags = panel::Flags {
            startup: store::starts_with_windows(),
            keys: store::get_u32("MediaKeys", 1) != 0,
            theme: store::theme(),
            accent: store::get_u32("Accent", 0) as usize % gfx::ACCENTS.len(),
            band_text: store::get_u32("BandText", 1) != 0,
            cover_colour: store::get_u32("CoverColour", 0) != 0,
            glass: store::get_u32("Glass", 0) != 0,
        };
        let (theme, light) = read_theme(&flags);
        apply_dwm(panel, &theme, false);
        let volume = store::get_u32("Volume", 60).min(100) as f32 / 100.0;
        let mut app = App {
            main,
            panel,
            host,
            gfx,
            canvas: None,
            glass: false,
            shadow: None,
            theme,
            taskbar_light: light,
            last: store::LastPlayed::load(),
            ui: Ui::new(
                volume,
                flags,
                store::refresh_token().is_some(),
            ),
            icon: None,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            shell_hook: if RegisterShellHookWindow(main).as_bool() { RegisterWindowMessageW(w!("SHELLHOOK")) } else { 0 },
            hidden_at: Instant::now() - Duration::from_secs(1),
            shown_at: Instant::now(),
            anchor: POINT::default(),
            target: RECT::default(),
            grow_up: true,
            fading: false,
            tracking_leave: false,
            playlists_at: None,
            restarts: 0,
            tray: false,
            glide_at: Instant::now(),
            skip_at: Instant::now() - Duration::from_secs(1),
            skip_to: None,
            ahead: Ahead::default(),
            engine_at: Instant::now(),
            tip: String::new(),
            anchor_at: None,
            inst,
            band: None,
            access_used: false,
            caret: None,
            access: access::Announcements::default(),
            update: updating::State::default(),
        };
        app.ui.shortcuts = shortcuts::Shortcuts::load();
        if updating::offered() {
            app.ui.updates = panel::Updates::Idle;
            updating::schedule(main);
        }
        APP.with(|c| *c.borrow_mut() = Some(app));
        with(|a| {
            start_engine(a);
            sync_band(a);
        });
        let _hook = keys::install(main, WM_MEDIAKEY);
        if std::env::args().any(|a| a == "--open") {
            with(show_panel);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Release the windows' Direct2D objects now, while the process is whole. Left to the
        // thread-local's destructor, they are released during process exit, after Direct3D's
        // worker threads have gone, and that release fails (0xC000000D, logged as a crash).
        APP.with(|c| drop(c.borrow_mut().take()));
    }
}
