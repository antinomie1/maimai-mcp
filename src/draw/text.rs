#![allow(clippy::too_many_arguments)]
//! Shape once and compose hinted FreeType glyph masks on the same 26.6-pixel grid as Pillow.
use crate::config::CONFIG;
use freetype::{Library, RenderMode, StrokerLineCap, StrokerLineJoin, face::LoadFlag};
use image::RgbaImage;
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::LazyLock,
};

pub type Color = [u8; 4];
pub const WHITE: Color = [255; 4];
pub const BLACK: Color = [0, 0, 0, 255];

#[derive(Clone, Copy)]
pub enum F {
    Sy,
    Tb,
    Fot,
    Sg,
}
static BYTES: [LazyLock<Option<Vec<u8>>>; 4] = [
    LazyLock::new(|| data("ResourceHanRoundedCN-Bold.ttf")),
    LazyLock::new(|| data("Torus SemiBold.otf")),
    LazyLock::new(|| data("FOT-NewRodin Pro EB.otf")),
    LazyLock::new(|| data("ShangguMonoSC-Regular.otf")),
];
fn data(name: &str) -> Option<Vec<u8>> {
    std::fs::read(CONFIG.static_dir.join("font").join(name))
        .inspect_err(|e| log::warn!("字体加载失败 {name}: {e}"))
        .ok()
}
// Faces carry mutable size/glyph slots; only the immutable font file is shared between threads.
thread_local! { static FONTS: [OnceCell<Option<Rc<Font>>>;4]=const{[const{OnceCell::new()};4]}; }
fn font(f: F) -> Option<Rc<Font>> {
    FONTS.with(|fonts| {
        fonts[f as usize]
            .get_or_init(|| {
                let bytes = BYTES[f as usize].as_deref()?;
                let lib = Library::init().ok()?;
                Some(Rc::new(Font {
                    ft: lib.new_memory_face2(bytes, 0).ok()?,
                    hb: rustybuzz::Face::from_slice(bytes, 0)?,
                    lib,
                    glyphs: Default::default(),
                }))
            })
            .clone()
    })
}
struct Font {
    lib: Library,
    ft: freetype::Face<&'static [u8]>,
    hb: rustybuzz::Face<'static>,
    glyphs: RefCell<HashMap<(u32, u32, i32), Rc<Mask>>>,
}
struct Mask {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    alpha: Vec<u8>,
}
fn pixel(v: i32) -> i32 {
    (v + 32) >> 6
}

