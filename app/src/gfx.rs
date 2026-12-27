//! Direct2D + DirectWrite drawing helpers, the Geist font and the theme palette (shared look with
//! Glide and AccountSwitcher).

use std::ops::Range;

use windows::core::{w, Interface, BOOL, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows_numerics::{Matrix3x2, Vector2};

pub static GEIST: &[u8] = include_bytes!("../assets/Geist-Variable.woff2");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub u32);

impl Rgb {
    pub fn f(self, a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: ((self.0 >> 16) & 0xFF) as f32 / 255.0,
            g: ((self.0 >> 8) & 0xFF) as f32 / 255.0,
            b: (self.0 & 0xFF) as f32 / 255.0,
            a,
        }
    }

    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let ch = |s: u32| -> (f32, f32, f32) { (((s >> 16) & 0xFF) as f32, ((s >> 8) & 0xFF) as f32, (s & 0xFF) as f32) };
        let (a, b) = (ch(self.0), ch(other.0));
        let m = |x: f32, y: f32| (x + (y - x) * t).round().clamp(0.0, 255.0) as u32;
        Rgb((m(a.0, b.0) << 16) | (m(a.1, b.1) << 8) | m(a.2, b.2))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub bg: Rgb,
    /// Recessed surfaces: progress tracks and empty cover art.
    pub track: Rgb,
    pub line: Rgb,
    pub edge: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub faint: Rgb,
    pub accent: Rgb,
    /// The accent as text, readable at 4.5:1 on the background.
    pub accent_text: Rgb,
    /// The bar at the foot of the flyout: the docked player, and Settings' version and Quit.
    pub dock: Rgb,
    /// Status dot: connecting.
    pub warn: Rgb,
    /// Status dot: offline.
    pub bad: Rgb,
    /// How solid `track`, `line` and `edge` are drawn: see-through on glass.
    pub solid: f32,
}

/// The accent colours Settings offers: each as drawn, and the darker shade used for accent text on
/// the light background so it stays readable. The first (violet) is the approved design's.
pub const ACCENTS: [(Rgb, Rgb); 6] = [
    (Rgb(0xC27BE0), Rgb(0x8A3FB0)),
    (Rgb(0x5B9DF5), Rgb(0x1F63C6)),
    (Rgb(0x2DC6B4), Rgb(0x0B7C70)),
    (Rgb(0x5CCB6E), Rgb(0x1E7F33)),
    (Rgb(0xF59E42), Rgb(0xB35A08)),
    (Rgb(0xF27BAA), Rgb(0xB8336A)),
];

