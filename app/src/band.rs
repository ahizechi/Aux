//! The taskbar widget: what's playing (cover, song, artist, a thin progress line) with previous,
//! play/pause and next, inside the taskbar itself. It is the app's way in: click it for the flyout
//! (right-click offers only Quit). It is a child window of Explorer's taskbar (Shell_TrayWnd, or
//! another display's Shell_SecondaryTrayWnd), so it moves, hides and auto-hides with it. Dragged along
//! the taskbar it follows the pointer, over whatever is there, and onto another display's; let go, it
//! glides into the nearest free gap between the Start and app buttons, the notification area and other
//! programs' widgets, found with UI Automation. It draws with per-pixel alpha (a layered child window)
//! for its rounded corners.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::{self, rect, Align, Font, Gfx, Icon, Paint, Rgb, Surface};
use crate::panel::Playing;
use crate::store::LastPlayed;

pub const CLASS: PCWSTR = w!("AuxBand");
/// The widget is flat (the approved design, widget B): no box of its own, a faint lift under the
/// pointer, and a solid chip while dragged. These are its sizes in layout units.
const ART: f32 = 32.0;
const CHIP_H: f32 = 40.0;
const CHIP_SONG: f32 = 244.0;
/// The last playlist, with one play button.
const CHIP_RESUME: f32 = 212.0;
/// Nothing to show but a note and one line.
const CHIP_IDLE: f32 = 172.0;
/// Room on each side of the chip for the drag shadow.
const MARGIN: f32 = 4.0;
/// The chip's padding: the cover sits this far in from the left, the buttons from the right.
const PAD: f32 = 4.0;
/// Previous, play/pause and next: three 28-unit squares side by side, evenly spaced.
const BTN: f32 = 28.0;
/// From the cover to the text, and from the text to the buttons.
const GAP: f32 = 8.0;
/// How far (layout units) the pointer must travel before a press becomes a drag.
const DRAG_SLOP: i32 = 4;
/// The glide from where it was let go to its free gap: how long, and its timer on the widget.
const GLIDE: Duration = Duration::from_millis(160);
pub const T_GLIDE: usize = 1;
/// Set on the widget's window from lifting it until it has settled. BatteryHub's taskbar strip
/// sets it too: each leaves the other where it is until then.
const MOVING: PCWSTR = w!("TaskbarWidgetMoving");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Open,
    Prev,
    Toggle,
    Next,
    /// Starts the last playlist again (when nothing is playing).
    Resume,
}

impl Hit {
    pub const ALL: [Hit; 5] = [Hit::Open, Hit::Prev, Hit::Toggle, Hit::Next, Hit::Resume];

    /// Its id for screen readers.
    pub fn child_id(self) -> i32 {
        self as i32 + 1
    }
}

/// What the widget shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// The song playing or paused, with previous, play/pause and next.
    Song,
    /// Nothing playing: the last playlist, with a play button that starts it again.
    Resume,
    /// Nothing playing and nothing to start again (signed out, or nothing played yet).
    #[default]
    Idle,
}

/// The widget's contents: what it shows, its two lines (the second may be empty) and the cover.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Shown {
    pub mode: Mode,
    pub title: String,
    pub sub: String,
    pub img: String,
    /// The last playlist is Liked Songs: a heart stands for the cover it doesn't have.
    pub liked: bool,
}

/// What to show for the player's state, the last playlist and whether there is a sign-in.
pub fn shown(now: &Playing, last: Option<&LastPlayed>, signed_out: bool) -> Shown {
    if now.active && !now.name.is_empty() {
        let sub = if now.artists.is_empty() { "Spotify".to_string() } else { now.artists.clone() };
        return Shown { mode: Mode::Song, title: now.name.clone(), sub, img: now.img.clone(), liked: false };
    }
    match last {
        Some(l) if !signed_out => {
            let liked = crate::panel::is_liked(&l.uri);
            Shown { mode: Mode::Resume, title: l.name.clone(), sub: "Last played".to_string(), img: l.img.clone(), liked }
        }
        _ => Shown {
            mode: Mode::Idle,
            title: if signed_out { "Sign in to Spotify" } else { "Pick a playlist" }.to_string(),
            ..Shown::default()
        },
    }
}

/// The play button's left edge in the last-playlist chip, `cw` wide.
fn resume_button(cw: f32) -> f32 {
    cw - PAD - BTN
}

/// The buttons' left edges, from the chip's left edge, for a chip `cw` wide.
fn buttons(cw: f32) -> [(Hit, f32); 3] {
    let next = cw - PAD - BTN;
    [(Hit::Prev, next - BTN * 2.0), (Hit::Toggle, next - BTN), (Hit::Next, next)]
}