impl Font {
    fn layout(&self, text: &str, size: f32) -> (Vec<(u32, i32, i32)>, i32) {
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(text);
        buf.guess_segment_properties();
        let run = rustybuzz::shape(&self.hb, &[], buf);
        let fixed = |n: i32| (n as f64 * f64::from(size) * 64. / f64::from(self.hb.units_per_em())).round() as i32;
        let mut advance = 0;
        let glyphs = run
            .glyph_infos()
            .iter()
            .zip(run.glyph_positions())
            .map(|(g, p)| {
                let x = pixel(advance + fixed(p.x_offset));
                // HarfBuzz rounds the nominal advance and its GPOS adjustment separately.
                // Rounding their sum drifts by a pixel on longer lines with kerning.
                let nominal =
                    self.hb.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(g.glyph_id as u16)).map_or(0, i32::from);
                advance += if p.x_advance == 0 { 0 } else { fixed(nominal) + fixed(p.x_advance - nominal) };
                (g.glyph_id, x, pixel(fixed(p.y_offset)))
            })
            .collect();
        (glyphs, advance)
    }
    fn length(&self, text: &str, size: f32) -> f32 {
        self.layout(text, size).1 as f32 / 64.
    }
    fn mask(&self, id: u32, size: u32, stroke: i32) -> Option<Rc<Mask>> {
        let key = (id, size, stroke);
        if let Some(m) = self.glyphs.borrow().get(&key) {
            return Some(m.clone());
        }
        self.ft.set_pixel_sizes(0, size).ok()?;
        self.ft.load_glyph(id, if stroke > 0 { LoadFlag::NO_BITMAP } else { LoadFlag::RENDER }).ok()?;
        let slot = self.ft.glyph();
        let bitmap_glyph;
        let (bitmap, left, top) = if stroke > 0 {
            let pen = self.lib.new_stroker().ok()?;
            pen.set((stroke * 64).into(), StrokerLineCap::Round, StrokerLineJoin::Round, 0);
            bitmap_glyph =
                slot.get_glyph().ok()?.stroke_border(&pen, false).ok()?.to_bitmap(RenderMode::Normal, None).ok()?;
            (bitmap_glyph.bitmap(), bitmap_glyph.left(), bitmap_glyph.top())
        } else {
            (slot.bitmap(), slot.bitmap_left(), slot.bitmap_top())
        };
        let (w, h) = (bitmap.width() as usize, bitmap.rows() as usize);
        let mut alpha = Vec::with_capacity(w * h);
        if w > 0 && h > 0 {
            let pitch = bitmap.pitch().unsigned_abs() as usize;
            for y in 0..h {
                let row = if bitmap.pitch() < 0 { h - 1 - y } else { y };
                let line = &bitmap.buffer()[row * pitch..(row + 1) * pitch];
                match bitmap.pixel_mode().ok()? {
                    freetype::bitmap::PixelMode::Gray => alpha.extend_from_slice(&line[..w]),
                    freetype::bitmap::PixelMode::Mono => {
                        alpha.extend((0..w).map(|x| if line[x / 8] & (0x80 >> (x % 8)) != 0 { 255 } else { 0 }))
                    }
                    _ => return None,
                }
            }
        }
        let m = Rc::new(Mask { left, top, w, h, alpha });
        let mut cache = self.glyphs.borrow_mut();
        if cache.len() >= 512 {
            cache.clear()
        }
        // Don't pin huge individual glyphs in the cache.
        if m.alpha.len() <= 8192 {
            cache.insert(key, m.clone());
        }
        Some(m)
    }
    fn bounds(&self, items: &[(u32, i32, i32)], size: u32, advance: i32) -> (i32, i32, i32, i32) {
        let (mut l, mut t, mut r, mut b) = (0, 0, pixel(advance), 0);
        for &(id, x, y) in items {
            if let Some(m) = self.mask(id, size, 0) {
                l = l.min(x + m.left);
                t = t.max(y + m.top);
                r = r.max(x + m.left + m.w as i32);
                b = b.min(y + m.top - m.h as i32);
            }
        }
        (l, t, r, b)
    }
    fn bbox_bottom(&self, text: &str, size: f32) -> i32 {
        let (run, advance) = self.layout(text, size);
        let _ = self.ft.set_pixel_sizes(0, size as u32);
        pixel(self.ft.size_metrics().map_or(0, |m| m.ascender as i32)) - self.bounds(&run, size as u32, advance).3
    }
    fn bbox_right(&self, text: &str, size: f32) -> i32 {
        let (run, advance) = self.layout(text, size);
        self.bounds(&run, size as u32, advance).2
    }

    fn draw_line(
        &self,
        img: &mut RgbaImage,
        x: f32,
        y: f32,
        size: f32,
        text: &str,
        color: Color,
        anchor: &[u8; 2],
        stroke: i32,
        stroke_color: Color,
    ) {
        let (run, advance) = self.layout(text, size);
        let size = size as u32;
        if self.ft.set_pixel_sizes(0, size).is_err() {
            return;
        }
        let Some(metrics) = self.ft.size_metrics() else { return };
        let (l, t, r, b) = self.bounds(&run, size, advance);
        let ox = x.floor() as i32
            - match anchor[0] {
                b'm' => pixel(advance / 2),
                b'r' => pixel(advance),
                _ => 0,
            };
        let base = y.floor() as i32
            + match anchor[1] {
                b'a' => pixel(metrics.ascender as i32),
                b'd' => pixel(metrics.descender as i32),
                b'm' => pixel(((metrics.ascender + metrics.descender) / 2) as i32),
                b't' => t,
                b'b' => b,
                _ => 0,
            };
        let paint = |img: &mut RgbaImage, sw: i32, ink: Color| {
            let (w, h) = ((r - l + 2 * sw) as usize, (t - b + 2 * sw) as usize);
            if w == 0 || h == 0 {
                return;
            }
            let mut mask = vec![0u8; w * h];
            for &(id, gx, gy) in &run {
                if let Some(m) = self.mask(id, size, sw) {
                    let (gx, gy) = (gx + m.left - l + sw, t + sw - gy - m.top);
                    for (my, row) in m.alpha.chunks(m.w.max(1)).enumerate() {
                        let yy = gy + my as i32;
                        if !(0..h as i32).contains(&yy) {
                            continue;
                        }
                        for (mx, &a) in row.iter().enumerate() {
                            let xx = gx + mx as i32;
                            if a == 0 || !(0..w as i32).contains(&xx) {
                                continue;
                            }
                            let old = &mut mask[yy as usize * w + xx as usize];
                            *old = a + div255(u32::from(*old) * u32::from(255 - a));
                        }
                    }
                }
            }
            for (my, row) in mask.chunks_exact(w).enumerate() {
                let yy = base - t - sw + my as i32;
                if !(0..img.height() as i32).contains(&yy) {
                    continue;
                }
                for (mx, &v) in row.iter().enumerate() {
                    let xx = ox + l - sw + mx as i32;
                    if v == 0 || !(0..img.width() as i32).contains(&xx) {
                        continue;
                    }
                    let px = img.get_pixel_mut(xx as u32, yy as u32);
                    for c in 0..4 {
                        px[c] = div255(u32::from(px[c]) * u32::from(255 - v) + u32::from(ink[c]) * u32::from(v));
                    }
                }
            }
        };
        if stroke > 0 {
            paint(img, stroke, stroke_color);
        }
        paint(img, 0, color);
    }
}
fn div255(n: u32) -> u8 {
    let v = n + 128;
    ((v + (v >> 8)) >> 8) as u8
}
/// Upstream `DrawText.draw` (handles `multiline`).
#[allow(clippy::too_many_arguments)]
pub fn draw_full(
    img: &mut RgbaImage,
    f: F,
    x: i32,
    y: i32,
    size: f32,
    text: &str,
    color: Color,
    anchor: &str,
    stroke: i32,
    stroke_color: Color,
) {
    let Some(font) = font(f) else { return };
    let a = anchor.as_bytes();
    let anchor = [a.first().copied().unwrap_or(b'l'), a.get(1).copied().unwrap_or(b'a')];
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() == 1 {
        font.draw_line(img, x as f32, y as f32, size, text, color, &anchor, stroke, stroke_color);
        return;
    }
    let spacing = (font.bbox_bottom("A", size) + stroke + stroke + 4) as f32;
    let widths: Vec<f32> = lines.iter().map(|l| font.length(l, size)).collect();
    let max_w = widths.iter().copied().fold(0.0, f32::max);
    let mut top = y as f32;
    match anchor[1] {
        b'm' => top -= (lines.len() - 1) as f32 * spacing / 2.0,
        b'd' => top -= (lines.len() - 1) as f32 * spacing,
        _ => {}
    }
    for (line, w) in lines.iter().zip(widths) {
        let left = x as f32
            - match anchor[0] {
                b'm' => (max_w - w) / 2.0,
                b'r' => max_w - w,
                _ => 0.0,
            };
        font.draw_line(img, left, top, size, line, color, &anchor, stroke, stroke_color);
        top += spacing;
    }
}

