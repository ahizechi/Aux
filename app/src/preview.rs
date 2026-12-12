//! Debug builds only: `auxplayer.exe --preview [folder]` draws the flyout and the taskbar widget in
//! each of their states, from invented sample data, to PNG files, then exits. It starts no player,
//! adds no tray icon and touches no stored settings, so it can run beside a running copy. Used to
//! compare the build with the approved design.

use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_numerics::Matrix3x2;

use crate::band;
use crate::gfx::{self, Gfx, Paint, Rgb, Theme};
use crate::panel::{Flags, Img, Playing, Playlist, Status, Track, Tracks, Ui, View, Act};

const SCALE: f32 = 1.5;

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

fn sample_ui() -> Ui {
    let mut ui = Ui::new(0.6, Flags { startup: true, keys: true, theme: 0, accent: 0, band_text: true }, true);
    ui.status = Status::Ready;
    ui.scale = SCALE;
    ui.viewport = crate::panel::HEIGHT;
    let lists = LISTS
        .iter()
        .enumerate()
        .map(|(i, &(name, count, c1, c2))| {
            let img = format!("sample:list{i}");
            ui.images.insert(img.clone(), cover(c1, c2));
            Playlist { id: format!("p{i}"), uri: format!("spotify:playlist:p{i}"), name: name.into(), own: true, count, img }
        })
        .collect();
    ui.playlists = Some(lists);
    ui.plan = String::new();
    if let Some(l) = ui.playlists.as_mut().and_then(|l| l.get_mut(5)) {
        l.img = String::new();
    }
    let items = SONGS
        .iter()
        .enumerate()
        .map(|(j, &(name, artists, ms))| Track { name: name.into(), artists: artists.into(), uri: format!("spotify:track:t{j}"), ms })
        .collect();
    ui.tracks.insert("p0".into(), Tracks { items, readable: true, loading: false, msg: None });
    ui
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
        img: "sample:list0".into(),
    }
}

/// Draws into a w × h (layout units) image and saves it as a PNG.
fn save(g: &Gfx, w: f32, h: f32, path: &Path, draw: impl FnOnce(&Paint)) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let (pw, ph) = ((w * SCALE).round() as u32, (h * SCALE).round() as u32);
        let bmp = wic.CreateBitmap(pw, ph, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * SCALE,
            dpiY: 96.0 * SCALE,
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
    let mut ui = sample_ui();
    setup(&mut ui);
    let t = Theme::new(dark, ui.flags.accent);
    let h = crate::panel::HEIGHT;
    ui.viewport = h;
    let path = dir.join(format!("flyout-{name}-{}.png", if dark { "dark" } else { "light" }));
    save(g, crate::panel::WIDTH, h, &path, |p| {
        p.fill(gfx::rect(0.0, 0.0, crate::panel::WIDTH, h), 0.0, t.bg, 1.0);
        ui.render(p, &t, Instant::now());
    })
}

/// One widget state: what's playing, the last playlist, signed out, the button under the pointer,
/// dragged, and the song's name shown.
type WidgetState<'a> = (Playing, Option<&'a crate::store::LastPlayed>, bool, Option<band::Hit>, bool, bool);

/// The widget in each state, side by side on a strip of taskbar.
fn widgets(g: &Gfx, dir: &Path, light: bool) -> Result<()> {
    let cell = band::width(band::Mode::Song, true) + 16.0;
    const N: usize = 10;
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
    save(g, cell * N as f32, h, &path, |p| {
        p.fill(gfx::rect(0.0, 0.0, cell * N as f32, h), 0.0, bar, 1.0);
        let bmp = gfx::bitmap(p.rt, img.size, &img.px);
        let states: [WidgetState; N] = [
            (playing(false), None, false, None, false, true),
            (Playing { name: "Somebody Else Entirely".into(), artists: "The Long Name Orchestra".into(), ..playing(true) }, None, false, None, false, true),
            (playing(false), None, false, Some(band::Hit::Toggle), false, true),
            (playing(false), None, false, None, true, true),
            (Playing::default(), Some(&last), false, None, false, true),
            (Playing::default(), Some(&last), false, Some(band::Hit::Resume), false, true),
            (Playing::default(), None, false, None, false, true),
            (Playing::default(), Some(&last), true, None, false, true),
            (playing(false), None, false, None, false, false),
            (Playing::default(), Some(&last), false, None, false, false),
        ];
        for (i, (now, last, signed_out, hover, dragging, text)) in states.iter().enumerate() {
            let style = band::Style { light, accent: gfx::ACCENTS[0].0, text: *text };
            let shown = band::shown(now, *last, *signed_out);
            let look = band::Look { style, mode: shown.mode, hover: *hover, dragging: *dragging };
            let w = band::width(shown.mode, *text);
            unsafe { p.rt.SetTransform(&Matrix3x2::translation(8.0 + i as f32 * cell, 0.0)) };
            band::paint(p, &look, now, bmp.as_ref(), &shown.title, &shown.sub, w, h);
        }
        unsafe { p.rt.SetTransform(&Matrix3x2::identity()) };
    })
}

/// `--preview bench`: the time to draw one flyout frame (playlists and player), as the panel
/// draws it, averaged over many frames.
fn bench(g: &Gfx) -> Result<()> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let (pw, ph) = ((crate::panel::WIDTH * SCALE) as u32, (crate::panel::HEIGHT * SCALE) as u32);
        let bmp = wic.CreateBitmap(pw, ph, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * SCALE,
            dpiY: 96.0 * SCALE,
            ..Default::default()
        };
        let rt = g.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let t = Theme::new(true, 0);
        for (name, view) in [("playlists", View::Main), ("songs", View::Playlist(0))] {
            let mut ui = sample_ui();
            ui.now = playing(false);
            ui.view = view;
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
        results.push(flyout(&g, &dir, "songs", dark, |ui| {
            ui.now = playing(false);
            ui.view = View::Playlist(0);
            ui.hover = Some(Act::Track(4));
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
    }
    results.push(flyout(&g, &dir, "nothing", true, |_| {}));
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
        ui.status_msg = "Spotify Premium is needed to play here.".into();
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
        ui.status_msg = "The Microsoft Edge WebView2 Runtime is missing. Install it from Microsoft, then start the app again.".into();
    }));
    let failed = results.iter().filter(|r| r.is_err()).count();
    for e in results.iter().filter_map(|r| r.as_ref().err()) {
        eprintln!("preview: {e}");
    }
    println!("preview: {} images in {}, {failed} failed", results.len() - failed, dir.display());
}
