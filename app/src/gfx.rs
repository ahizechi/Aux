//! Direct2D + DirectWrite drawing helpers, the Geist font and the theme palette (shared look with
//! Glide and AccountSwitcher).

use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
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
    pub hover: Rgb,
    pub line: Rgb,
    pub edge: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub faint: Rgb,
    pub accent: Rgb,
    /// The accent as text, readable at 4.5:1 on the background.
    pub accent_text: Rgb,
    /// The docked player's background.
    pub dock: Rgb,
    /// Status dot: connecting.
    pub warn: Rgb,
    /// Status dot: offline.
    pub bad: Rgb,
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
                hover: Rgb(0x1B1B1E),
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
            }
        } else {
            Theme {
                dark,
                bg: Rgb(0xFAFAFA),
                track: Rgb(0xE4E4E7),
                hover: Rgb(0xEBEBEE),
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
    /// Segoe Fluent Icons (or MDL2 Assets on Windows 10) for the control glyphs.
    Icon,
    IconSmall,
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
            Font::Icon => (16.0, DWRITE_FONT_WEIGHT_NORMAL),
            Font::IconSmall => (14.0, DWRITE_FONT_WEIGHT_NORMAL),
            Font::Strong => (13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Font::Tiny => (11.0, DWRITE_FONT_WEIGHT_NORMAL),
        }
    }
    /// In declaration order: a font's index here is its format's index.
    const ALL: [Font; 9] =
        [Font::Title, Font::Body, Font::BodyMedium, Font::Small, Font::Label, Font::Icon, Font::IconSmall, Font::Strong, Font::Tiny];
    fn is_icon(self) -> bool {
        matches!(self, Font::Icon | Font::IconSmall)
    }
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
    /// The "playing" bars beside a playlist.
    Bars,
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
    icons: HSTRING,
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
            let icons = HSTRING::from(if has_family(&dw, "Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" });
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
            let mut g = Gfx { d2d, dw, collection, family, icons, formats: Vec::new(), tnum, round, ellipsis: None };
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
            let (family, coll) = if f.is_icon() { (&self.icons, None) } else { (&self.family, self.collection.as_ref()) };
            let tf = self.dw.CreateTextFormat(family, coll, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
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
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self.dw.CreateTextLayout(&wide, self.format(font), w.max(1.0), h.max(1.0)).ok()?;
            let _ = layout.SetTypography(&self.tnum, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 });
            if one_line {
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                let _ = layout.SetTrimming(&trim, self.ellipsis.as_ref());
            }
            Some(layout)
        }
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

