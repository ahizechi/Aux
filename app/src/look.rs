//! Colours taken from the cover of the song playing.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::Vector2;

use crate::gfx::{Paint, Rgb, Theme};

fn hsl(h: f32, s: f32, l: f32) -> Rgb {
    let a = s * l.min(1.0 - l);
    let ch = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u32
    };
    Rgb((ch(0.0) << 16) | (ch(8.0) << 8) | ch(4.0))
}

/// The hue and saturation that stand out in a cover (BGRA pixels). A grey cover gives no saturation.
pub fn cover_tint(px: &[u8]) -> (f32, f32) {
    // Hues in 24 buckets, each pixel counting by how colourful it is: (weight, x, y, saturation).
    let mut buckets = [[0f32; 4]; 24];
    let mut n = 0f32;
    for c in px.as_chunks::<4>().0.iter().step_by(3) {
        let (b, g, r) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let d = hi - lo;
        n += 1.0;
        if d < 0.04 {
            continue;
        }
        let h = if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0;
        let k = &mut buckets[((h * 24.0) as usize).min(23)];
        let turn = h * std::f32::consts::TAU;
        for (sum, v) in k.iter_mut().zip([d, d * turn.cos(), d * turn.sin(), d * d / hi]) {
            *sum += v;
        }
    }
    let best = buckets.iter().max_by(|a, b| a[0].total_cmp(&b[0])).copied().unwrap_or_default();
    if n == 0.0 || best[0] / n < 0.01 {
        return (0.0, 0.0);
    }
    ((best[2].atan2(best[1]) / std::f32::consts::TAU).rem_euclid(1.0), (best[3] / best[0]).min(1.0))
}

fn luminance(c: Rgb) -> f32 {
    let ch = |s: u32| {
        let v = ((c.0 >> s) & 0xFF) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `ink`, moved toward `text` until it reads at 4.5:1 on `under`.
fn readable(ink: Rgb, text: Rgb, under: Rgb) -> Rgb {
    (0..=10).map(|i| ink.mix(text, i as f32 / 10.0)).find(|c| contrast(*c, under) >= 4.5).unwrap_or(text)
}

/// The background's colours, top and bottom, for a cover's hue and saturation.
pub fn backdrop(dark: bool, (h, s): (f32, f32)) -> (Rgb, Rgb) {
    if dark {
        (hsl(h, s.min(0.45), 0.20), hsl(h, s.min(0.4), 0.09))
    } else {
        (hsl(h, s.min(0.7), 0.86), hsl(h, s.min(0.5), 0.95))
    }
}

/// The theme over that background.
pub fn tinted(t: &Theme, tint: (f32, f32)) -> Theme {
    let (h, s) = tint;
    let (top, bottom) = backdrop(t.dark, tint);
    let mut n = *t;
    n.bg = top.mix(bottom, 0.5);
    n.dock = if t.dark { hsl(h, s.min(0.4), 0.13) } else { hsl(h, s.min(0.6), 0.90) };
    n.track = n.bg.mix(t.text, if t.dark { 0.14 } else { 0.10 });
    n.line = n.bg.mix(t.text, 0.08);
    n.edge = n.bg.mix(t.text, 0.12);
    n.muted = readable(n.bg.mix(t.text, 0.66), t.text, top);
    n.faint = readable(n.bg.mix(t.text, 0.52), t.text, top);
    if s > 0.05 {
        n.accent = if t.dark { hsl(h, s.clamp(0.45, 0.8), 0.70) } else { hsl(h, s.clamp(0.45, 0.8), 0.65) };
        n.accent_text = readable(n.accent, t.text, top);
    }
    n
}

/// Fills `r` from one colour at its top to another at its foot.
pub fn gradient(p: &Paint, r: D2D_RECT_F, top: Rgb, bottom: Rgb) {
    let stops = [D2D1_GRADIENT_STOP { position: 0.0, color: top.f(1.0) }, D2D1_GRADIENT_STOP { position: 1.0, color: bottom.f(1.0) }];
    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: r.top }, endPoint: Vector2 { X: 0.0, Y: r.bottom } };
    unsafe {
        let Ok(stops) = p.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
        if let Ok(b) = p.rt.CreateLinearGradientBrush(&line, None, &stops) {
            p.rt.FillRectangle(&r, &b);
        }
    }
}
