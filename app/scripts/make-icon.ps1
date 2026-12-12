# Regenerates res\auxplayer.ico: a filled double music note (the flyout's note glyph, made solid) in the
# blue-to-violet gradient Glide and AccountSwitcher use, on a transparent background. Drawn at 8x
# and box-filtered down. PNG frames at 16-256 px.
# Run from app\: powershell -File scripts\make-icon.ps1 [-Preview <folder>]
param([string]$Preview)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System; using System.Drawing; using System.Drawing.Drawing2D; using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class NoteIcon {
    // A 24-unit grid, on the same lines as Icon::Note in src\gfx.rs: heads at (6, 18) and
    // (18, 16), stems on their right edges, a beam rising to the right.
    const float Head = 3.9f, Stem = 2.5f, Beam = 4.2f, Soft = 0.9f;

    public static GraphicsPath Shape() {
        var p = new GraphicsPath(FillMode.Winding);
        p.AddEllipse(6 - Head, 18 - Head, 2 * Head, 2 * Head);
        p.AddEllipse(18 - Head, 16 - Head, 2 * Head, 2 * Head);
        float r1 = 6 + Head, r2 = 18 + Head;          // right edges of the heads
        float t1 = 5.6f, t2 = 2.6f;                    // top of the beam at each stem
        p.AddRectangle(new RectangleF(r1 - Stem, t1 + 1, Stem, 18 - t1 - 1));
        p.AddRectangle(new RectangleF(r2 - Stem, t2 + 1, Stem, 16 - t2 - 1));
        p.AddPolygon(new[] {
            new PointF(r1 - Stem, t1), new PointF(r2, t2),
            new PointF(r2, t2 + Beam), new PointF(r1 - Stem, t1 + Beam) });
        return p;
    }

    public static Bitmap Render(int size) {
        const int k = 8;
        var big = new Bitmap(size * k, size * k, PixelFormat.Format32bppPArgb);
        using (var g = Graphics.FromImage(big))
        using (var brush = new LinearGradientBrush(new RectangleF(0, 2, 24, 20), Color.FromArgb(255, 64, 156, 255), Color.FromArgb(255, 124, 92, 246), 90f))
        using (var pen = new Pen(brush, Soft)) {
            g.Clear(Color.Transparent);
            g.SmoothingMode = SmoothingMode.None;
            g.PixelOffsetMode = PixelOffsetMode.Half;
            g.ScaleTransform(k * size / 24f, k * size / 24f);
            brush.WrapMode = WrapMode.TileFlipXY;
            pen.LineJoin = LineJoin.Round;
            // Fill, then a thin round-joined edge in the same gradient to soften the beam's
            // corners.
            var shape = Shape();
            g.FillPath(brush, shape);
            g.DrawPath(pen, shape);
        }
        var small = Box(big, k); big.Dispose(); return small;
    }

    // Averages each k x k block of a premultiplied 32-bit image into one straight-alpha pixel.
    static Bitmap Box(Bitmap src, int k) {
        int w = src.Width / k, h = src.Height / k;
        var sd = src.LockBits(new Rectangle(0, 0, src.Width, src.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppPArgb);
        var s = new byte[sd.Stride * src.Height]; Marshal.Copy(sd.Scan0, s, 0, s.Length); src.UnlockBits(sd);
        var dst = new Bitmap(w, h, PixelFormat.Format32bppArgb);
        var dd = dst.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
        var d = new byte[dd.Stride * h];
        for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
            double b = 0, g = 0, r = 0, a = 0;
            for (int j = 0; j < k; j++) for (int i = 0; i < k; i++) {
                int o = (y * k + j) * sd.Stride + (x * k + i) * 4;
                b += s[o]; g += s[o + 1]; r += s[o + 2]; a += s[o + 3];
            }
            int q = y * dd.Stride + x * 4;
            if (a > 0) {
                d[q] = (byte)Math.Min(255, Math.Round(b * 255 / a));
                d[q + 1] = (byte)Math.Min(255, Math.Round(g * 255 / a));
                d[q + 2] = (byte)Math.Min(255, Math.Round(r * 255 / a));
                d[q + 3] = (byte)Math.Round(a / (k * k));
            }
        }
        Marshal.Copy(d, 0, dd.Scan0, d.Length); dst.UnlockBits(dd); return dst;
    }
}
'@
Set-Location (Split-Path $PSScriptRoot -Parent)

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$frames = foreach ($s in $sizes) {
    $bmp = [NoteIcon]::Render($s)
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    if ($Preview) { New-Item -ItemType Directory -Force $Preview | Out-Null; $bmp.Save((Join-Path $Preview "icon-$s.png")) }
    $bmp.Dispose()
    , @($s, $ms.ToArray())
}
$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$frames.Count)
$offset = 6 + 16 * $frames.Count
foreach ($f in $frames) {
    $s = $f[0]; $data = $f[1]
    $w.Write([byte]($(if ($s -ge 256) { 0 } else { $s }))); $w.Write([byte]($(if ($s -ge 256) { 0 } else { $s })))
    $w.Write([byte]0); $w.Write([byte]0); $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$data.Length); $w.Write([uint32]$offset)
    $offset += $data.Length
}
foreach ($f in $frames) { $w.Write([byte[]]$f[1]) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path (Get-Location) 'res\auxplayer.ico'), $out.ToArray())
"wrote res\auxplayer.ico ($($out.Length) bytes, $($frames.Count) sizes)"
