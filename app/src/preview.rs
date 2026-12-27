//! Debug builds only: `auxplayer.exe --preview [folder]` draws the flyout and the taskbar widget in
//! each of their states, from invented sample data, to PNG files, then exits. It starts no player,
//! adds no tray icon and touches no stored settings, so it can run beside a running copy. Used to
//! compare the build with the approved design.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_numerics::Matrix3x2;

use crate::band;
use crate::gfx::{self, Gfx, Paint, Rgb, Theme};
use crate::glass::Sheet;
use crate::panel::{Flags, Found, Img, Playing, Playlist, Status, Track, Tracks, Ui, View, Act};

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// The flyout's last kept frame: its width in pixels, and BGRA pixels.
    static FRAME: RefCell<(u32, Vec<u8>)> = const { RefCell::new((0, Vec::new())) };
}

/// Keeps the next frame the flyout draws, for `colour_at`. The e2e tests' copies run on a desktop
/// that is never shown, where Windows has no picture of the window to capture.
pub fn want_frame() {
    WANTED.set(true);
}

/// Keeps this frame if it is wanted; called once it is drawn, before EndDraw.
pub fn keep_frame(rt: &ID2D1RenderTarget) {
    if WANTED.take() {
        FRAME.set(read(rt).unwrap_or_default());
    }
}

fn read(rt: &ID2D1RenderTarget) -> Result<(u32, Vec<u8>)> {
    unsafe {
        let ctx: ID2D1DeviceContext = rt.cast()?;
        let size = rt.GetPixelSize();
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: rt.GetPixelFormat(),
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let copy = ctx.CreateBitmap(size, None, 0, &props)?;
        copy.CopyFromRenderTarget(None, rt, None)?;
        let m = copy.Map(D2D1_MAP_OPTIONS_READ)?;
        let rows = std::slice::from_raw_parts(m.bits, (m.pitch * size.height) as usize);
        let px = rows.chunks_exact(m.pitch as usize).flat_map(|r| &r[..size.width as usize * 4]).copied().collect();
        copy.Unmap()?;
        Ok((size.width, px))
    }
}

/// The kept frame's colour at a pixel as 0xRRGGBB, or -1 outside it.
pub fn colour_at(x: u32, y: u32) -> isize {
    FRAME.with_borrow(|(w, px)| match px.get(((y * w + x) * 4) as usize..) {
        Some([b, g, r, _, ..]) if x < *w => isize::from(*r) << 16 | isize::from(*g) << 8 | isize::from(*b),
        _ => -1,
    })
}

