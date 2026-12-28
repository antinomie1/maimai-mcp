//! Image primitives matching Pillow semantics: cached assets, premultiplied
//! bicubic resize, `alpha_composite`, gradients and frosted cards.

use crate::config::CONFIG;
use crate::core::models::Theme;
use image::{RgbaImage, imageops};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};

pub fn pic(name: &str) -> PathBuf {
    CONFIG.static_dir.join("mai/pic").join(name)
}

pub fn theme_pic(theme: Theme, name: &str) -> PathBuf {
    CONFIG.static_dir.join("mai/pic").join(theme.dir()).join(name)
}

pub fn mai_dir(sub: &str) -> PathBuf {
    CONFIG.static_dir.join("mai").join(sub)
}

/// Upstream `song_chart`: `cover/<id % 10000>.png`, falling back to `0.png`.
pub fn cover_path(song_id: u32) -> PathBuf {
    let p = mai_dir("cover").join(format!("{}.png", song_id % 10000));
    if p.exists() { p } else { mai_dir("cover").join("0.png") }
}

type Cache = RwLock<HashMap<(PathBuf, u32, u32), Arc<RgbaImage>>>;
static CACHE: LazyLock<Cache> = LazyLock::new(Default::default);

fn decode(path: &Path) -> Option<RgbaImage> {
    match image::open(path) {
        Ok(img) => Some(img.into_rgba8()),
        Err(e) => {
            log::warn!("图片加载失败 {}: {e}", path.display());
            None
        }
    }
}

/// Opens (and caches) a UI asset; covers are decoded on demand and never cached.
pub fn open(path: &Path) -> Option<Arc<RgbaImage>> {
    open_sized(path, 0, 0)
}

/// Opens an image resized to `w x h` (0 = original). Cached unless it is a cover.
pub fn open_sized(path: &Path, w: u32, h: u32) -> Option<Arc<RgbaImage>> {
    let key = (path.to_path_buf(), w, h);
    if let Some(img) = CACHE.read().ok()?.get(&key) {
        return Some(img.clone());
    }
    let raw = decode(path)?;
    let img = Arc::new(if w == 0 || (raw.width() == w && raw.height() == h) { raw } else { resize(&raw, w, h) });
    if (!path.starts_with(mai_dir("cover")) || path.file_name().is_some_and(|n| n == "0.png"))
        && let Ok(mut c) = CACHE.write()
    {
        c.insert(key, img.clone());
    }
    Some(img)
}

/// Covers for many songs at once, decoded in parallel.
pub fn covers(ids: &[u32], w: u32, h: u32) -> HashMap<u32, Arc<RgbaImage>> {
    let mut uniq: Vec<u32> = ids.to_vec();
    uniq.sort_unstable();
    uniq.dedup();
    uniq.par_iter().filter_map(|&id| Some((id, open_sized(&cover_path(id), w, h)?))).collect()
}

/// Pillow `Image.resize` (BICUBIC) on premultiplied alpha.
pub fn resize(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    resize_with(img, w, h, imageops::FilterType::CatmullRom)
}

pub fn resize_with(img: &RgbaImage, w: u32, h: u32, filter: imageops::FilterType) -> RgbaImage {
    let (w, h) = (w.max(1), h.max(1));
    if img.dimensions() == (w, h) {
        return img.clone();
    }
    if img.width() == 0 || img.height() == 0 {
        return RgbaImage::new(w, h);
    }
    let mut pixels = img.clone();
    let opaque = pixels.pixels().all(|p| p[3] == 255);
    if !opaque {
        for p in pixels.pixels_mut() {
            let a = u32::from(p[3]);
            for c in &mut p.0[..3] {
                let t = u32::from(*c) * a + 128;
                *c = ((t + (t >> 8)) >> 8) as u8;
            }
        }
    }
    if pixels.width() != w {
        pixels = resample_axis(&pixels, w, true, filter);
    }
    if pixels.height() != h {
        pixels = resample_axis(&pixels, h, false, filter);
    }
    if !opaque {
        for p in pixels.pixels_mut() {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p.0[..3] {
                    *c = (u32::from(*c) * 255 / a).min(255) as u8;
                }
            }
        }
    }
    pixels
}