impl Theme {
    /// The dark or light theme with accent `accent` (an index into `ACCENTS`).
    pub fn new(dark: bool, accent: usize) -> Theme {
        let (accent, accent_dark) = ACCENTS[accent.min(ACCENTS.len() - 1)];
        if dark {
            Theme {
                dark,
                bg: Rgb(0x111113),
                track: Rgb(0x27272A),
                line: Rgb(0x222225),
                edge: Rgb(0x2A2A2E),
                text: Rgb(0xFAFAFA),
                muted: Rgb(0xA1A1AA),
                faint: Rgb(0x82828C),
                accent,
                accent_text: accent,
                dock: Rgb(0x18181B),
                warn: Rgb(0xF2C14E),
                bad: Rgb(0xFF8A80),
                solid: 1.0,
            }
        } else {
            Theme {
                dark,
                bg: Rgb(0xFAFAFA),
                track: Rgb(0xE4E4E7),
                line: Rgb(0xEBEBEE),
                edge: Rgb(0xE2E2E6),
                text: Rgb(0x18181B),
                muted: Rgb(0x52525B),
                faint: Rgb(0x6B6B74),
                accent,
                accent_text: accent_dark,
                dock: Rgb(0xF0F0F2),
                warn: Rgb(0xB7791F),
                bad: Rgb(0xC42B1C),
                solid: 1.0,
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font {
    Title,
    Body,
    BodyMedium,
    Small,
    Label,
    /// 13/600: the flyout's header titles.
    Strong,
    /// 11: the taskbar widget's artist line and the dock's time.
    Tiny,
}

impl Font {
    fn spec(self) -> (f32, DWRITE_FONT_WEIGHT) {
        match self {
            Font::Title => (15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Font::Body => (13.0, DWRITE_FONT_WEIGHT_NORMAL),
            Font::BodyMedium => (13.0, DWRITE_FONT_WEIGHT_MEDIUM),
            Font::Small => (12.0, DWRITE_FONT_WEIGHT_NORMAL),
            Font::Label => (12.0, DWRITE_FONT_WEIGHT_MEDIUM),
            Font::Strong => (13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Font::Tiny => (11.0, DWRITE_FONT_WEIGHT_NORMAL),
        }
    }
    /// In declaration order: a font's index here is its format's index.
    const ALL: [Font; 7] = [Font::Title, Font::Body, Font::BodyMedium, Font::Small, Font::Label, Font::Strong, Font::Tiny];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Prev,
    Next,
    Play,
    Pause,
    Shuffle,
    Repeat,
    Volume,
    Mute,
    Note,
    Sliders,
    Back,
    Power,
    Plus,
    /// Repeat, with a 1: repeat the song.
    RepeatOne,
    /// The "playing" bars beside a playlist.
    Bars,
    /// Liked Songs, which has no cover of its own.
    Heart,
    Search,
    /// Empties the search box.
    Clear,
    /// A drawing pin, for a playlist to pin; filled once it is.
    Pin,
    Pinned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Gfx {
    pub d2d: ID2D1Factory,
    pub dw: IDWriteFactory,
    collection: Option<IDWriteFontCollection>,
    family: HSTRING,
    formats: Vec<IDWriteTextFormat>,
    tnum: IDWriteTypography,
    round: ID2D1StrokeStyle,
    ellipsis: Option<IDWriteInlineObject>,
}

impl Gfx {
    pub fn new() -> windows::core::Result<Gfx> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let collection = load_geist(&dw);
            let family = if collection.is_some() { HSTRING::from("Geist") } else { HSTRING::from("Segoe UI Variable Text") };
            let tnum = dw.CreateTypography()?;
            tnum.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;
            let mut g = Gfx { d2d, dw, collection, family, formats: Vec::new(), tnum, round, ellipsis: None };
            for f in Font::ALL {
                let tf = g.make_format(f)?;
                g.formats.push(tf);
            }
            g.ellipsis = g.dw.CreateEllipsisTrimmingSign(&g.formats[0]).ok();
            Ok(g)
        }
    }

    fn make_format(&self, f: Font) -> windows::core::Result<IDWriteTextFormat> {
        let (size, weight) = f.spec();
        unsafe {
            let tf = self.dw.CreateTextFormat(&self.family, self.collection.as_ref(), weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            tf.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            Ok(tf)
        }
    }

    pub fn format(&self, f: Font) -> &IDWriteTextFormat {
        &self.formats[f as usize]
    }

    pub fn target(&self, hwnd: HWND, w: u32, h: u32, dpi: f32) -> windows::core::Result<ID2D1HwndRenderTarget> {
        unsafe {
            // Software rendering: the panel is small, and it avoids holding a GPU device (tens of MB).
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width: w, height: h },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = self.d2d.CreateHwndRenderTarget(&props, &hp)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(rt)
        }
    }

    /// Lays out `text` in a `w` x `h` box. With `one_line`, it never wraps and ends in an
    /// ellipsis when it doesn't fit.
    fn layout(&self, text: &str, font: Font, w: f32, h: f32, one_line: bool) -> Option<IDWriteTextLayout> {
        self.layout_units(&text.encode_utf16().collect::<Vec<u16>>(), font, w, h, one_line)
    }

    fn layout_units(&self, wide: &[u16], font: Font, w: f32, h: f32, one_line: bool) -> Option<IDWriteTextLayout> {
        unsafe {
            let layout = self.dw.CreateTextLayout(wide, self.format(font), w.max(1.0), h.max(1.0)).ok()?;
            let _ = layout.SetTypography(&self.tnum, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 });
            if one_line {
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                let _ = layout.SetTrimming(&trim, self.ellipsis.as_ref());
            }
            Some(layout)
        }
    }

    /// Text being edited, on one line `h` tall however long it is.
    pub fn line(&self, units: &[u16], font: Font, h: f32) -> Option<Line> {
        let layout = self.layout_units(units, font, 100_000.0, h, false)?;
        unsafe { layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER) }.ok()?;
        Some(Line(layout))
    }

    /// Width and height of `text` wrapped to `width` in this font.
    pub fn measure(&self, text: &str, font: Font, width: f32) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.layout(text, font, width, 10_000.0, false) {
            Some(l) if unsafe { l.GetMetrics(&mut m) }.is_ok() => (m.widthIncludingTrailingWhitespace, m.height),
            _ => (0.0, 0.0),
        }
    }
}

/// A laid-out line of text being edited. Places in it are UTF-16 units, and distances are from its
/// left end.
pub struct Line(IDWriteTextLayout);

impl Line {
    /// Where the caret goes before the character at `at`, and the characters drawn as one there.
    fn place(&self, at: usize) -> (f32, Range<usize>) {
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.0.HitTestTextPosition(at as u32, false, &mut x, &mut y, &mut m) };
        let start = m.textPosition as usize;
        (x, start..start + m.length as usize)
    }

    pub fn x(&self, at: usize) -> f32 {
        self.place(at).0
    }

    /// The place before or after `at`, passing accents and joined emoji in one step.
    pub fn step(&self, at: usize, back: bool) -> usize {
        if back {
            at.checked_sub(1).map_or(0, |i| self.place(i).1.start)
        } else {
            self.place(at).1.end.max(at)
        }
    }

    /// The place nearest to `x`.
    pub fn at(&self, x: f32) -> usize {
        let (mut after, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.0.HitTestPoint(x, 0.0, &mut after, &mut inside, &mut m) };
        (m.textPosition + if after.as_bool() { m.length } else { 0 }) as usize
    }

    /// The stretches a selection covers, as (left, width): several where writing directions mix.
    pub fn spans(&self, of: Range<usize>) -> Vec<(f32, f32)> {
        let mut found = [DWRITE_HIT_TEST_METRICS::default(); 16];
        let mut n = 0;
        let ok = unsafe { self.0.HitTestTextRange(of.start as u32, of.len() as u32, 0.0, 0.0, Some(&mut found), &mut n) }.is_ok();
        found.iter().take(if ok { n as usize } else { 0 }).map(|m| (m.left, m.width)).collect()
    }
}

/// Points along part of a circle, from `a` to `b` degrees (0 to the right, 90 down).
fn arc(x: f32, y: f32, r: f32, a: f32, b: f32) -> Vec<(f32, f32)> {
    let steps = ((b - a).abs() / 15.0).ceil() as usize;
    (0..=steps)
        .map(|s| {
            let t = (a + (b - a) * s as f32 / steps as f32).to_radians();
            (x + r * t.cos(), y + r * t.sin())
        })
        .collect()
}

/// Points along a cubic Bézier curve.
fn curve(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> Vec<(f32, f32)> {
    let steps = 8;
    (0..=steps)
        .map(|s| {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            (a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1)
        })
        .collect()
}

/// Unpacks the embedded Geist WOFF2 and builds a private font collection from it.
fn load_geist(dw: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    unsafe {
        let f5: IDWriteFactory5 = dw.cast().ok()?;
        let stream = f5.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, GEIST.as_ptr() as *const _, GEIST.len() as u32).ok()?;
        let size = stream.GetFileSize().ok()?;
        let mut frag = std::ptr::null_mut();
        let mut ctx = std::ptr::null_mut();
        stream.ReadFileFragment(&mut frag, 0, size, &mut ctx).ok()?;
        let data = std::slice::from_raw_parts(frag as *const u8, size as usize).to_vec();
        stream.ReleaseFileFragment(ctx);
        let loader = f5.CreateInMemoryFontFileLoader().ok()?;
        f5.RegisterFontFileLoader(&loader).ok()?;
        let file = loader.CreateInMemoryFontFileReference(&f5, data.as_ptr() as *const _, data.len() as u32, None).ok()?;
        let builder = f5.CreateFontSetBuilder().ok()?;
        builder.AddFontFile(&file).ok()?;
        let set = builder.CreateFontSet().ok()?;
        let coll = f5.CreateFontCollectionFromFontSet(&set).ok()?;
        coll.cast().ok()
    }
}

/// Small drawing context passed around while painting one frame.
pub struct Paint<'a> {
    pub rt: &'a ID2D1RenderTarget,
    pub g: &'a Gfx,
    brush: ID2D1SolidColorBrush,
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

impl<'a> Paint<'a> {
    pub fn new(rt: &'a ID2D1RenderTarget, g: &'a Gfx) -> windows::core::Result<Paint<'a>> {
        let brush = unsafe { rt.CreateSolidColorBrush(&Rgb(0).f(1.0), None)? };
        Ok(Paint { rt, g, brush })
    }