pub struct Band {
    pub hwnd: HWND,
    /// The taskbar it is in.
    tray: HWND,
    /// The display it was dragged to (`display_of`), empty for the main taskbar. While that display
    /// has no taskbar the widget is in the main one, and goes back when it has one again.
    home: String,
    /// When it was put into this taskbar.
    since: Instant,
    /// Left edge in taskbar pixels, once placed.
    left: Option<i32>,
    /// Where it was dragged to (taskbar pixels); it sits in the free spot nearest to this.
    want: Option<i32>,
    /// Where it was dragged to in an earlier run (layout units), used until it is placed.
    saved: Option<u32>,
    /// The width it was last placed at; the place is worked out again when this changes.
    placed_w: i32,
    /// Set when the place must be worked out again (from the buttons last found).
    dirty: bool,
    /// Set when the taskbar's buttons should be looked up again.
    rescan: bool,
    /// The taskbar's buttons, in screen pixels, from the last lookup; None until the first.
    buttons: Option<Vec<(i32, i32)>>,
    /// Other programs' windows in the taskbar at the last check, a cheap sign that it changed.
    windows_seen: Vec<(i32, i32)>,
    /// Where button lookups are sent (the worker thread), and the message it answers with.
    scanner: Option<Sender<(isize, isize)>>,
    notify: (HWND, u32),
    size: (i32, i32),
    scale: f32,
    pub hover: Option<Hit>,
    /// What the last drawing showed (and so which buttons it has).
    mode: Mode,
    liked: bool,
    press: Option<(POINT, i32, Hit)>,
    pub dragging: bool,
    /// Let go and gliding into place: from where (taskbar pixels), and since when. To `want`.
    glide: Option<(i32, Instant)>,
    /// Let go before this taskbar's buttons were known: it glides into place once they are.
    pub landing: bool,
    tracking: bool,
    /// Drawing surface, kept between frames: a DIB section, its DC and a Direct2D target on it.
    surface: Option<Surface>,
    /// The cover drawn last, as a bitmap for `surface`.
    cover: Option<(String, ID2D1Bitmap)>,
}

/// The main taskbar.
fn main_taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

/// The other displays' taskbars: there are some when Windows shows the taskbar on all displays.
fn other_taskbars() -> impl Iterator<Item = HWND> {
    let next = |after| unsafe { FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) };
    std::iter::successors(next(None), move |&h| next(Some(h)))
}

/// The taskbar for a widget that belongs on `home`: that display's, or else the main one.
fn taskbar(home: &str) -> Option<HWND> {
    let other = if home.is_empty() { None } else { other_taskbars().find(|&t| display_of(t) == home) };
    other.or_else(main_taskbar)
}

fn monitor_of(h: HWND) -> HMONITOR {
    unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }
}

/// A name for the display `tray` is on that stays the same when displays come and go: the
/// monitor's device path, or what Windows calls the display when it has none.
fn display_of(tray: HWND) -> String {
    let text = |s: &[u16]| String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]);
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor_of(tray), &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
            return String::new();
        }
        let mut dev = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        let found = EnumDisplayDevicesW(PCWSTR(mi.szDevice.as_ptr()), 0, &mut dev, EDD_GET_DEVICE_INTERFACE_NAME).as_bool();
        let path = if found { text(&dev.DeviceID) } else { String::new() };
        if path.is_empty() { text(&mi.szDevice) } else { path }
    }
}

fn scale_of(tray: HWND) -> f32 {
    match unsafe { GetDpiForWindow(tray) } {
        0 => 1.0,
        dpi => dpi as f32 / 96.0,
    }
}