/// The previews' display scaling: 150%, or AUX_PREVIEW_SCALE (1 shows what a 100% screen does).
fn scale() -> f32 {
    static S: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("AUX_PREVIEW_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.5))
}

/// Invented sample playlists: name, song count, and two colours for a made-up cover.
const LISTS: [(&str, i64, u32, u32); 11] = [
    ("Late drive", 42, 0x3B4A7A, 0xE0A458),
    ("Sunday slow", 18, 0x7A5C4A, 0xF2D0A4),
    ("Focus", 120, 0x2F5D50, 0x9FD8C6),
    ("Gym rotation", 64, 0x7A2E3B, 0xF28B82),
    ("Old favourites", 1310, 0x4A4A52, 0xC9C9D1),
    ("Rainy day", 27, 0x35506B, 0xA8C5E2),
    ("Road trip", 88, 0x6B5B2E, 0xE8D27A),
    ("Sleep", 15, 0x2E2A4A, 0x8E86C9),
    ("Throwbacks", 76, 0x5A3A5E, 0xD6A2E8),
    ("Morning", 22, 0x5E4B2A, 0xF0C674),
    ("A playlist with a very long name that will not fit", 9, 0x3A5E4B, 0xA2E8C4),
];

const SONGS: [(&str, &str, u64); 10] = [
    ("Northbound", "Ivy Lane", 222_000),
    ("Glass Coast", "The Morrow", 245_000),
    ("Neon Hours", "Kaito Ren", 198_000),
    ("Paper Lanterns", "June Arden", 176_000),
    ("Low Tide", "Halcyon", 261_000),
    ("Slow Burn", "Mira Vale", 213_000),
    ("Afterglow", "Ivy Lane", 230_000),
    ("Harbour Lights", "The Morrow", 192_000),
    ("Static Bloom (Extended Mix) featuring Someone With a Long Name", "Kaito Ren", 207_000),
    ("Last Train", "June Arden", 284_000),
];

/// A made-up square cover: one colour with a disc of another in the corner.
fn cover(c1: u32, c2: u32) -> Img {
    let n = 96u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    let (cx, cy, r) = (n as f32 * 0.92, n as f32 * 0.92, n as f32 * 0.42);
    for y in 0..n {
        for x in 0..n {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let c = if d < r { c2 } else { c1 };
            px.extend_from_slice(&[(c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8, 255]);
        }
    }
    Img { size: n, px, bmp: None, failed: None }
}

const LIKED_URI: &str = "spotify:user:sample:collection";

fn sample_ui() -> Ui {
    let mut ui = Ui::new(0.6, Flags { startup: true, keys: true, theme: 0, accent: 0, band_text: true, ..Default::default() }, true);
    ui.status = Status::Ready;
    ui.scale = scale();
    ui.viewport = crate::panel::HEIGHT;
    let lists = LISTS
        .iter()
        .enumerate()
        .map(|(i, &(name, count, c1, c2))| {
            let img = format!("sample:list{i}");
            ui.images.insert(img.clone(), cover(c1, c2));
            Playlist { id: format!("p{i}"), uri: format!("spotify:playlist:p{i}"), name: name.into(), own: true, count, img, snapshot: String::new() }
        })
        .collect();
    ui.playlists = Some(lists);
    let liked = Playlist { id: "liked".into(), uri: LIKED_URI.into(), name: "Liked Songs".into(), count: 1204, ..Default::default() };
    ui.playlists.as_mut().unwrap().insert(0, liked);
    ui.plan = String::new();
    if let Some(l) = ui.playlists.as_mut().and_then(|l| l.get_mut(6)) {
        l.img = String::new();
    }
    let items = SONGS
        .iter()
        .enumerate()
        .map(|(j, &(name, artists, ms))| Track { name: name.into(), artists: artists.into(), uri: format!("spotify:track:t{j}"), ms, ..Default::default() })
        .collect();
    ui.tracks.insert("p0".into(), Tracks { items, readable: true, loading: false, ..Default::default() });
    ui
}

type State = (&'static str, fn(&mut Ui));

/// The search open with `text` typed, and the first `n` sample songs found.
fn searching(ui: &mut Ui, text: &str, n: usize) {
    ui.view = View::Search;
    ui.focus = Some(Act::SearchBox);
    ui.search.caret = true;
    ui.search.field.insert(&text.encode_utf16().collect::<Vec<u16>>());
    ui.search.asked = ui.search.query();
    let song = |(j, &(name, artists, ms)): (usize, &(&str, &str, u64))| Found {
        track: Track { name: name.into(), artists: artists.into(), uri: format!("spotify:track:t{j}"), ms, img: format!("sample:list{}", j % LISTS.len()) },
        album: String::new(),
    };
    ui.search.found = SONGS.iter().enumerate().take(n).map(song).collect();
    ui.look();
}

/// The playlists' own songs read, so the search finds them there: the first `n` read, the next on its way.
fn read_songs(ui: &mut Ui, n: usize) {
    let lists: Vec<Playlist> = ui.playlists.iter().flatten().cloned().collect();
    for (i, pl) in lists.iter().enumerate().take(n + 1) {
        let song = |(j, &(name, artists, ms)): (usize, &(&str, &str, u64))| Track { name: name.into(), artists: artists.into(), uri: format!("spotify:track:t{j}"), ms, img: format!("sample:list{}", j % LISTS.len()) };
        let items = if i < n { SONGS.iter().enumerate().skip(i % 3).map(song).collect() } else { Vec::new() };
        ui.tracks.insert(pl.id.clone(), Tracks { items, readable: i < n, loading: i == n, ..Default::default() });
    }
    ui.look();
}

/// The search open over a playlist, with `text` typed.
fn sifting(ui: &mut Ui, text: &str) {
    ui.view = View::Playlist(1);
    ui.sifting = true;
    ui.focus = Some(Act::SearchBox);
    ui.search.caret = true;
    ui.search.field.insert(&text.encode_utf16().collect::<Vec<u16>>());
    ui.look();
}

/// The search in each of its states.
const SEARCHES: [State; 15] = [
    ("liked-songs", |ui| {
        read_songs(ui, 1);
        ui.view = View::Playlist(0);
        ui.tracks.get_mut("liked").unwrap().items[3].img.clear();
    }),
    ("search-own", |ui| {
        searching(ui, "neon", 6);
        read_songs(ui, 99);
    }),
    ("search-own-all", |ui| {
        searching(ui, "neon", 6);
        read_songs(ui, 99);
        ui.search.all = true;
        ui.hover = Some(Act::Own(1));
    }),
    ("search-own-reading", |ui| {
        searching(ui, "neon", 6);
        read_songs(ui, 1);
    }),
    ("search-own-failed", |ui| {
        searching(ui, "neon", 0);
        read_songs(ui, 99);
        ui.search.msg = Some("Couldn\u{2019}t search. Press Enter to try again.".into());
        ui.hover = Some(Act::AllOwn);
    }),
    ("sift-empty", |ui| sifting(ui, "")),
    ("sift", |ui| {
        sifting(ui, "neon");
        ui.hover = Some(Act::Track(0));
    }),
    ("sift-none", |ui| sifting(ui, "nothing like it")),
    ("search", |ui| searching(ui, "", 0)),
    ("search-found", |ui| searching(ui, "neon hours", 10)),
    ("search-long", |ui| {
        searching(ui, "a very long search that does not fit in the box at all", 10);
        ui.search.field.go(44, true);
        ui.scroll = 60.0;
        ui.hover = Some(Act::ScrollBar);
    }),
    ("search-loading", |ui| {
        searching(ui, "neon", 0);
        ui.search.loading = true;
        ui.hover = Some(Act::ClearSearch);
    }),
    ("search-none", |ui| searching(ui, "nothing like it", 0)),
    ("search-failed", |ui| {
        searching(ui, "neon", 0);
        ui.search.msg = Some("Couldn\u{2019}t search. Press Enter to try again.".into());
    }),
    ("search-focus", |ui| {
        searching(ui, "neon", 3);
        ui.keyboard = true;
        ui.focus = Some(Act::Track(1));
    }),
];

/// The keyboard shortcuts screen in each of its states.
const SHORTCUTS: [State; 8] = [
    ("shortcuts-none", |ui| ui.view = View::Shortcuts),
    ("shortcuts", |ui| {
        some_shortcuts(ui, false);
        ui.hover = Some(Act::Shortcut(1));
    }),
    ("shortcuts-recording", |ui| {
        some_shortcuts(ui, false);
        ui.shortcuts.record(1);
    }),
    // Every modifier held so far, for one that has no keys yet.
    ("shortcuts-held", |ui| {
        some_shortcuts(ui, false);
        ui.shortcuts.sample(1, 0, false);
        ui.shortcuts.record(1);
        ui.shortcuts.sample_recording(0xF, None);
    }),
    ("shortcuts-error", |ui| {
        some_shortcuts(ui, false);
        ui.shortcuts.record(1);
        ui.shortcuts.sample_recording(0, Some("Play or pause already uses Ctrl+Alt+Shift+F13."));
        ui.keyboard = true;
        ui.focus = Some(Act::Shortcut(1));
    }),
    ("shortcuts-unavailable", |ui| some_shortcuts(ui, true)),
    // A key whose name (the number pad's Del) leaves no room for the caps.
    ("shortcuts-long", |ui| {
        some_shortcuts(ui, false);
        ui.shortcuts.sample(0, 0xF6E, false);
        ui.shortcuts.record(3);
        ui.hover = Some(Act::ClearShortcut(3));
    }),
    // The way in to them, in Settings, under the pointer.
    ("shortcuts-row", |ui| {
        ui.view = View::Settings;
        ui.hover = Some(Act::Shortcuts);
    }),
];

/// Shortcuts from the shortest name to the longest, some of them another program's if `refused`.
fn some_shortcuts(ui: &mut Ui, refused: bool) {
    ui.view = View::Shortcuts;
    // Ctrl+Alt+P, Ctrl+Alt+Right, F9, and Page Up and Down with every modifier but one or all.
    for (i, keys) in [0x350, 0x327, 0x078, 0x721, 0xF22].into_iter().enumerate() {
        ui.shortcuts.sample(i, keys, refused && (i == 1 || i == 3));
    }
}

fn playing(paused: bool) -> Playing {
    Playing {
        active: true,
        paused,
        pos_ms: 84_000.0,
        dur_ms: 198_000.0,
        at: Instant::now(),
        shuffle: true,
        repeat: 0,
        ctx: "spotify:playlist:p0".into(),
        name: "Neon Hours".into(),
        artists: "Kaito Ren".into(),
        uri: "spotify:track:t2".into(),
        from: String::new(),
        img: "sample:list0".into(),
    }
}

/// Draws into a w × h (layout units) image and saves it as a PNG.
fn save(g: &Gfx, w: f32, h: f32, path: &Path, draw: impl FnOnce(&Paint)) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let (pw, ph) = ((w * scale()).round() as u32, (h * scale()).round() as u32);
        let bmp = wic.CreateBitmap(pw, ph, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale(),
            dpiY: 96.0 * scale(),
            ..Default::default()
        };
        let rt = g.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        if let Ok(p) = Paint::new(&rt, g) {
            draw(&p);
        }
        rt.EndDraw(None, None)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let Some(frame) = frame else { return Ok(()) };
        frame.Initialize(None)?;
        frame.SetSize(pw, ph)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(&bmp, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()?;
    }
    Ok(())
}

fn flyout(g: &Gfx, dir: &Path, name: &str, dark: bool, setup: impl FnOnce(&mut Ui)) -> Result<()> {
    flyout_over(g, dir, name, dark, Desktop::Usual, setup)
}

/// What is behind a flyout made of glass.
#[derive(Clone, Copy)]
enum Desktop {
    /// A wallpaper with a document window partly behind the flyout.
    Usual,
    Plain(u32),
    /// A page of large text, black on white or the other way round.
    Text(bool),
}

impl Desktop {
    fn draw(self, p: &Paint, w: f32, h: f32, dark: bool) {
        match self {
            Desktop::Usual => {
                let (a, b, c, d) = if dark { (0x10243F, 0x5B2A6E, 0xE0785A, 0x2F7F8F) } else { (0x8FC6F0, 0xF3C6D8, 0xF7B267, 0x4F9DDB) };
                crate::look::gradient(p, gfx::rect(0.0, 0.0, w, h), Rgb(a), Rgb(b));
                p.circle(60.0, 330.0, 95.0, Rgb(c), 1.0);
                p.circle(330.0, 90.0, 80.0, Rgb(d), 1.0);
                p.fill(gfx::rect(150.0, 175.0, 260.0, 190.0), 8.0, Rgb(if dark { 0x1B1D22 } else { 0xFFFFFF }), 1.0);
                for i in 0..9 {
                    p.fill(gfx::rect(166.0, 193.0 + i as f32 * 18.0, 170.0 - (i % 3) as f32 * 28.0, 5.0), 2.5, Rgb(0x8A8F99), 0.8);
                }
            }
            Desktop::Plain(c) => p.fill(gfx::rect(0.0, 0.0, w, h), 0.0, Rgb(c), 1.0),
            Desktop::Text(black) => {
                let (page, ink) = if black { (0xFFFFFF, 0) } else { (0, 0xFFFFFF) };
                p.fill(gfx::rect(0.0, 0.0, w, h), 0.0, Rgb(page), 1.0);
                for i in 0..(h / 26.0) as i32 {
                    p.text("The quick brown fox jumps over the lazy dog", gfx::Font::Title, gfx::rect(-8.0 * (i % 4) as f32, i as f32 * 26.0, 700.0, 26.0), Rgb(ink), gfx::Align::Left, true);
                }
            }
        }
    }
}

fn flyout_over(g: &Gfx, dir: &Path, name: &str, dark: bool, desktop: Desktop, setup: impl FnOnce(&mut Ui)) -> Result<()> {
    let mut ui = sample_ui();
    setup(&mut ui);
    let t = Theme::new(dark, ui.flags.accent);
    let (w, h) = (crate::panel::WIDTH, crate::panel::HEIGHT);
    ui.viewport = h;
    let path = dir.join(format!("flyout-{name}-{}.png", if dark { "dark" } else { "light" }));
    if !ui.flags.glass {
        return save(g, w, h, &path, |p| {
            p.fill(gfx::rect(0.0, 0.0, w, h), 0.0, t.bg, 1.0);
            ui.render(p, &t, Instant::now());
        });
    }
    let around = Sheet::around(scale()) as f32 / scale();
    save(g, w + around * 2.0, h + around * 2.0, &path, |p| {
        let (dw, dh) = (w + around * 2.0, h + around * 2.0);
        desktop.draw(p, dw, dh, dark);
        ui.sheet = sheet_of(p.rt, w, h);
        let place = Matrix3x2::translation(around, around);
        unsafe { p.rt.SetTransform(&place) };
        ui.render(p, &t, Instant::now());
        // Making the glass also makes its shadow, which in the app is a window under the flyout: so the
        // desktop and the shadow go down first, then the flyout again.
        if let Some((sw, _, px)) = ui.sheet.as_mut().and_then(|s| s.take_shadow()) {
            unsafe { p.rt.SetTransform(&Matrix3x2::identity()) };
            desktop.draw(p, dw, dh, dark);
            if let Some(b) = picture(p.rt, sw as u32, px.as_flattened()) {
                unsafe { p.rt.DrawBitmap(&b, None, 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None) };
            }
            unsafe { p.rt.SetTransform(&place) };
            ui.render(p, &t, Instant::now());
        }
        unsafe { p.rt.SetTransform(&Matrix3x2::identity()) };
    })
}

/// A sheet of glass over what is drawn so far, with room for its shadow around a w x h flyout.
fn sheet_of(rt: &ID2D1RenderTarget, w: f32, h: f32) -> Option<Sheet> {
    let (rw, px) = read(rt).ok()?;
    let m = Sheet::around(scale()) * 2;
    let (w, h) = ((w * scale()).round() as usize + m as usize, (h * scale()).round() as usize + m as usize);
    let rows = px.as_chunks::<4>().0.chunks_exact(rw as usize).take(h);
    Sheet::from(w, h, rows.flat_map(|r| &r[..w]).copied().collect())
}

/// A bitmap of BGRA pixels `w` wide, at the target's own scale.
fn picture(rt: &ID2D1RenderTarget, w: u32, px: &[u8]) -> Option<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0 * scale(),
        dpiY: 96.0 * scale(),
    };
    let size = D2D_SIZE_U { width: w, height: px.len() as u32 / 4 / w };
    unsafe { rt.CreateBitmap(size, Some(px.as_ptr() as *const _), w * 4, &props) }.ok()
}