    fn color(&self, c: Rgb, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c.f(a)) };
        &self.brush
    }

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, c: Rgb, a: f32) {
        unsafe {
            if radius > 0.0 {
                let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
                self.rt.FillRoundedRectangle(&rr, self.color(c, a));
            } else {
                self.rt.FillRectangle(&r, self.color(c, a));
            }
        }
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        unsafe {
            let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
            self.rt.FillEllipse(&e, self.color(c, a));
        }
    }

    /// Open polyline with round caps and joins (chevrons).
    pub fn polyline(&self, pts: &[(f32, f32)], c: Rgb, width: f32) {
        unsafe {
            let brush = self.color(c, 1.0);
            for w in pts.windows(2) {
                self.rt.DrawLine(Vector2 { X: w[0].0, Y: w[0].1 }, Vector2 { X: w[1].0, Y: w[1].1 }, brush, width, &self.g.round);
            }
        }
    }

    /// A circle's outline.
    pub fn ring(&self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32, width: f32) {
        unsafe {
            let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
            self.rt.DrawEllipse(&e, self.color(c, a), width, None);
        }
    }

    /// A rounded rectangle's outline, drawn inside `r`.
    pub fn outline(&self, r: D2D_RECT_F, radius: f32, c: Rgb, a: f32, width: f32) {
        let h = width / 2.0;
        let inner = D2D_RECT_F { left: r.left + h, top: r.top + h, right: r.right - h, bottom: r.bottom - h };
        unsafe {
            let rr = D2D1_ROUNDED_RECT { rect: inner, radiusX: (radius - h).max(0.0), radiusY: (radius - h).max(0.0) };
            self.rt.DrawRoundedRectangle(&rr, self.color(c, a), width, None);
        }
    }

    /// One of the app's line icons (24-unit drawings, as in the design), `size` units wide,
    /// centred on (cx, cy). Every icon has the same line weight, whatever its size.
    pub fn icon(&self, i: Icon, cx: f32, cy: f32, size: f32, c: Rgb) {
        let k = size / 24.0;
        let at = |x: f32, y: f32| (cx + (x - 12.0) * k, cy + (y - 12.0) * k);
        let pts = |v: &[(f32, f32)]| v.iter().map(|&(x, y)| at(x, y)).collect::<Vec<_>>();
        let stroke = 1.5;
        let line = |v: &[(f32, f32)], w: f32| self.polyline(&pts(v), c, w);
        let solid = |v: &[(f32, f32)]| self.shape(&pts(v), c, 2.4 * k);
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            let (l, t) = at(x, y);
            self.fill(rect(l, t, w * k, h * k), 1.2 * k, c, 1.0);
        };
        // On a 16-unit grid instead: a unit is a pixel at 16, and lines run through pixel centres.
        let crisp = |v: &[(f32, f32)]| {
            let k = size / 16.0;
            let v: Vec<_> = v.iter().map(|&(x, y)| (cx + (x - 8.0) * k, cy + (y - 8.0) * k)).collect();
            self.polyline(&v, c, stroke);
        };
        match i {
            Icon::Prev => {
                line(&[(5.5, 6.0), (5.5, 18.0)], stroke);
                solid(&[(18.5, 6.5), (18.5, 17.5), (10.0, 12.0)]);
            }
            Icon::Next => {
                line(&[(18.5, 6.0), (18.5, 18.0)], stroke);
                solid(&[(5.5, 6.5), (5.5, 17.5), (14.0, 12.0)]);
            }
            Icon::Play => solid(&[(8.0, 5.5), (8.0, 18.5), (18.5, 12.0)]),
            Icon::Pause => {
                bar(6.0, 4.0, 4.0, 16.0);
                bar(14.0, 4.0, 4.0, 16.0);
            }
            Icon::Shuffle => {
                crisp(&[&[(1.5, 4.5)][..], &curve((3.3, 4.5), (4.5, 4.5), (5.5, 5.0), (6.2, 6.0)), &curve((9.3, 10.0), (10.0, 11.0), (11.0, 11.5), (12.2, 11.5)), &[(14.5, 11.5)]].concat());
                crisp(&[&[(1.5, 11.5)][..], &curve((3.3, 11.5), (4.4, 11.5), (5.3, 11.1), (6.0, 10.3))].concat());
                crisp(&[&curve((9.5, 5.7), (10.2, 4.9), (11.1, 4.5), (12.2, 4.5))[..], &[(14.5, 4.5)]].concat());
                crisp(&[(12.5, 2.5), (14.5, 4.5), (12.5, 6.5)]);
                crisp(&[(12.5, 9.5), (14.5, 11.5), (12.5, 13.5)]);
            }
            Icon::Repeat | Icon::RepeatOne => {
                // The 1 takes the upper arrow's place: inside the loop it would be too small to read.
                let (end, low) = if i == Icon::RepeatOne {
                    crisp(&[(11.5, 3.5), (13.5, 2.5), (13.5, 7.0)]);
                    (8.5, 9.5)
                } else {
                    crisp(&[(11.5, 2.5), (13.5, 4.5), (11.5, 6.5)]);
                    (13.5, 8.5)
                };
                crisp(&[&[(2.5, 7.5)][..], &arc(4.5, 6.5, 2.0, 180.0, 270.0), &[(end, 4.5)]].concat());
                crisp(&[&[(13.5, low)][..], &arc(11.5, 9.5, 2.0, 0.0, 90.0), &[(2.5, 11.5)]].concat());
                crisp(&[(4.5, 9.5), (2.5, 11.5), (4.5, 13.5)]);
            }
            Icon::Volume | Icon::Mute => {
                crisp(&[(7.5, 3.5), (7.5, 12.5), (4.5, 10.5), (1.5, 10.5), (1.5, 5.5), (4.5, 5.5), (7.5, 3.5)]);
                if i == Icon::Volume {
                    crisp(&arc(8.05, 8.0, 2.8, -40.0, 40.0));
                    crisp(&arc(8.13, 8.0, 6.0, -42.0, 42.0));
                } else {
                    crisp(&[(10.5, 6.5), (13.5, 9.5)]);
                    crisp(&[(13.5, 6.5), (10.5, 9.5)]);
                }
            }
            Icon::Note => {
                let w = stroke;
                line(&[(9.0, 18.0), (9.0, 5.0), (21.0, 3.0), (21.0, 16.0)], w);
                let (x, y) = at(6.0, 18.0);
                self.ring(x, y, 3.0 * k, c, 1.0, w);
                let (x, y) = at(18.0, 16.0);
                self.ring(x, y, 3.0 * k, c, 1.0, w);
            }
            Icon::Sliders => {
                crisp(&[(1.5, 4.5), (7.5, 4.5)]);
                crisp(&[(11.5, 4.5), (14.5, 4.5)]);
                crisp(&[(1.5, 11.5), (4.5, 11.5)]);
                crisp(&[(8.5, 11.5), (14.5, 11.5)]);
                crisp(&arc(9.5, 4.5, 2.0, 0.0, 360.0));
                crisp(&arc(6.5, 11.5, 2.0, 0.0, 360.0));
            }
            Icon::Back => crisp(&[(9.5, 4.5), (5.5, 8.5), (9.5, 12.5)]),
            Icon::Plus => {
                crisp(&[(8.5, 3.5), (8.5, 13.5)]);
                crisp(&[(3.5, 8.5), (13.5, 8.5)]);
            }
            Icon::Power => {
                line(&[(12.0, 3.0), (12.0, 12.0)], stroke);
                // From the upper left, round through the bottom, to the upper right.
                line(&arc(12.0, 12.0, 8.0, 225.0, -45.0), stroke);
            }
            Icon::Search => {
                crisp(&arc(7.0, 7.0, 4.5, 0.0, 360.0));
                crisp(&[(10.4, 10.4), (13.5, 13.5)]);
            }
            Icon::Clear => {
                crisp(&[(4.5, 4.5), (11.5, 11.5)]);
                crisp(&[(11.5, 4.5), (4.5, 11.5)]);
            }
            Icon::Pin | Icon::Pinned => {
                let head = [(5.5, 2.5), (10.5, 2.5), (10.0, 6.5), (12.0, 9.5), (4.0, 9.5), (6.0, 6.5), (5.5, 2.5)];
                if i == Icon::Pinned {
                    solid(&head.map(|(x, y)| (x * 1.5, y * 1.5)));
                }
                crisp(&head);
                crisp(&[(8.0, 9.5), (8.0, 13.5)]);
            }
            Icon::Heart => {
                // One side, from the point at the foot up and over to the dip; then its mirror.
                let half = [curve((8.0, 13.5), (4.0, 10.8), (1.5, 8.6), (1.5, 5.9)), curve((1.5, 5.9), (1.5, 3.9), (2.9, 2.5), (4.7, 2.5)), curve((4.7, 2.5), (6.1, 2.5), (7.3, 3.2), (8.0, 4.4))].concat();
                crisp(&half);
                crisp(&half.iter().map(|&(x, y)| (16.0 - x, y)).collect::<Vec<_>>());
            }
            Icon::Bars => {
                // A 14-unit drawing in the design; scaled to match.
                let k = size / 14.0;
                let b = |x: f32, y: f32, h: f32| self.fill(rect(cx + (x - 7.0) * k, cy + (y - 7.0) * k, 3.0 * k, h * k), k, c, 1.0);
                b(1.0, 5.0, 8.0);
                b(5.5, 1.0, 12.0);
                b(10.0, 7.0, 6.0);
            }
        }
    }

    /// A filled polygon with corners rounded by an outline `round` wide.
    fn shape(&self, pts: &[(f32, f32)], c: Rgb, round: f32) {
        unsafe {
            let Ok(path) = self.g.d2d.CreatePathGeometry() else { return };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(Vector2 { X: pts[0].0, Y: pts[0].1 }, D2D1_FIGURE_BEGIN_FILLED);
            for p in &pts[1..] {
                sink.AddLine(Vector2 { X: p.0, Y: p.1 });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                let brush = self.color(c, 1.0);
                self.rt.FillGeometry(&path, brush, None);
                self.rt.DrawGeometry(&path, brush, round, &self.g.round);
            }
        }
    }

    /// Draws `bmp` filling `r`, with rounded corners.
    pub fn image(&self, bmp: &ID2D1Bitmap, r: D2D_RECT_F, radius: f32) {
        self.image_a(bmp, r, radius, 1.0);
    }

    /// Draws `bmp` filling `r`, with rounded corners, at opacity `a`.
    pub fn image_a(&self, bmp: &ID2D1Bitmap, r: D2D_RECT_F, radius: f32, a: f32) {
        unsafe {
            let size = bmp.GetSize();
            if size.width <= 0.0 {
                return;
            }
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let Ok(brush) = self.rt.CreateBitmapBrush(bmp, Some(&props), None) else { return };
            brush.SetOpacity(a);
            let sx = (r.right - r.left) / size.width;
            let sy = (r.bottom - r.top) / size.height;
            brush.SetTransform(&(Matrix3x2::scale(sx, sy) * Matrix3x2::translation(r.left, r.top)));
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
    }

    /// Text in a box. Single-line text is centred vertically and ends in an ellipsis if too long.
    pub fn text(&self, s: &str, font: Font, r: D2D_RECT_F, c: Rgb, align: Align, one_line: bool) {
        self.text_a(s, font, r, c, 1.0, align, one_line);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_a(&self, s: &str, font: Font, r: D2D_RECT_F, c: Rgb, a: f32, align: Align, one_line: bool) {
        let Some(layout) = self.g.layout(s, font, r.right - r.left, r.bottom - r.top, one_line) else { return };
        unsafe {
            let _ = layout.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = layout.SetParagraphAlignment(if one_line { DWRITE_PARAGRAPH_ALIGNMENT_CENTER } else { DWRITE_PARAGRAPH_ALIGNMENT_NEAR });
            self.rt.DrawTextLayout(Vector2 { X: r.left, Y: r.top }, &layout, self.color(c, a), D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        }
    }

    pub fn line(&self, l: &Line, x: f32, y: f32, c: Rgb) {
        unsafe { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, &l.0, self.color(c, 1.0), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }

    pub fn clip(&self, r: D2D_RECT_F) {
        unsafe { self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() };
    }

    /// Clips to `r`, fading out over the last `by` at its top (as far as `top` says, 0 to 1) and its
    /// foot. Returns whether it could, for `unclip_soft`; otherwise it is a plain clip.
    pub fn clip_soft(&self, r: D2D_RECT_F, by: f32, top: f32) -> bool {
        let h = (r.bottom - r.top).max(1.0);
        let stop = |position: f32, a: f32| D2D1_GRADIENT_STOP { position, color: Rgb(0).f(a) };
        let stops = [stop(0.0, 1.0 - top), stop(by / h, 1.0), stop(1.0 - by / h, 1.0), stop(1.0, 0.0)];
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: r.top }, endPoint: Vector2 { X: 0.0, Y: r.bottom } };
        let brush = unsafe {
            self.rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .and_then(|s| self.rt.CreateLinearGradientBrush(&line, None, &s))
                .and_then(|b| b.cast::<ID2D1Brush>())
        };
        let Ok(brush) = brush else {
            self.clip(r);
            return false;
        };
        let mut layer = D2D1_LAYER_PARAMETERS {
            contentBounds: r,
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(Some(brush)),
            ..Default::default()
        };
        unsafe {
            self.rt.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.opacityBrush);
        }
        true
    }

    pub fn unclip_soft(&self, soft: bool) {
        if soft {
            unsafe { self.rt.PopLayer() };
        } else {
            self.unclip();
        }
    }

    /// Light spreading from (x, y) over the shape at `r`, `a` strong in the middle.
    pub fn light(&self, r: D2D_RECT_F, radius: f32, (x, y): (f32, f32), reach: f32, a: f32) {
        let stop = |position: f32, a: f32| D2D1_GRADIENT_STOP { position, color: Rgb(0xFFFFFF).f(a) };
        let stops = [stop(0.0, a), stop(0.25, a * 0.75), stop(0.55, a * 0.25), stop(0.8, a * 0.05), stop(1.0, 0.0)];
        let round = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: x, Y: y }, radiusX: reach, radiusY: reach, ..Default::default() };
        unsafe {
            let brush = self
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .and_then(|s| self.rt.CreateRadialGradientBrush(&round, None, &s));
            if let Ok(b) = brush {
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b);
            }
        }
    }
}