impl Band {
    /// Creates the widget inside the taskbar, hidden until placed. None if there is no taskbar.
    /// `notify` gets message `msg` when a lookup of the taskbar's buttons has finished; then call
    /// `take_buttons`. `saved` and `home` are where it was dragged to before, from `left_dip` and `home`.
    pub fn create(inst: HINSTANCE, notify: HWND, msg: u32, saved: Option<u32>, home: String) -> Option<Band> {
        let notify = (notify, msg);
        let tray = taskbar(&home)?;
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                w!("Aux"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(inst),
                None,
            )
            .ok()?;
            let mut b = Band {
                hwnd,
                tray,
                home,
                since: Instant::now(),
                left: None,
                want: None,
                saved,
                placed_w: 0,
                dirty: true,
                rescan: true,
                buttons: None,
                windows_seen: Vec::new(),
                scanner: start_scanner(),
                notify,
                size: (1, 1),
                scale: scale_of(tray),
                hover: None,
                mode: Mode::Idle,
                liked: false,
                press: None,
                dragging: false,
                glide: None,
                landing: false,
                tracking: false,
                surface: None,
                cover: None,
            };
            b.attach();
            Some(b)
        }
    }

    /// Puts the window inside the taskbar it belongs in, again after Explorer restarted or when its
    /// display's taskbar came or went.
    pub fn attach(&mut self) {
        let Some(tray) = taskbar(&self.home) else { return };
        if tray != self.tray {
            // Hidden until that taskbar's buttons are known, then in the same place there.
            self.saved = self.left_dip().or(self.saved);
            self.want = None;
            self.hide();
            self.since = Instant::now();
        }
        self.enter(tray);
        if !self.in_taskbar() {
            // Outside the taskbar its taskbar coordinates would be screen coordinates, and it
            // would show at the top of the screen. Hidden instead: the tray icon stands in, and
            // the next update tries again.
            #[cfg(debug_assertions)]
            eprintln!("[aux] couldn't put the widget in the taskbar: {:?}", windows::core::Error::from_thread());
            self.hide();
        }
    }

    fn enter(&mut self, tray: HWND) {
        if tray != self.tray {
            self.tray = tray;
            self.buttons = None;
            self.windows_seen.clear();
            self.scale = scale_of(tray);
        }
        self.rescan = true;
        unsafe {
            let style = (GetWindowLongW(self.hwnd, GWL_STYLE) as u32 & !WS_POPUP.0) | WS_CHILD.0 | WS_CLIPSIBLINGS.0;
            SetWindowLongW(self.hwnd, GWL_STYLE, style as i32);
            let _ = SetParent(self.hwnd, Some(tray));
        }
    }

    /// Whether the widget is inside the taskbar it belongs in. It isn't when Windows refused to put
    /// it there, when the taskbar was made again without it, or when its display's came or went.
    pub fn in_taskbar(&self) -> bool {
        taskbar(&self.home).is_some_and(|t| unsafe { GetParent(self.hwnd) }.is_ok_and(|p| p == t))
    }

    fn hide(&mut self) {
        self.left = None;
        self.dragging = false;
        self.press = None;
        self.landing = false;
        self.settled();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// The taskbar's contents may have changed (an app opened or closed): look again.
    pub fn relayout(&mut self) {
        self.rescan = true;
    }

    /// Whether a lookup has answered since the widget was made.
    pub fn knows_buttons(&self) -> bool {
        self.buttons.is_some()
    }

    /// A lookup finished: use its buttons. True if there were new ones for this taskbar.
    pub fn take_buttons(&mut self) -> bool {
        let Some((tray, found)) = FOUND.lock().ok().and_then(|mut f| f.take()) else { return false };
        if tray != self.tray.0 as isize {
            return false;
        }
        self.buttons = Some(found);
        self.dirty = true;
        if std::mem::take(&mut self.landing) {
            self.land();
        }
        true
    }

    fn ask_for_buttons(&mut self) {
        self.rescan = false;
        match self.scanner.as_ref() {
            Some(tx) if tx.send((self.tray.0 as isize, self.notify.0 .0 as isize)).is_ok() => {}
            _ => {
                // No UI Automation: place it by the windows alone.
                self.scanner = None;
                self.buttons.get_or_insert_with(Vec::new);
                self.dirty = true;
            }
        }
    }

    /// A cheap check for other windows in the taskbar moving (the notification area growing, a
    /// widget appearing). True if the place should be worked out again.
    pub fn taskbar_changed(&mut self) -> bool {
        !self.in_taskbar() || self.covered() || self.window_spans() != self.windows_seen
    }

    /// Whether a window in the taskbar is stacked above the widget and over it, such as the
    /// taskbar's own content (it spans the whole taskbar): the widget would still show, but the
    /// pointer would go to the taskbar, so it could be neither clicked nor dragged.
    fn covered(&self) -> bool {
        let mut me = RECT::default();
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() || GetWindowRect(self.hwnd, &mut me).is_err() {
                return false;
            }
            let mut above = GetWindow(self.hwnd, GW_HWNDPREV).ok();
            while let Some(h) = above.filter(|h| !h.is_invalid()) {
                let mut r = RECT::default();
                if IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && r.left < me.right && r.right > me.left && r.top < me.bottom && r.bottom > me.top {
                    return true;
                }
                above = GetWindow(h, GW_HWNDPREV).ok();
            }
        }
        false
    }

    pub fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.hwnd)).as_bool() }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    /// Whether it has found its place in the taskbar and shown itself.
    pub fn placed(&self) -> bool {
        self.left.is_some() && self.in_taskbar()
    }

    /// Whether it was put into this taskbar less than `time` ago, and may still be finding its place.
    pub fn arrived_within(&self, time: Duration) -> bool {
        self.since.elapsed() < time
    }

    /// The widget's rectangle on screen, for placing the flyout above it.
    pub fn screen_rect(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        r
    }

    fn tray_client(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.tray, &mut r);
        }
        r
    }

    /// Whether another program's widget is being dragged, perhaps across this one: something else in
    /// the taskbar has the mouse, or says it is moving. Then this one stays put, and makes room once
    /// that one has settled.
    /// (Windows in one taskbar share their input, so the taskbar's thread knows who has the mouse.)
    fn other_dragging(&self) -> bool {
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        unsafe {
            let mut next = GetWindow(self.tray, GW_CHILD).ok();
            while let Some(h) = next.filter(|h| !h.is_invalid()) {
                if h != self.hwnd && !GetPropW(h, MOVING).is_invalid() {
                    return true;
                }
                if h != self.hwnd
                    && GetGUIThreadInfo(GetWindowThreadProcessId(h, None), &mut gui).is_ok()
                    && !gui.hwndCapture.is_invalid()
                    && gui.hwndCapture != self.hwnd
                    && IsChild(self.tray, gui.hwndCapture).as_bool()
                {
                    return true;
                }
                next = GetWindow(h, GW_HWNDNEXT).ok();
            }
        }
        false
    }

    /// Other visible windows inside the taskbar, as spans in taskbar pixels: the notification
    /// area and other programs' widgets. Explorer's own containers span most of it and are left
    /// out; their buttons come from `button_spans`.
    fn window_spans(&self) -> Vec<(i32, i32)> {
        let tray_w = self.tray_client().right;
        let mut out = Vec::new();
        unsafe {
            let mut child = GetWindow(self.tray, GW_CHILD).ok();
            while let Some(h) = child.filter(|h| !h.is_invalid()) {
                let mut r = RECT::default();
                if h != self.hwnd && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && r.right > r.left {
                    let (a, b) = self.to_client(r.left, r.right);
                    if b - a < tray_w / 3 {
                        out.push((a, b));
                    }
                }
                child = GetWindow(h, GW_HWNDNEXT).ok();
            }
        }
        out
    }

    fn to_client(&self, l: i32, r: i32) -> (i32, i32) {
        let mut a = POINT { x: l, y: 0 };
        let mut b = POINT { x: r, y: 0 };
        unsafe {
            let _ = ScreenToClient(self.tray, &mut a);
            let _ = ScreenToClient(self.tray, &mut b);
        }
        (a.x, b.x)
    }

    /// The free left edge nearest to `want` for a widget `w` pixels wide, keeping a small gap
    /// from everything else in the taskbar. With no free gap wide enough it stays at `want`.
    fn free_spot(&mut self, want: i32, w: i32) -> i32 {
        let gap = (6.0 * self.scale).round() as i32;
        let tray_w = self.tray_client().right;
        self.windows_seen = self.window_spans();
        let buttons: Vec<(i32, i32)> = self.buttons.iter().flatten().map(|&(l, r)| self.to_client(l, r)).collect();
        let mut taken: Vec<(i32, i32)> = self.windows_seen.iter().chain(buttons.iter()).map(|&(l, r)| (l - gap, r + gap)).collect();
        taken.sort_unstable();
        let mut free = Vec::new();
        let mut x = 0;
        for (l, r) in taken {
            if l > x {
                free.push((x, l));
            }
            x = x.max(r);
        }
        if tray_w > x {
            free.push((x, tray_w));
        }
        free.iter()
            .filter(|&&(a, b)| b - a >= w)
            .map(|&(a, b)| want.clamp(a, b - w))
            .min_by_key(|p| (p - want).abs())
            .unwrap_or_else(|| want.clamp(0, (tray_w - w).max(0)))
    }

    /// Lays out, places and draws the widget.
    pub fn update(&mut self, g: &Gfx, now: &Playing, shown: &Shown, cover_px: Option<(u32, &[u8])>, style: Style) {
        if !self.in_taskbar() {
            self.attach();
            if !self.in_taskbar() {
                return;
            }
        }
        self.scale = scale_of(self.tray);
        let s = self.scale;
        let tray = self.tray_client();
        let h = (tray.bottom - tray.top).max(1);
        // A fixed width for each mode, so the widget keeps its place as songs change.
        self.mode = shown.mode;
        self.liked = shown.liked;
        let w_dip = width(self.mode, style.text);
        let w = (w_dip * s).round() as i32;
        if self.want.is_none() {
            // Not dragged yet: as far right as it fits, which is just left of the notification
            // area and of any other widget there.
            self.want = Some(self.saved.map_or(tray.right - w, |dip| (dip as f32 * s).round() as i32));
        }
        if self.rescan {
            self.ask_for_buttons();
        }
        // Shown only once the buttons are known, so it never appears on top of them first (except
        // where a drag has put it).
        let held = self.dragging || self.landing || self.glide.is_some();
        if self.buttons.is_none() && !held {
            return;
        }
        let wait = self.other_dragging();
        let left = match self.left {
            Some(l) if held || wait || (!self.dirty && w == self.placed_w) => l,
            _ => self.free_spot(self.want.unwrap_or(0), w),
        };
        self.dirty = wait;
        self.placed_w = w;
        self.left = Some(left);
        self.size = (w, h);
        // To the front only from under something: other widgets put themselves in front too, and
        // the two would take turns for ever.
        let order = if !self.visible() || (!wait && self.covered()) { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOZORDER };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), left, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW | order);
        }
        self.draw(g, now, shown, cover_px, style, w_dip, h as f32 / s);
    }

    /// How far right a drag may take it: up to the notification area. (On other displays that has no
    /// window; there the clock is one of the buttons it keeps clear of once let go.)
    fn furthest(&self) -> i32 {
        let end = unsafe {
            let mut r = RECT::default();
            match FindWindowExW(Some(self.tray), None, w!("TrayNotifyWnd"), PCWSTR::null()) {
                Ok(h) if IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() => self.to_client(r.left, r.right).0,
                _ => self.tray_client().right,
            }
        };
        (end - self.size.0).max(0)
    }

    /// Lifts the widget: above everything it may cross.
    fn lift(&mut self) {
        self.dragging = true;
        self.landing = false;
        self.hover = None;
        self.settle_on(self.tray);
        unsafe {
            let _ = SetPropW(self.hwnd, MOVING, Some(HANDLE(self.hwnd.0)));
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    /// From now on it belongs in `tray`.
    fn settle_on(&mut self, tray: HWND) {
        self.home = if main_taskbar() == Some(tray) { String::new() } else { display_of(tray) };
    }

    /// The other display's taskbar a drag has reached: the pointer is on that taskbar, or further
    /// into that display than a taskbar's height (with one display above another, the pointer strays
    /// a little over the edge while dragging along the taskbar).
    fn reached(&self, p: POINT) -> Option<HWND> {
        unsafe {
            let (here, there) = (monitor_of(self.tray), MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST));
            if here == there {
                return None;
            }
            let tray = other_taskbars().chain(main_taskbar()).find(|&t| t != self.tray && monitor_of(t) == there)?;
            let (mut bar, mut mi) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
            let _ = GetWindowRect(tray, &mut bar);
            let _ = GetMonitorInfoW(here, &mut mi);
            let m = mi.rcMonitor;
            let past = (m.left - p.x).max(p.x - m.right).max(m.top - p.y).max(p.y - m.bottom);
            (PtInRect(&bar, p).as_bool() || past > self.size.1).then_some(tray)
        }
    }

    /// Takes a dragged widget into another taskbar, held at the same point under the pointer.
    fn cross(&mut self, tray: HWND, p: POINT) {
        let Some((start, left0, hit)) = self.press else { return };
        let grab = self.to_client(start.x, 0).0 - left0;
        let grab = (grab as f32 * scale_of(tray) / self.scale).round() as i32;
        self.enter(tray);
        self.settle_on(tray);
        self.press = Some((p, self.to_client(p.x, 0).0 - grab, hit));
        self.left = None; // the same number is another place here
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            // Changing its parent can take the mouse from it.
            SetCapture(self.hwnd);
        }
    }

    /// Let go: it belongs in the free place nearest to where it is, and glides there (at once when
    /// Windows' animations are off).
    fn land(&mut self) {
        let from = self.left.unwrap_or(0);
        if self.buttons.is_none() {
            self.want = Some(from);
            self.landing = true;
            return;
        }
        let to = self.free_spot(from, self.size.0);
        self.want = Some(to);
        self.hover = None;
        self.glide = Some((from, Instant::now()));
        if to == from || !crate::animations_on() || unsafe { SetTimer(Some(self.hwnd), T_GLIDE, USER_TIMER_MINIMUM, None) } == 0 {
            self.move_to(to);
            self.settled();
        }
    }

    /// The glide's next step. True once it has settled and needs drawing as at rest.
    pub fn glide_step(&mut self) -> bool {
        let (Some((from, since)), Some(to)) = (self.glide, self.want) else { return false };
        let t = (since.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.0);
        // Fast at first, then easing in.
        self.move_to(to + ((from - to) as f32 * (1.0 - t).powi(3)).round() as i32);
        if t < 1.0 {
            return false;
        }
        self.settled();
        true
    }

    /// Ends the glide, if there is one: from now on it is placed like any widget at rest.
    fn settled(&mut self) {
        self.glide = None;
        self.dirty = true;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_GLIDE);
            let _ = RemovePropW(self.hwnd, MOVING);
        }
    }

    /// Moves the widget, and nothing else about it (pixels from the taskbar's left edge).
    fn move_to(&mut self, left: i32) {
        if self.left == Some(left) {
            return;
        }
        self.left = Some(left);
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, left, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Its taskbar's scale, for asking for a cover in the right size.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The display it was dragged to, for saving; empty for the main taskbar.
    pub fn home(&self) -> &str {
        &self.home
    }

    /// Where it was dragged to, in layout units, for saving.
    pub fn left_dip(&self) -> Option<u32> {
        self.want.map(|l| (l as f32 / self.scale).round().max(0.0) as u32)
    }

    /// Its controls for a screen reader, left to right: what they are called and where they are, in
    /// client pixels. `shown` is what it shows.
    pub fn controls(&self, now: &Playing, shown: &Shown) -> Vec<(Hit, String, RECT)> {
        let cw = self.size.0 as f32 / self.scale - MARGIN * 2.0;
        let open = match self.mode {
            Mode::Song if now.artists.is_empty() => format!("Aux, {}", shown.title),
            Mode::Song => format!("Aux, {} by {}", shown.title, now.artists),
            Mode::Resume => format!("Aux, last played {}", shown.title),
            Mode::Idle => format!("Aux, {}", shown.title),
        };
        let mut all = vec![(Hit::Open, open, 0.0)];
        match self.mode {
            Mode::Song => all.extend(buttons(cw).map(|(hit, left)| {
                let name = match hit {
                    Hit::Prev => "Previous",
                    Hit::Next => "Next",
                    _ if now.paused => "Play",
                    _ => "Pause",
                };
                (hit, name.to_string(), left)
            })),
            Mode::Resume => all.push((Hit::Resume, format!("Play {}", shown.title), resume_button(cw))),
            Mode::Idle => {}
        }
        let px = |x: f32| ((x + MARGIN) * self.scale).round() as i32;
        let ends: Vec<f32> = all.iter().skip(1).map(|c| c.2).chain([cw]).collect();
        all.into_iter().zip(ends).map(|((hit, name, left), end)| (hit, name, RECT { left: px(left), top: 0, right: px(end), bottom: self.size.1 })).collect()
    }

    /// What is under client x (pixels). Each button's area reaches halfway into the gaps.
    pub fn hit(&self, x: i32) -> Hit {
        let cw = self.size.0 as f32 / self.scale - MARGIN * 2.0;
        let x = x as f32 / self.scale - MARGIN;
        match self.mode {
            Mode::Idle => return Hit::Open,
            Mode::Resume => return if x < resume_button(cw) { Hit::Open } else { Hit::Resume },
            Mode::Song => {}
        }
        let [(_, prev), (_, toggle), (_, next)] = buttons(cw);
        if x < prev {
            Hit::Open
        } else if x < toggle {
            Hit::Prev
        } else if x < next {
            Hit::Toggle
        } else {
            Hit::Next
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, g: &Gfx, now: &Playing, shown: &Shown, cover_px: Option<(u32, &[u8])>, style: Style, w: f32, h: f32) {
        let (pw, ph) = self.size;
        if self.surface.as_ref().is_none_or(|s| s.w != pw || s.h != ph) {
            self.surface = None;
            self.cover = None;
            self.surface = Surface::new(g, pw, ph);
        }
        let Some(surf) = self.surface.as_ref() else { return };
        let rt: &ID2D1RenderTarget = &surf.rt;
        unsafe {
            if !surf.begin() {
                return;
            }
            let dpi = 96.0 * self.scale;
            rt.SetDpi(dpi, dpi);
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            let url = &shown.img;
            if !self.cover.as_ref().is_some_and(|(u, _)| u == url) {
                self.cover = cover_px.and_then(|(size, px)| gfx::bitmap(rt, size, px)).map(|b| (url.clone(), b));
            }
            if let Ok(p) = Paint::new(rt, g) {
                let cover = self.cover.as_ref().filter(|(u, _)| u == url).map(|(_, b)| b);
                let look = Look { style, mode: self.mode, liked: self.liked, hover: self.hover, pressed: self.press.map(|(_, _, h)| h), dragging: self.dragging || self.landing || self.glide.is_some() };
                paint(&p, &look, now, cover, &shown.title, &shown.sub, w, h);
            }
            if rt.EndDraw(None, None).is_err() {
                self.surface = None;
                self.cover = None;
                return;
            }
            surf.show(self.hwnd, None, 255);
        }
    }

    // ---- Pointer ------------------------------------------------------------------------------

    /// Mouse moved (client x, screen point). Returns true if the widget needs drawing again: a
    /// drag draws it once, as it lifts, and from then on only moves it.
    pub fn mouse_move(&mut self, x: i32, screen: POINT) -> bool {
        if !self.tracking {
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking = true;
        }
        if let Some((start, left0, _)) = self.press {
            let slop = (DRAG_SLOP as f32 * self.scale).round() as i32;
            let reached = self.reached(screen);
            let lifted = !self.dragging && ((screen.x - start.x).abs() > slop || reached.is_some());
            if lifted {
                self.lift();
            }
            if let Some(tray) = reached {
                self.cross(tray, screen);
            }
            if self.dragging {
                let (start, left0, _) = self.press.unwrap_or((start, left0, Hit::Open));
                self.move_to((left0 + screen.x - start.x).clamp(0, self.furthest()));
                return lifted || reached.is_some();
            }
        }
        let h = self.under(x, screen);
        if h != self.hover {
            self.hover = h;
            return true;
        }
        false
    }

    /// What is under the pointer; nothing when a press has taken it beside the widget.
    fn under(&self, x: i32, screen: POINT) -> Option<Hit> {
        let r = self.screen_rect();
        let over = (r.left..r.right).contains(&screen.x) && (r.top..r.bottom).contains(&screen.y);
        over.then(|| self.hit(x))
    }

    /// Whether a button press is still held, dragging or not.
    pub fn pressed(&self) -> bool {
        self.press.is_some()
    }

    pub fn mouse_leave(&mut self) -> bool {
        self.tracking = false;
        if self.press.is_none() && self.hover.take().is_some() {
            return true;
        }
        false
    }

    pub fn mouse_down(&mut self, x: i32, screen: POINT) {
        self.press = Some((screen, self.left.unwrap_or(0), self.hit(x)));
        // Caught in mid-glide, the drag goes on from here.
        self.dragging = self.glide.take().is_some() | std::mem::take(&mut self.landing);
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_GLIDE);
            SetCapture(self.hwnd);
        }
    }

    /// Button released (client x, screen point): the click's target, or None after a drag (then
    /// the place is saved).
    pub fn mouse_up(&mut self, x: i32, screen: POINT) -> (Option<Hit>, bool) {
        let press = self.press.take();
        let dragged = std::mem::replace(&mut self.dragging, false);
        unsafe {
            let _ = ReleaseCapture();
        }
        self.hover = self.under(x, screen);
        if dragged {
            self.land();
        }
        match press {
            Some((_, _, h)) if !dragged && self.hover == Some(h) => (Some(h), false),
            _ => (None, dragged),
        }
    }

    /// The press was taken away. Returns whether there was one (the widget needs drawing again)
    /// and whether it was a drag (then the place is saved).
    pub fn cancel_press(&mut self) -> (bool, bool) {
        let pressed = self.press.take().is_some();
        let dragged = self.dragging;
        self.dragging = false;
        if dragged {
            self.land();
        }
        (pressed, dragged)
    }
}