/// One widget state: what's playing, the last playlist, signed out, the button under the pointer,
/// dragged, and the song's name shown.
/// What plays, the last playlist, signed out, under the pointer, pressed, dragging, with text.
type WidgetState<'a> = (Playing, Option<&'a crate::store::LastPlayed>, bool, Option<band::Hit>, bool, bool, bool);

/// The widget in each state, side by side on a strip of taskbar.
fn widgets(g: &Gfx, dir: &Path, light: bool) -> Result<()> {
    let cell = band::width(band::Mode::Song, true) + 16.0;
    const N: usize = 13;
    let h = 48.0;
    let bar = if light { Rgb(0xF3F3F3) } else { Rgb(0x202020) };
    let path = dir.join(format!("widget-{}.png", if light { "light" } else { "dark" }));
    let img = cover(0x3B4A7A, 0xE0A458);
    let last = crate::store::LastPlayed {
        uri: "spotify:playlist:sample".into(),
        name: "Late drive".into(),
        img: "sample".into(),
        track: String::new(),
    };
    let liked = crate::store::LastPlayed { uri: LIKED_URI.into(), name: "Liked Songs".into(), ..Default::default() };
    save(g, cell * N as f32, h, &path, |p| {
        p.fill(gfx::rect(0.0, 0.0, cell * N as f32, h), 0.0, bar, 1.0);
        let bmp = gfx::bitmap(p.rt, img.size, &img.px);
        let states: [WidgetState; N] = [
            (playing(false), None, false, None, false, false, true),
            (Playing { name: "Somebody Else Entirely".into(), artists: "The Long Name Orchestra".into(), ..playing(true) }, None, false, None, false, false, true),
            (playing(false), None, false, Some(band::Hit::Toggle), false, false, true),
            (playing(false), None, false, Some(band::Hit::Toggle), true, false, true),
            (playing(false), None, false, Some(band::Hit::Open), true, false, true),
            (playing(false), None, false, None, false, true, true),
            (Playing::default(), Some(&last), false, None, false, false, true),
            (Playing::default(), Some(&last), false, Some(band::Hit::Resume), false, false, true),
            (Playing::default(), None, false, None, false, false, true),
            (Playing::default(), Some(&last), true, None, false, false, true),
            (playing(false), None, false, None, false, false, false),
            (Playing::default(), Some(&last), false, None, false, false, false),
            (Playing::default(), Some(&liked), false, None, false, false, true),
        ];
        for (i, (now, last, signed_out, hover, pressed, dragging, text)) in states.iter().enumerate() {
            let style = band::Style { light, accent: gfx::ACCENTS[0].0, text: *text };
            let shown = band::shown(now, *last, *signed_out);
            let look = band::Look { style, mode: shown.mode, liked: shown.liked, hover: *hover, pressed: hover.filter(|_| *pressed), dragging: *dragging };
            let w = band::width(shown.mode, *text);
            unsafe { p.rt.SetTransform(&Matrix3x2::translation(8.0 + i as f32 * cell, 0.0)) };
            band::paint(p, &look, now, bmp.as_ref().filter(|_| !shown.liked), &shown.title, &shown.sub, w, h);
        }
        unsafe { p.rt.SetTransform(&Matrix3x2::identity()) };
    })
}