fn has_family(dw: &IDWriteFactory, name: &str) -> bool {
    unsafe {
        let mut coll = None;
        if dw.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let mut index = 0u32;
        let mut exists = windows::core::BOOL(0);
        coll.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists).is_ok() && exists.as_bool()
    }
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
    /// centred on (cx, cy).
    pub fn icon(&self, i: Icon, cx: f32, cy: f32, size: f32, c: Rgb) {
        let k = size / 24.0;
        let at = |x: f32, y: f32| (cx + (x - 12.0) * k, cy + (y - 12.0) * k);
        let pts = |v: &[(f32, f32)]| v.iter().map(|&(x, y)| at(x, y)).collect::<Vec<_>>();
        let stroke = 1.8 * k;
        let line = |v: &[(f32, f32)], w: f32| self.polyline(&pts(v), c, w);
        let solid = |v: &[(f32, f32)]| self.shape(&pts(v), c);
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            let (l, t) = at(x, y);
            self.fill(rect(l, t, w * k, h * k), 0.6 * k, c, 1.0);
        };
        match i {
            Icon::Prev => {
                bar(6.0, 5.0, 2.0, 14.0);
                solid(&[(20.0, 5.0), (20.0, 19.0), (9.0, 12.0)]);
            }
            Icon::Next => {
                bar(16.0, 5.0, 2.0, 14.0);
                solid(&[(4.0, 5.0), (4.0, 19.0), (15.0, 12.0)]);
            }
            Icon::Play => solid(&[(7.0, 4.0), (7.0, 20.0), (20.0, 12.0)]),
            Icon::Pause => {
                bar(6.0, 4.0, 4.0, 16.0);
                bar(14.0, 4.0, 4.0, 16.0);
            }
            Icon::Shuffle => {
                line(&[(16.0, 3.0), (21.0, 3.0), (21.0, 8.0)], stroke);
                line(&[(4.0, 20.0), (21.0, 3.0)], stroke);
                line(&[(21.0, 16.0), (21.0, 21.0), (16.0, 21.0)], stroke);
                line(&[(15.0, 15.0), (21.0, 21.0)], stroke);
                line(&[(4.0, 4.0), (9.0, 9.0)], stroke);
            }
            Icon::Repeat => {
                line(&[(17.0, 2.0), (21.0, 6.0), (17.0, 10.0)], stroke);
                line(&[(3.0, 11.0), (3.0, 9.0), (3.4, 7.5), (4.5, 6.4), (6.0, 6.0), (21.0, 6.0)], stroke);
                line(&[(7.0, 22.0), (3.0, 18.0), (7.0, 14.0)], stroke);
                line(&[(21.0, 13.0), (21.0, 15.0), (20.6, 16.5), (19.5, 17.6), (18.0, 18.0), (3.0, 18.0)], stroke);
            }
            Icon::Volume | Icon::Mute => {
                line(&[(11.0, 5.0), (6.0, 9.0), (2.0, 9.0), (2.0, 15.0), (6.0, 15.0), (11.0, 19.0), (11.0, 5.0)], stroke);
                if i == Icon::Volume {
                    line(&[(15.5, 8.5), (16.8, 10.2), (17.2, 12.0), (16.8, 13.8), (15.5, 15.5)], stroke);
                } else {
                    line(&[(15.0, 9.0), (21.0, 15.0)], stroke);
                    line(&[(21.0, 9.0), (15.0, 15.0)], stroke);
                }
            }
            Icon::Note => {
                let w = 2.0 * k;
                line(&[(9.0, 18.0), (9.0, 5.0), (21.0, 3.0), (21.0, 16.0)], w);
                let (x, y) = at(6.0, 18.0);
                self.ring(x, y, 3.0 * k, c, 1.0, w);
                let (x, y) = at(18.0, 16.0);
                self.ring(x, y, 3.0 * k, c, 1.0, w);
            }
            Icon::Sliders => {
                line(&[(4.0, 7.0), (14.0, 7.0)], stroke);
                line(&[(18.0, 7.0), (20.0, 7.0)], stroke);
                line(&[(4.0, 17.0), (6.0, 17.0)], stroke);
                line(&[(10.0, 17.0), (20.0, 17.0)], stroke);
                let (x, y) = at(16.0, 7.0);
                self.ring(x, y, 2.0 * k, c, 1.0, stroke);
                let (x, y) = at(8.0, 17.0);
                self.ring(x, y, 2.0 * k, c, 1.0, stroke);
            }
            Icon::Back => line(&[(15.0, 18.0), (9.0, 12.0), (15.0, 6.0)], 2.0 * k),
            Icon::Power => {
                line(&[(12.0, 3.0), (12.0, 12.0)], stroke);
                let arc: Vec<(f32, f32)> = (0..=12)
                    .map(|s| {
                        let a = (225.0 - s as f32 * 22.5).to_radians();
                        // From the upper left, round through the bottom, to the upper right.
                        (12.0 + 8.0 * a.cos(), 12.0 + 8.0 * a.sin())
                    })
                    .collect();
                line(&arc, stroke);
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

    /// A filled polygon with a hairline of the same colour, so small shapes keep their size.
    fn shape(&self, pts: &[(f32, f32)], c: Rgb) {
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
                self.rt.DrawGeometry(&path, brush, 0.6, &self.g.round);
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
            self.rt.DrawTextLayout(Vector2 { X: r.left, Y: r.top }, &layout, self.color(c, a), D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    pub fn clip(&self, r: D2D_RECT_F) {
        unsafe { self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() };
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