/// Text without stroke.
pub fn draw(img: &mut RgbaImage, f: F, x: i32, y: i32, size: f32, text: &str, color: Color, anchor: &str) {
    draw_full(img, f, x, y, size, text, color, anchor, 0, WHITE);
}

/// Text with a white stroke (the common upstream style).
#[allow(clippy::too_many_arguments)]
pub fn draw_stroked(
    img: &mut RgbaImage,
    f: F,
    x: i32,
    y: i32,
    size: f32,
    text: &str,
    color: Color,
    anchor: &str,
    stroke: i32,
) {
    draw_full(img, f, x, y, size, text, color, anchor, stroke, WHITE);
}

/// Upstream `text_to_image`: plain black text on white, ShangguMono 24.
pub fn text_to_image(text: &str) -> RgbaImage {
    let (pad, margin, size) = (10, 4, 24.0);
    let lines: Vec<&str> = text.trim().split('\n').collect();
    let Some(font) = font(F::Sg) else {
        return RgbaImage::from_pixel(1, 1, WHITE.into());
    };
    let max_w = lines.iter().map(|l| font.bbox_right(l, size)).max().unwrap_or(0);
    let b = lines.last().map_or(0, |l| font.bbox_bottom(l, size));
    let n = lines.len() as i32;
    let (w, h) = (max_w + pad * 2, b * n + margin * (n - 1) + pad * 2);
    let mut img = RgbaImage::from_pixel(w.max(1) as u32, h.max(1) as u32, WHITE.into());
    for (i, line) in lines.iter().enumerate() {
        font.draw_line(
            &mut img,
            pad as f32,
            (pad + i as i32 * (margin + b)) as f32,
            size,
            line,
            BLACK,
            b"la",
            0,
            WHITE,
        );
    }
    img
}