/// What a see-through (layered) window shows: pixels with their own opacity, drawn with `rt`.
pub struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut [u8; 4],
    pub rt: ID2D1DCRenderTarget,
    pub w: i32,
    pub h: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

impl Surface {
    pub fn new(g: &Gfx, w: i32, h: i32) -> Option<Surface> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = g.d2d.CreateDCRenderTarget(&props).ok()?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &pixels(w, h), DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Surface { dc, bmp, old, bits: bits.cast(), rt, w, h })
        }
    }

    /// Readies `rt` for BeginDraw.
    pub fn begin(&self) -> bool {
        let rc = RECT { left: 0, top: 0, right: self.w, bottom: self.h };
        unsafe { self.rt.BindDC(self.dc, &rc) }.is_ok()
    }

    /// Replaces what it shows with these pixels (BGRA, multiplied by their opacity).
    pub fn fill(&mut self, px: &[[u8; 4]]) {
        let n = px.len().min((self.w * self.h) as usize);
        // The bitmap holds w x h pixels, and nothing is being drawn on it while it is borrowed here.
        unsafe { std::ptr::copy_nonoverlapping(px.as_ptr(), self.bits, n) };
    }

    /// Shows it in `hwnd`, at `at` on the screen if given, `alpha` solid.
    pub fn show(&self, hwnd: HWND, at: Option<POINT>, alpha: u8) {
        let size = SIZE { cx: self.w, cy: self.h };
        let src = POINT::default();
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            let at = at.as_ref().map(|p| p as *const POINT);
            let _ = UpdateLayeredWindow(hwnd, None, at, Some(&size), Some(self.dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }
}

/// A w x h picture, top row first, as BGRA bytes.
pub fn pixels(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Makes a bitmap for this render target from top-down BGRA pixels.
pub fn bitmap(rt: &ID2D1RenderTarget, size: u32, px: &[u8]) -> Option<ID2D1Bitmap> {
    if size == 0 || px.len() != (size * size * 4) as usize {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe { rt.CreateBitmap(D2D_SIZE_U { width: size, height: size }, Some(px.as_ptr() as *const _), size * 4, &props).ok() }
}