// For a byte image the reference rounds and clips after each separable pass,
// not just at the end. This matters most near transparent and high-contrast edges.
fn resample_axis(img: &RgbaImage, len: u32, horizontal: bool, filter: imageops::FilterType) -> RgbaImage {
    use imageops::FilterType::*;
    let (sw, sh) = img.dimensions();
    let (w, h, n) = if horizontal { (len, sh, sw) } else { (sw, len, sh) };
    let scale = f64::from(n) / f64::from(len);
    let stretch = scale.max(1.0);
    let radius = match filter {
        Lanczos3 => 3.,
        CatmullRom => 2.,
        _ => return imageops::resize(img, w, h, filter),
    } * stretch;
    let sinc = |v: f64| {
        if v == 0.0 {
            1.0
        } else {
            let z = v * std::f64::consts::PI;
            z.sin() / z
        }
    };
    let mut weights = Vec::new();
    let mut spans = Vec::with_capacity(len as usize);
    for i in 0..len {
        let center = (f64::from(i) + 0.5) * scale;
        let lo = ((center - radius + 0.5) as u32).min(n);
        let hi = ((center + radius + 0.5) as u32).min(n);
        let kernel = |j: u32| {
            let x = ((f64::from(j) - center + 0.5) / stretch).abs();
            if filter == Lanczos3 {
                if x < 3. { sinc(x) * sinc(x / 3.) } else { 0. }
            } else if x < 1. {
                ((1.5 * x - 2.5) * x) * x + 1.
            } else if x < 2. {
                ((-0.5 * x + 2.5) * x - 4.) * x + 2.
            } else {
                0.
            }
        };
        let sum: f64 = (lo..hi).map(kernel).sum();
        let start = weights.len();
        weights.extend((lo..hi).map(|j| ((kernel(j) / sum) * f64::from(1 << 22)).round() as i32));
        spans.push((lo as usize, start, weights.len()));
    }
    let data = img.as_raw();
    let mut out = RgbaImage::new(w, h);
    let stride = if horizontal { 4 } else { sw as usize * 4 };
    for (y, row) in out.as_mut().chunks_exact_mut(w as usize * 4).enumerate() {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let (lo, a, b) = spans[if horizontal { x } else { y }];
            let mut offset = if horizontal { (y * sw as usize + lo) * 4 } else { (lo * sw as usize + x) * 4 };
            let mut acc = [1i32 << 21; 4];
            for &k in &weights[a..b] {
                for c in 0..4 {
                    acc[c] += i32::from(data[offset + c]) * k;
                }
                offset += stride;
            }
            for c in 0..4 {
                px[c] = (acc[c] >> 22).clamp(0, 255) as u8;
            }
        }
    }
    out
}

/// Pillow `Image.alpha_composite(src, dest=(x, y))`.
pub fn paste(dst: &mut RgbaImage, src: &RgbaImage, x: i32, y: i32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = ((x + sw).min(dw), (y + sh).min(dh));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (d, s) = (dst.as_mut(), src.as_raw());
    for ty in y0..y1 {
        let srow = ((ty - y) * sw) as usize * 4;
        let drow = (ty * dw) as usize * 4;
        for tx in x0..x1 {
            let si = srow + (tx - x) as usize * 4;
            let di = drow + tx as usize * 4;
            let sa = u32::from(s[si + 3]);
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                d[di..di + 4].copy_from_slice(&s[si..si + 4]);
                continue;
            }
            let da = u32::from(d[di + 3]);
            let blend = da * (255 - sa);
            let outa255 = sa * 255 + blend;
            let coef1 = sa * 255 * 255 * 128 / outa255;
            let coef2 = 255 * 128 - coef1;
            for c in 0..3 {
                let t = u32::from(s[si + c]) * coef1 + u32::from(d[di + c]) * coef2 + (0x80 << 7);
                d[di + c] = (((t >> 8) + t) >> 8 >> 7).min(255) as u8;
            }
            let t = outa255 + 0x80;
            d[di + 3] = (((t >> 8) + t) >> 8) as u8;
        }
    }
}