/// The widget's settings: the taskbar's theme, the accent, and whether it shows the song's name.
#[derive(Clone, Copy)]
pub struct Style {
    pub light: bool,
    pub accent: Rgb,
    pub text: bool,
}

/// How the widget looks at the moment.
pub struct Look {
    pub style: Style,
    pub mode: Mode,
    /// See `Shown::liked`.
    pub liked: bool,
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
    pub dragging: bool,
}

/// The widget's width in layout units (the chip and the room for its shadow). Without `text` it
/// is only the cover and its buttons.
pub fn width(mode: Mode, text: bool) -> f32 {
    let chip = match (mode, text) {
        (Mode::Song, true) => CHIP_SONG,
        (Mode::Resume, true) => CHIP_RESUME,
        (Mode::Idle, true) => CHIP_IDLE,
        (Mode::Song, false) => PAD + ART + GAP + BTN * 3.0 + PAD,
        (Mode::Resume, false) => PAD + ART + GAP + BTN + PAD,
        (Mode::Idle, false) => PAD + ART + PAD,
    };
    chip + MARGIN * 2.0
}

/// Draws the widget, `w` by `h` layout units, on a transparent surface.
#[allow(clippy::too_many_arguments)]
pub fn paint(p: &Paint, look: &Look, now: &Playing, cover: Option<&ID2D1Bitmap>, title: &str, sub: &str, w: f32, h: f32) {
    let light = look.style.light;
    let ink = if light { Rgb(0x1A1A1A) } else { Rgb(0xFFFFFF) };
    // Secondary text and the idle note, as alpha on the ink and as a solid colour (over the
    // taskbar's usual colour) for the line icon.
    let dim = if light { 0.62 } else { 0.68 };
    let dim_ink = if light { ink.mix(Rgb(0xF3F3F3), 0.38) } else { ink.mix(Rgb(0x202020), 0.32) };
    let slot = if light { 0.10 } else { 0.12 };
    let ch = CHIP_H.min(h - 4.0);
    let (x0, y0) = (MARGIN, ((h - ch) / 2.0).round());
    let cw = w - MARGIN * 2.0;
    let chip = rect(x0, y0, cw, ch);
    let edge = if light { 0.06 } else { 0.08 };
    if look.dragging {
        // Lifted off the taskbar: a solid chip with a soft shadow.
        for i in 1..=4 {
            let s = i as f32;
            p.fill(rect(x0 - s, y0 - s + 3.0, cw + s * 2.0, ch + s * 2.0), 6.0 + s, Rgb(0), 0.05);
        }
        p.fill(chip, 6.0, if light { Rgb(0xFFFFFF) } else { Rgb(0x2B2B2B) }, 1.0);
        p.outline(chip, 6.0, ink, edge, 1.0);
    } else if look.hover.is_some() {
        // Under the pointer: a faint lift and an edge, like a taskbar button.
        let held = look.pressed == Some(Hit::Open) && look.hover == Some(Hit::Open);
        p.fill(chip, 6.0, ink, if light { 0.05 } else { 0.08 } * if held { 1.6 } else { 1.0 });
        p.outline(chip, 6.0, ink, edge, 1.0);
    } else {
        // At rest the chip is invisible but not empty: Windows sends clicks on fully transparent
        // pixels of a layered window to the taskbar beneath, so the whole chip keeps an alpha of
        // 1/255 to stay clickable between and around the text. It is in the taskbar's own grey,
        // which moves the colour under it by under half a level (white at 2/255 showed as a box).
        p.fill(chip, 6.0, if light { Rgb(0xF3F3F3) } else { Rgb(0x202020) }, 1.0 / 255.0);
    }
    let cy = y0 + ch / 2.0;
    let art = rect(x0 + PAD, cy - ART / 2.0, ART, ART);
    let text = look.style.text;
    let tx = art.right + GAP;
    // A button's fill, stronger while it is pressed.
    let button_fill = if light { 0.06 } else { 0.10 } * if look.pressed == look.hover { 2.0 } else { 1.0 };
    let cb = |l: f32| rect(x0 + l, cy - BTN / 2.0, BTN, BTN);
    if look.mode == Mode::Idle {
        // Nothing to show: the note on its own (no tile) and one quiet line.
        p.icon(Icon::Note, art.left + ART / 2.0, cy, 16.0, dim_ink);
        if text {
            p.text_a(title, Font::Label, rect(tx, y0, x0 + cw - GAP - tx, ch), ink, dim, Align::Left, true);
        }
        return;
    }
    // The cover (dimmed while a song is paused), or the note on a tile until it arrives.
    match cover {
        Some(bmp) => p.image_a(bmp, art, 4.0, if look.mode == Mode::Song && now.paused { 0.6 } else { 1.0 }),
        None => {
            p.fill(art, 4.0, ink, slot);
            p.icon(if look.liked { Icon::Heart } else { Icon::Note }, art.left + ART / 2.0, cy, 16.0, dim_ink);
        }
    }
    if look.mode == Mode::Resume {
        // The last playlist's name over "Last played", and a play button that starts it again.
        let b = resume_button(cw);
        if text {
            let tw = x0 + b - GAP - tx;
            p.text(title, Font::Label, rect(tx, cy - 14.5, tw, 15.0), ink, Align::Left, true);
            p.text_a(sub, Font::Tiny, rect(tx, cy + 0.5, tw, 14.0), ink, dim, Align::Left, true);
        }
        if look.hover == Some(Hit::Resume) {
            p.fill(cb(b), 6.0, ink, button_fill);
        }
        p.icon(Icon::Play, x0 + b + BTN / 2.0, cy, 16.0, ink);
        return;
    }
    // Song and artist, in the cover's height: the title against its top, the artist below, and
    // the progress line along its bottom edge, under the text only.
    let [(_, prev), (_, toggle), (_, next)] = buttons(cw);
    let tw = x0 + prev - GAP - tx;
    if text {
        p.text(title, Font::Label, rect(tx, cy - 15.5, tw, 15.0), ink, Align::Left, true);
        p.text_a(sub, Font::Tiny, rect(tx, cy - 1.0, tw, 14.0), ink, dim, Align::Left, true);
    }
    // Previous, play or pause, and next: always showing.
    if let Some(hot) = look.hover.filter(|h| matches!(h, Hit::Prev | Hit::Toggle | Hit::Next)) {
        let r = match hot {
            Hit::Prev => cb(prev),
            Hit::Next => cb(next),
            _ => cb(toggle),
        };
        p.fill(r, 6.0, ink, button_fill);
    }
    p.icon(Icon::Prev, x0 + prev + BTN / 2.0, cy, 16.0, ink);
    let glyph = if now.paused { Icon::Play } else { Icon::Pause };
    p.icon(glyph, x0 + toggle + BTN / 2.0, cy, 16.0, ink);
    p.icon(Icon::Next, x0 + next + BTN / 2.0, cy, 16.0, ink);
    // Progress: a 2-unit line in the accent (dim while paused).
    if text && now.dur_ms > 0.0 {
        let frac = (now.position(Instant::now()) / now.dur_ms).clamp(0.0, 1.0) as f32;
        let (lx, lw, ly) = (tx, tw, art.bottom - 2.0);
        p.fill(rect(lx, ly, lw, 2.0), 1.0, ink, slot);
        if now.paused {
            p.fill(rect(lx, ly, (lw * frac).max(2.0), 2.0), 1.0, ink, dim);
        } else {
            p.fill(rect(lx, ly, (lw * frac).max(2.0), 2.0), 1.0, look.style.accent, 1.0);
        }
    }
}