/// The search open in a big library: 50 playlists of 400 songs, a third of them with accents.
fn big_library(ui: &mut Ui) {
    let song = |j: usize| {
        let (name, artists, ms) = SONGS[j % SONGS.len()];
        let name = if j.is_multiple_of(3) { format!("{name} \u{e9}t\u{e9} {j}") } else { format!("{name} {j}") };
        Track { name, artists: artists.into(), uri: format!("spotify:track:b{j}"), ms, ..Default::default() }
    };
    let list = |i: usize| Playlist { id: format!("b{i}"), uri: format!("spotify:playlist:b{i}"), name: format!("List {i}"), own: true, count: 400, ..Default::default() };
    ui.playlists = Some((0..50).map(list).collect());
    ui.tracks = (0..50).map(|i| (format!("b{i}"), Tracks { items: (i * 400..(i + 1) * 400).map(song).collect(), readable: true, ..Default::default() })).collect();
    ui.search.all = true;
    searching(ui, "neon", 10);
}

/// `--preview bench`: the time to look through a big library's 20,000 songs, and to draw one
/// flyout frame (list and player), as the panel draws it, averaged over many.
fn bench(g: &Gfx) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let (pw, ph) = ((crate::panel::WIDTH * scale()) as u32, (crate::panel::HEIGHT * scale()) as u32);
        let bmp = wic.CreateBitmap(pw, ph, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * scale(),
            dpiY: 96.0 * scale(),
            ..Default::default()
        };
        let rt = g.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let t = Theme::new(true, 0);
        for (name, view) in [("playlists", View::Main), ("songs", View::Playlist(1)), ("search", View::Search)] {
            let mut ui = sample_ui();
            ui.now = playing(false);
            ui.view = view;
            if view == View::Search {
                big_library(&mut ui);
                let t0 = Instant::now();
                for _ in 0..20 {
                    ui.look();
                }
                println!("bench look: {:.1} ms, {} songs found", t0.elapsed().as_secs_f64() * 1000.0 / 20.0, ui.search.own.len());
            }
            // AUX_LOOK=cover,glass turns on those choices.
            let look = std::env::var("AUX_LOOK").unwrap_or_default();
            ui.flags.cover_colour = look.contains("cover");
            ui.flags.glass = look.contains("glass");
            if ui.flags.glass {
                let m = Sheet::around(scale()) as usize * 2;
                let (w, h) = (pw as usize + m, ph as usize + m);
                let noise = (0..w * h).map(|i| ((i as u32).wrapping_mul(0x9E37_79B1) >> 8).to_le_bytes()).collect();
                ui.sheet = Sheet::from(w, h, noise);
                let t0 = Instant::now();
                rt.BeginDraw();
                if let Ok(p) = Paint::new(&rt, g) {
                    ui.render(&p, &t, Instant::now());
                }
                rt.EndDraw(None, None)?;
                println!("bench {name}: {:.1} ms for the first frame, which makes the glass", t0.elapsed().as_secs_f64() * 1000.0);
            }
            let frames = 200;
            let mut parts = [0f64; 2];
            for i in 0..frames + 10 {
                ui.hover = Some(Act::Playlist(i % 8));
                let t0 = Instant::now();
                rt.BeginDraw();
                rt.Clear(Some(&t.bg.f(1.0)));
                if let Ok(p) = Paint::new(&rt, g) {
                    ui.render(&p, &t, Instant::now());
                }
                let t1 = Instant::now();
                rt.EndDraw(None, None)?;
                if i >= 10 {
                    parts[0] += (t1 - t0).as_secs_f64();
                    parts[1] += t1.elapsed().as_secs_f64();
                }
            }
            let ms = |s: f64| s * 1000.0 / frames as f64;
            println!("bench {name}: {:.2} ms a frame ({:.2} ms building, {:.2} ms rasterising)", ms(parts[0] + parts[1]), ms(parts[0]), ms(parts[1]));
        }
    }
    Ok(())
}