/// Opens, optionally resizes (0 = keep) and composites an asset; missing files are skipped.
pub fn paste_file(dst: &mut RgbaImage, path: &Path, w: u32, h: u32, x: i32, y: i32) {
    if let Some(img) = open_sized(path, w, h) {
        paste(dst, &img, x, y);
    }
}

pub fn crop(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> RgbaImage {
    imageops::crop_imm(img, x, y, w.min(img.width().saturating_sub(x)), h.min(img.height().saturating_sub(y)))
        .to_image()
}

/// Upstream `tricolor_gradient_prism_plus`.
pub fn gradient(width: u32, height: u32) -> RgbaImage {
    const STOPS: [(f64, [f64; 3]); 9] = [
        (0.0, [255.0, 255.0, 255.0]),
        (0.14, [255.0, 255.0, 255.0]),
        (0.24, [255.0, 213.0, 207.0]),
        (0.46, [255.0, 213.0, 207.0]),
        (0.56, [255.0, 197.0, 213.0]),
        (0.67, [234.0, 171.0, 255.0]),
        (0.85, [114.0, 188.0, 254.0]),
        (0.95, [101.0, 242.0, 223.0]),
        (1.0, [101.0, 242.0, 223.0]),
    ];
    let mut img = RgbaImage::new(width, height);
    for y in 0..height {
        let t = if height > 1 { 1.0 - f64::from(y) / f64::from(height - 1) } else { 0.0 };
        let mut px = [0u8, 0, 0, 0];
        for pair in STOPS.windows(2) {
            let ((p1, c1), (p2, c2)) = (pair[0], pair[1]);
            if p1 <= t && t <= p2 {
                let r = (t - p1) / (p2 - p1);
                for j in 0..3 {
                    px[j] = (c1[j] + (c2[j] - c1[j]) * r) as u8;
                }
                px[3] = 255;
                break;
            }
        }
        for x in 0..width {
            img.put_pixel(x, y, image::Rgba(px));
        }
    }
    img
}

// A three-pass extended box filter, with edge replication and one rounding per pass.
// The fractional outer samples approximate a Gaussian with the requested variance.
fn blur<const C: usize>(mut data: Vec<u8>, w: usize, h: usize, sigma: f32) -> Vec<u8> {
    if w == 0 || h == 0 {
        return data;
    }
    let var = sigma * sigma / 3.;
    let r = ((f64::from(12. * var + 1.).sqrt() - 1.) / 2.).floor() as usize;
    let n = r as f32;
    let frac = (2. * n + 1.) * (n * (n + 1.) - 3. * var) / (6. * (var - (n + 1.) * (n + 1.)));
    let inner = ((1u32 << 24) as f32 / (2. * (n + frac) + 1.)) as u32;
    let outer = ((1u32 << 24) - (2 * r as u32 + 1) * inner) / 2;
    let mut tmp = vec![0; data.len()];
    for (width, height) in [(w, h), (h, w)] {
        for _ in 0..3 {
            for (line, out) in data.chunks_exact(width * C).zip(tmp.chunks_exact_mut(width * C)) {
                let mut sum = [0u32; C];
                for c in 0..C {
                    sum[c] = u32::from(line[c]) * r as u32;
                    for i in 0..=r {
                        sum[c] += u32::from(line[i.min(width - 1) * C + c]);
                    }
                }
                for (x, pix) in out.chunks_exact_mut(C).enumerate() {
                    let left = x.saturating_sub(r + 1) * C;
                    let first = x.saturating_sub(r) * C;
                    let right = (x + r + 1).min(width - 1) * C;
                    for c in 0..C {
                        let last = u32::from(line[right + c]);
                        let value = sum[c] * inner + (u32::from(line[left + c]) + last) * outer;
                        pix[c] = ((value + (1 << 23)) >> 24) as u8;
                        sum[c] = sum[c] - u32::from(line[first + c]) + last;
                    }
                }
            }
            std::mem::swap(&mut data, &mut tmp);
        }
        // Transpose in tiles so the same row kernel serves both axes.
        for x0 in (0..width).step_by(32) {
            for y0 in (0..height).step_by(32) {
                for y in y0..(y0 + 32).min(height) {
                    for x in x0..(x0 + 32).min(width) {
                        let (a, b) = ((y * width + x) * C, (x * height + y) * C);
                        tmp[b..b + C].copy_from_slice(&data[a..a + C]);
                    }
                }
            }
        }
        std::mem::swap(&mut data, &mut tmp);
    }
    data
}

// Exact scanline starts for the 25px rounded corners in both table templates.
fn inset(row: usize, width: usize, height: usize) -> usize {
    const ARC: [usize; 26] = [21, 17, 15, 13, 11, 10, 9, 8, 7, 6, 5, 4, 4, 3, 3, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0, 0];
    let r = 25.min(width / 2).min(height / 2);
    let y = row.min(height - row).min(r);
    if r == 25 {
        ARC[y]
    } else if r == 0 {
        0
    } else {
        // Short custom boxes use the same quarter-circle profile scaled to fit.
        (ARC[y * 25 / r] * r + 12) / 25
    }
}

pub fn frosted_card(im: &RgbaImage, b: (u32, u32, u32, u32), alpha: f32) -> RgbaImage {
    let (w, h) = ((b.2 - b.0) as usize, (b.3 - b.1) as usize);
    let mut out = im.clone();
    if w == 0 || h == 0 || b.2 > im.width() || b.3 > im.height() {
        return out;
    }
    let roi = crop(im, b.0, b.1, w as u32, h as u32);
    let mut card = RgbaImage::from_raw(w as u32, h as u32, blur::<4>(roi.into_raw(), w, h, 4.)).unwrap();
    let white = RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([255, 255, 255, (255. * alpha) as u8]));
    paste(&mut card, &white, 0, 0);
    let (sw, sh) = (w + 20, h + 20);
    let mut alpha = vec![0; sw * sh];
    for y in 0..=h {
        let margin = inset(y, w, h);
        let start = (y + 15) * sw + 15;
        alpha[start + margin..=start + w - margin].fill(50);
    }
    let alpha = blur::<1>(alpha, sw, sh, 3.);
    let mut layer =
        RgbaImage::from_fn(sw as u32, sh as u32, |x, y| image::Rgba([0, 0, 0, alpha[y as usize * sw + x as usize]]));
    for y in 0..h {
        let left = inset(y, w, h);
        let right = (w + 1 - left).min(w);
        let target = ((y + 5) * sw + 5 + left) * 4;
        layer.as_mut()[target..target + (right - left) * 4]
            .copy_from_slice(&card.as_raw()[(y * w + left) * 4..(y * w + right) * 4]);
    }
    paste(&mut out, &layer, b.0 as i32 - 5, b.1 as i32 - 5);
    out
}
/// Standard table background (`_generate_bg` / `DrawScore.__init__`).
pub fn table_bg(height: u32, separator: Option<i32>) -> RgbaImage {
    let mut im = gradient(1400, height);
    let h = height as i32;
    paste_file(&mut im, &pic("aurora.png"), 0, 0, 0, 0);
    paste_file(&mut im, &pic("bg_shines.png"), 0, 0, 11, 6);
    paste_file(&mut im, &pic("rainbow.png"), 0, 0, 318, h - 545);
    paste_file(&mut im, &pic("rainbow_bottom.png"), 0, 0, 122, h - 305);
    if let Some(pattern) = open(&pic("pattern.png")) {
        for i in 0..=(h / 358) {
            paste(&mut im, &pattern, 0, (358 + 7) * i);
        }
    }
    if let Some(y) = separator {
        paste_file(&mut im, &pic("separator.png"), 0, 0, 100, y);
    }
    im
}