/// Set while the taskbar's buttons are looked up. The widget has no buttons of its own for UI
/// Automation then, or Aux would keep clear of itself.
pub static LOOKING: AtomicBool = AtomicBool::new(false);

/// The last lookup's taskbar and its buttons, handed from the worker thread to the UI thread.
#[allow(clippy::type_complexity)]
static FOUND: Mutex<Option<(isize, Vec<(i32, i32)>)>> = Mutex::new(None);

/// Starts the thread that looks up the taskbar's buttons. UI Automation must not be called from
/// the thread that owns the widget: the widget is inside the taskbar it searches, so the search
/// would wait on that very thread. Requests are (taskbar, window to tell); only the latest of
/// several waiting ones is served.
fn start_scanner() -> Option<Sender<(isize, isize)>> {
    let (tx, rx) = channel::<(isize, isize)>();
    let (ok_tx, ok_rx) = channel::<bool>();
    std::thread::Builder::new()
        .name("taskbar-scan".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: Option<IUIAutomation> = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
            let _ = ok_tx.send(uia.is_some());
            let Some(uia) = uia else { return };
            while let Ok(mut job) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    job = newer;
                }
                let (tray, notify) = (HWND(job.0 as *mut _), HWND(job.1 as *mut _));
                LOOKING.store(true, Ordering::SeqCst);
                let spans = button_spans(&uia, tray);
                LOOKING.store(false, Ordering::SeqCst);
                if let Ok(mut f) = FOUND.lock() {
                    *f = Some((job.0, spans));
                }
                let _ = PostMessageW(Some(notify), crate::WM_BUTTONS, WPARAM(0), LPARAM(0));
            }
        })
        .ok()?;
    ok_rx.recv().ok().filter(|&ok| ok).map(|_| tx)
}

/// The taskbar's buttons (Start, search, pinned and open apps, notification icons), which on
/// Windows 11 have no windows of their own, as spans in screen pixels.
fn button_spans(u: &IUIAutomation, tray: HWND) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    unsafe {
        let found = (|| -> windows::core::Result<IUIAutomationElementArray> {
            let root = u.ElementFromHandle(tray)?;
            let cond = u.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
            let cache = u.CreateCacheRequest()?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache)
        })();
        if let Ok(list) = found {
            for i in 0..list.Length().unwrap_or(0) {
                if let Ok(r) = list.GetElement(i).and_then(|e| e.CachedBoundingRectangle()) {
                    if r.right > r.left {
                        out.push((r.left, r.right));
                    }
                }
            }
        }
    }
    out
}