pub fn run(dir: Option<&String>) {
    if dir.is_some_and(|d| d == "bench") {
        if let Ok(g) = Gfx::new() {
            if let Err(e) = bench(&g) {
                eprintln!("bench: {e}");
            }
        }
        return;
    }
    let dir = dir.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"..\.tmp\preview"));
    let _ = std::fs::create_dir_all(&dir);
    let Ok(g) = Gfx::new() else {
        eprintln!("preview: no Direct2D");
        return;
    };
    let mut results = Vec::new();
    for dark in [true, false] {
        results.push(flyout(&g, &dir, "playing", dark, |ui| ui.now = playing(false)));
        // A song Spotify went on to after the playlist, which can be added to it.
        results.push(flyout(&g, &dir, "add", dark, |ui| {
            ui.now = Playing { name: "Somebody Else Entirely".into(), artists: "The Long Name Orchestra".into(), uri: "spotify:track:x".into(), ..playing(false) };
            ui.keyboard = !dark;
            ui.focus = Some(Act::AddSong);
        }));
        results.push(flyout(&g, &dir, "songs", dark, |ui| {
            ui.now = playing(false);
            ui.view = View::Playlist(1);
            ui.hover = Some(if dark { Act::Track(4) } else { Act::PlayAll });
        }));
        results.push(flyout(&g, &dir, "settings", dark, |ui| {
            ui.view = View::Settings;
            ui.flags.keys = false;
        }));
        results.push(flyout(&g, &dir, "signedout", dark, |ui| {
            ui.status = Status::SignedOut;
            ui.remembered = false;
            ui.playlists = None;
        }));
        results.push(widgets(&g, &dir, !dark));
        // The hardest desktops to read the glass over.
        let (against, text) = if dark { (0xFFFFFF, true) } else { (0, false) };
        for (name, desktop) in [("glass-plain", Desktop::Plain(against)), ("glass-text", Desktop::Text(text)), ("glass-yellow", Desktop::Plain(0xFFE000))] {
            results.push(flyout_over(&g, &dir, name, dark, desktop, |ui| {
                ui.now = playing(false);
                ui.flags.glass = true;
                ui.frosted = false;
            }));
        }
        for (name, desktop) in [("glass-search-plain", Desktop::Plain(against)), ("glass-search-text", Desktop::Text(text))] {
            results.push(flyout_over(&g, &dir, name, dark, desktop, |ui| {
                ui.flags.glass = true;
                searching(ui, "", 0);
                ui.search.caret = false;
            }));
        }
        // Every other screen in glass.
        let states: [State; 12] = [
            ("pressed", |ui| {
                (ui.glow, ui.touched) = (1.0, (150.0, 218.0));
                ui.hover = Some(Act::Playlist(4));
                ui.pressed = ui.hover;
                ui.toast = Some("Added to Late drive".into());
            }),
            ("frosted", |ui| ui.frosted = true),
            ("scrolled", |ui| {
                ui.scroll = 65.0;
                ui.vol_open = true;
            }),
            ("focus", |ui| {
                ui.keyboard = true;
                ui.focus = Some(Act::Playlist(1));
            }),
            ("offline", |ui| ui.status = Status::Failed),
            ("nothing", |ui| ui.now = Playing::default()),
            ("empty", |ui| ui.playlists = Some(Vec::new())),
            ("connecting", |ui| {
                ui.status = Status::Connecting;
                ui.now = Playing::default();
                ui.playlists = None;
            }),
            ("signedout", |ui| {
                ui.status = Status::SignedOut;
                ui.remembered = false;
                ui.playlists = None;
            }),
            ("waiting", |ui| {
                ui.status = Status::Waiting;
                ui.remembered = false;
                ui.playlists = None;
            }),
            ("failed", |ui| {
                ui.status = Status::Failed;
                ui.remembered = false;
                ui.playlists = None;
                ui.status_msg = "Spotify Premium is needed to play.".into();
            }),
            ("allow-liked", |ui| {
                ui.view = View::Playlist(0);
                ui.tracks.insert("liked".into(), crate::panel::Tracks { ask: true, ..Default::default() });
                ui.allowing = true;
            }),
        ];
        for (name, setup) in SEARCHES.into_iter().chain(SHORTCUTS) {
            results.push(flyout(&g, &dir, name, dark, |ui| {
                ui.now = playing(false);
                setup(ui);
            }));
        }
        for (name, setup) in states.into_iter().chain(SEARCHES).chain(SHORTCUTS) {
            results.push(flyout(&g, &dir, &format!("glass-{name}"), dark, |ui| {
                ui.now = playing(false);
                ui.flags.glass = true;
                ui.frosted = false;
                setup(ui);
            }));
        }
        // The cover's colour and the glass, apart and together, over blue, red and grey covers.
        for (name, cover_colour, glass, song) in [("cover", true, false, 0), ("glass", false, true, 0), ("both", true, true, 0), ("both-red", true, true, 3), ("both-grey", true, true, 4)] {
            let on = move |ui: &mut Ui| {
                ui.now = Playing { img: format!("sample:list{song}"), ..playing(false) };
                ui.flags.cover_colour = cover_colour;
                ui.flags.glass = glass;
                ui.frosted = false;
            };
            results.push(flyout(&g, &dir, name, dark, on));
            if song == 0 {
                results.push(flyout(&g, &dir, &format!("{name}-songs"), dark, |ui| {
                    on(ui);
                    ui.view = View::Playlist(1);
                    ui.vol_open = true;
                }));
                results.push(flyout(&g, &dir, &format!("{name}-settings"), dark, |ui| {
                    on(ui);
                    ui.view = View::Settings;
                }));
                results.push(flyout(&g, &dir, &format!("{name}-shortcuts"), dark, |ui| {
                    on(ui);
                    some_shortcuts(ui, true);
                }));
            }
        }
    }
    results.push(flyout(&g, &dir, "nothing", true, |_| {}));
    // Names as awkward as a library's can be, and lists with nothing to show.
    let hard = |ui: &mut Ui| {
        let names = ["Donaudampfschifffahrtsgesellschaftskapitänsmütze", "🎧 Été à Málaga 🌊", "שירים לנסיעה ארוכה בלילה", "أغاني المساء", "夜のドライブ 2026"];
        for (p, n) in ui.playlists.iter_mut().flatten().zip(names) {
            p.name = n.into();
            p.count = 10_000;
        }
        for (t, n) in ui.tracks.values_mut().flat_map(|t| t.items.iter_mut()).zip(names) {
            t.name = n.into();
            t.artists = names.join(", ");
            t.ms = 36_754_000;
        }
        ui.now = Playing { name: names[0].into(), artists: names.join(", "), uri: "spotify:track:x".into(), dur_ms: 36_754_000.0, ..playing(false) };
    };
    results.push(flyout(&g, &dir, "hard", true, hard));
    results.push(flyout(&g, &dir, "hard-songs", false, |ui| {
        hard(ui);
        ui.view = View::Playlist(1);
    }));
    results.push(flyout(&g, &dir, "empty", true, |ui| ui.playlists = Some(Vec::new())));
    results.push(flyout(&g, &dir, "unreadable", false, |ui| {
        ui.view = View::Playlist(2);
        let songs = crate::panel::Tracks { items: Vec::new(), readable: false, loading: false, ..Default::default() };
        let id = ui.playlists.as_ref().map(|l| l[2].id.clone()).unwrap_or_default();
        ui.tracks.insert(id, songs);
    }));
    for dark in [false, true] {
        results.push(flyout(&g, &dir, "allow-liked", dark, |ui| {
            ui.view = View::Playlist(0);
            ui.now = playing(false);
            ui.tracks.insert("liked".into(), crate::panel::Tracks { ask: true, ..Default::default() });
            ui.allowing = dark;
        }));
    }
    results.push(flyout(&g, &dir, "empty-liked", false, |ui| {
        ui.view = View::Playlist(0);
        ui.tracks.insert("liked".into(), crate::panel::Tracks { readable: true, ..Default::default() });
    }));
    results.push(flyout(&g, &dir, "accent-teal", false, |ui| {
        ui.flags.accent = 2;
        ui.now = playing(false);
        ui.now.repeat = 1;
    }));
    results.push(flyout(&g, &dir, "paused-hover", true, |ui| {
        ui.now = playing(true);
        ui.now.repeat = 2;
        ui.hover = Some(Act::Playlist(2));
        ui.toast = Some("Spotify couldn\u{2019}t skip to the next song.".into());
    }));
    results.push(flyout(&g, &dir, "pressed", true, |ui| {
        ui.now = playing(false);
        ui.hover = Some(Act::Toggle);
        ui.pressed = ui.hover;
    }));
    results.push(flyout(&g, &dir, "pressed-row", false, |ui| {
        ui.now = playing(false);
        ui.hover = Some(Act::Playlist(2));
        ui.pressed = ui.hover;
    }));
    results.push(flyout(&g, &dir, "volume", false, |ui| {
        ui.now = playing(false);
        ui.vol_open = true;
        ui.hover = Some(Act::Volume);
    }));
    // The keyboard focus ring on a list row, the round play button and a settings choice; the
    // version as the installed copy shows it (it checks for updates).
    results.push(flyout(&g, &dir, "focus-row", true, |ui| {
        ui.now = playing(false);
        ui.keyboard = true;
        ui.focus = Some(Act::Playlist(1));
    }));
    results.push(flyout(&g, &dir, "focus-play", false, |ui| {
        ui.now = playing(false);
        ui.keyboard = true;
        ui.focus = Some(Act::Toggle);
    }));
    results.push(flyout(&g, &dir, "focus-settings", true, |ui| {
        ui.view = View::Settings;
        ui.keyboard = true;
        ui.focus = Some(Act::Theme(2));
        ui.updates = crate::panel::Updates::Idle;
        ui.hover = Some(Act::CheckUpdates);
    }));
    results.push(flyout(&g, &dir, "connecting", true, |ui| {
        ui.status = Status::Connecting;
        ui.playlists = None;
    }));
    results.push(flyout(&g, &dir, "offline", true, |ui| {
        ui.status = Status::Failed;
        ui.now = playing(true);
    }));
    results.push(flyout(&g, &dir, "no-premium", true, |ui| {
        ui.status = Status::Failed;
        ui.status_msg = "Spotify Premium is needed to play.".into();
    }));
    results.push(flyout(&g, &dir, "waiting", true, |ui| {
        ui.status = Status::Waiting;
        ui.remembered = false;
        ui.playlists = None;
    }));
    results.push(flyout(&g, &dir, "failed", true, |ui| {
        ui.status = Status::Failed;
        ui.remembered = false;
        ui.playlists = None;
        ui.status_msg = "The Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft, then try again.".into();
    }));
    let failed = results.iter().filter(|r| r.is_err()).count();
    for e in results.iter().filter_map(|r| r.as_ref().err()) {
        eprintln!("preview: {e}");
    }
    println!("preview: {} images in {}, {failed} failed", results.len() - failed, dir.display());
}
