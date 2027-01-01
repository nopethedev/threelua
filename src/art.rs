//! Images the engine draws itself: the logo, particle sprites and the material textures.
use glam::{Vec2, Vec3};
use image::{Rgba, RgbaImage};
use rayon::prelude::*;

pub const BUILTIN: &[&str] = &["logo", "icon", "moon", "face", "checker", "dot", "spark", "smoke", "star", "arrow"];

fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    h = h.wrapping_mul(0x27d4_eb2d);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}
/// Value noise that repeats every `per` cells.
fn noise(p: Vec2, per: i32, s: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let (x, y) = (i.x as i32, i.y as i32);
    let h = |a: i32, b: i32| hash((x + a).rem_euclid(per), (y + b).rem_euclid(per), s);
    let a = h(0, 0) + (h(1, 0) - h(0, 0)) * u.x;
    let b = h(0, 1) + (h(1, 1) - h(0, 1)) * u.x;
    a + (b - a) * u.y
}
fn fbm(uv: Vec2, per: i32, oct: u32, s: u32) -> f32 {
    let (mut a, mut sum, mut norm, mut f) = (1.0, 0.0, 0.0, per);
    for o in 0..oct {
        sum += a * noise(uv * f as f32, f, s + o * 17);
        norm += a;
        a *= 0.5;
        f *= 2;
    }
    sum / norm
}
fn fbm2(uv: Vec2, px: i32, py: i32, oct: u32, s: u32) -> f32 {
    // Stretched noise for wood grain and brushed metal.
    let (mut a, mut sum, mut norm, mut k) = (1.0, 0.0, 0.0, 1);
    for o in 0..oct {
        let p = Vec2::new(uv.x * (px * k) as f32, uv.y * (py * k) as f32);
        let i = p.floor();
        let f = p - i;
        let u = f * f * (3.0 - 2.0 * f);
        let h = |a: i32, b: i32| hash((i.x as i32 + a).rem_euclid(px * k), (i.y as i32 + b).rem_euclid(py * k), s + o * 31);
        let t = h(0, 0) + (h(1, 0) - h(0, 0)) * u.x;
        let b = h(0, 1) + (h(1, 1) - h(0, 1)) * u.x;
        sum += a * (t + (b - t) * u.y);
        norm += a;
        a *= 0.5;
        k *= 2;
    }
    sum / norm
}
/// Distance to the nearest and second nearest cell point, and a random number for the cell.
fn cells(uv: Vec2, per: i32, jitter: f32, s: u32) -> (f32, f32, f32) {
    let p = uv * per as f32;
    let i = p.floor();
    let (mut a, mut b, mut id) = (9.0f32, 9.0f32, 0.0);
    for y in -1..=1 {
        for x in -1..=1 {
            let c = (i.x as i32 + x, i.y as i32 + y);
            let w = (c.0.rem_euclid(per), c.1.rem_euclid(per));
            let o = Vec2::new(hash(w.0, w.1, s), hash(w.0, w.1, s + 7)) - 0.5;
            let d = (Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5) + o * jitter - p).length();
            if d < a {
                b = a;
                a = d;
                id = hash(w.0, w.1, s + 13);
            } else if d < b {
                b = d;
            }
        }
    }
    (a, b, id)
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

struct Tx {
    /// Height in texels-ish units; only its slope matters.
    h: f32,
    c: Vec3,
    /// Multiplier on the part's roughness.
    r: f32,
    m: f32,
}
fn tx(h: f32, v: f32, r: f32) -> Tx {
    Tx { h, c: Vec3::splat(v), r, m: 1.0 }
}

/// One sample of a material. Colours multiply the part's Color, so they stay close to white.
fn material(name: &str, uv: Vec2) -> Tx {
    match name {
        "Plastic" => tx(fbm(uv, 90, 2, 1) * 0.25, 0.97 + 0.03 * fbm(uv, 6, 3, 2), 0.94 + 0.12 * fbm(uv, 12, 3, 3)),
        "Metal" => {
            let g = fbm2(uv, 5, 220, 2, 1);
            tx(g * 0.3, 0.88 + 0.12 * g, 0.8 + 0.35 * fbm(uv, 5, 4, 2) + 0.2 * (g - 0.5))
        }
        "DiamondPlate" => {
            let p = uv * 8.0;
            let c = p.floor();
            let odd = (c.x as i32 + c.y as i32) & 1 == 1;
            let q = p - c - 0.5;
            let (a, b) = if odd { (q.x + q.y, q.x - q.y) } else { (q.x - q.y, q.x + q.y) };
            let d = ((a * 1.15).powi(2) + (b * 4.2).powi(2)).sqrt();
            let k = smooth(0.62, 0.42, d);
            let wear = fbm(uv, 7, 4, 5);
            tx(k * 5.0 + wear * 0.4, 0.78 + 0.2 * k + 0.06 * wear, 1.15 - 0.3 * k + 0.3 * (wear - 0.5))
        }
        "CorrodedMetal" => {
            let n = fbm(uv, 5, 6, 3);
            let rust = smooth(0.46, 0.6, n);
            let f = fbm(uv, 40, 3, 9);
            let c = Vec3::new(0.86, 0.85, 0.83).lerp(Vec3::new(0.80, 0.50, 0.32) * (0.7 + 0.5 * f), rust);
            Tx { h: rust * (1.2 + f * 2.5), c, r: mix(0.75, 1.25, rust), m: 1.0 - 0.85 * rust }
        }
        "Wood" => {
            let warp = fbm2(uv, 2, 3, 3, 4) * 0.35;
            let ring = ((uv.y * 7.0 + warp * 5.0) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let fine = fbm2(uv, 6, 130, 3, 8);
            let v = 0.72 + 0.2 * ring * 0.6 + 0.2 * fine;
            Tx { h: fine * 1.1 + ring * 0.25, c: Vec3::new(1.0, 0.97, 0.93) * v, r: 0.85 + 0.3 * fine, m: 1.0 }
        }
        "WoodPlanks" => {
            let rows = 6.0;
            let y = uv.y * rows;
            let row = y.floor();
            let off = hash(row as i32, 3, 1);
            let x = uv.x * 2.0 + off;
            let plank = x.floor().rem_euclid(2.0);
            let (fx, fy) = (x - x.floor(), y - row);
            let edge = (fy.min(1.0 - fy) / rows).min(fx.min(1.0 - fx) / 2.0) * 512.0;
            let gap = smooth(0.8, 4.0, edge);
            let t = hash(row as i32, plank as i32, 5);
            let g = uv + Vec2::new(t, t * 0.37);
            let fine = fbm2(Vec2::new(g.x.fract(), uv.y), 5, 120, 3, 8 + row as u32);
            let ring = ((uv.y * 11.0 + fbm2(Vec2::new(g.x.fract(), uv.y), 3, 6, 2, 9) * 3.0) * 6.28).sin() * 0.5 + 0.5;
            let v = (0.62 + 0.24 * t + 0.16 * fine + 0.08 * ring) * mix(0.3, 1.0, gap);
            Tx { h: gap * 3.0 + fine * 0.9, c: Vec3::new(1.0, 0.96, 0.91) * v, r: 0.9 + 0.25 * fine, m: 1.0 }
        }
        "Concrete" => {
            let n = fbm(uv, 6, 6, 1);
            let (d, _, id) = cells(uv, 26, 1.0, 4);
            let pit = if id > 0.72 { smooth(0.24, 0.1, d) } else { 0.0 };
            tx(fbm(uv, 60, 3, 2) * 0.9 - pit * 2.2, 0.80 + 0.26 * (n - 0.3) - pit * 0.18, 0.95 + 0.1 * n)
        }
        "Brick" => {
            let rows = 8.0;
            let y = uv.y * rows;
            let row = y.floor();
            let x = uv.x * 4.0 + if row as i32 & 1 == 1 { 0.5 } else { 0.0 };
            let col = x.floor().rem_euclid(4.0);
            let wob = (fbm(uv, 24, 3, 6) - 0.5) * 5.0;
            let (fx, fy) = (x - x.floor(), y - row);
            let e = (fx.min(1.0 - fx) * 128.0).min(fy.min(1.0 - fy) * 64.0) + wob;
            let k = smooth(2.5, 6.5, e);
            let t = hash(col as i32, row as i32, 7);
            let n = fbm(uv, 32, 4, 3);
            let brick = Vec3::new(1.0, 0.95 + 0.05 * t, 0.93 + 0.07 * t) * (0.72 + 0.26 * t + 0.2 * (n - 0.5));
            let mortar = Vec3::new(0.94, 0.98, 1.0) * (0.62 + 0.25 * n);
            Tx { h: k * 4.5 + n * 1.6, c: mortar.lerp(brick, k), r: 0.98, m: 1.0 }
        }
        "Cobblestone" => {
            let w = Vec2::new(fbm(uv, 12, 2, 1), fbm(uv, 12, 2, 2)) * 0.03;
            let (a, b, id) = cells(uv + w, 7, 0.85, 3);
            let k = smooth(0.04, 0.26, b - a);
            let n = fbm(uv, 30, 4, 5);
            tx(k * 10.0 + (1.0 - a) * 4.0 + n * 1.8, (0.66 + 0.3 * id + 0.18 * (n - 0.5)) * mix(0.36, 1.0, k), 1.05 - 0.15 * k)
        }
        "Slate" => {
            let n = fbm2(uv, 3, 9, 6, 2);
            let s = (n * 9.0).fract();
            let n2 = fbm(uv, 20, 4, 8);
            tx((n * 9.0).floor() * 1.6 + smooth(0.0, 0.25, s) * 1.6 + n2 * 1.4, 0.72 + 0.22 * n + 0.12 * n2, 0.85 + 0.25 * n2)
        }
        "Marble" => {
            let w = fbm(uv, 3, 5, 2) * 0.55;
            let v = |f: i32, s: u32| {
                let n = fbm(uv + Vec2::splat(w), f, 4, s);
                1.0 - smooth(0.0, 0.055, (n - 0.5).abs())
            };
            let vein = (v(2, 5) * 0.75 + v(5, 9) * 0.3).min(1.0);
            let c = Vec3::ONE.lerp(Vec3::new(0.52, 0.54, 0.58), vein * 0.75) * (0.94 + 0.06 * fbm(uv, 4, 3, 1));
            Tx { h: 0.0, c, r: 0.85 + 0.5 * vein, m: 1.0 }
        }
        "Granite" => {
            let (_, _, a) = cells(uv, 70, 1.0, 1);
            let (_, _, b) = cells(uv, 110, 1.0, 5);
            let v = 0.58 + 0.28 * a + 0.2 * b - if a < 0.12 { 0.32 } else { 0.0 };
            tx(b * 0.15, v, 0.8 + 0.4 * b)
        }
        "Grass" => {
            let n = fbm(uv, 5, 5, 1);
            // Short blades leaning in random directions: the tallest of a few jittered strokes wins.
            let mut best = 0.0f32;
            for (k, per) in [(0u32, 46i32), (1, 58), (2, 70)] {
                let p = uv * per as f32;
                let c = p.floor();
                for y in -1..=1 {
                    for x in -1..=1 {
                        let (cx, cy) = (c.x as i32 + x, c.y as i32 + y);
                        let h = |s: u32| hash(cx.rem_euclid(per), cy.rem_euclid(per), s + k * 50);
                        let o = Vec2::new(cx as f32 + h(1), cy as f32 + h(2));
                        let dir = Vec2::from_angle(h(3) * std::f32::consts::TAU);
                        let q = p - o;
                        let t = (q.dot(dir) / 0.95).clamp(0.0, 1.0);
                        let d = (q - dir * t * 0.95).length();
                        let w = 0.17 * (1.0 - t * 0.8);
                        best = best.max(smooth(w, w * 0.2, d) * (0.45 + 0.55 * t) * (0.6 + 0.4 * h(4)));
                    }
                }
            }
            let c = Vec3::new(0.56, 0.62, 0.50).lerp(Vec3::new(1.0, 0.98, 0.80), best) * (0.70 + 0.5 * n);
            Tx { h: best * 4.0, c: c.min(Vec3::ONE), r: 1.0, m: 1.0 }
        }
        "Ground" => {
            let n = fbm(uv, 7, 6, 1);
            let (d, _, id) = cells(uv, 22, 0.9, 2);
            let peb = if id > 0.6 { smooth(0.36, 0.2, d) } else { 0.0 };
            tx(n * 6.0 + peb * 4.0, 0.55 + 0.45 * n + peb * 0.16, 1.0)
        }
        "Sand" => {
            let w = fbm(uv, 4, 3, 1);
            let rip = ((uv.y * 12.0 + w * 3.4) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let g = fbm(uv, 170, 1, 3);
            tx(rip * 3.2 + g * 1.5, 0.80 + 0.10 * rip + 0.12 * (g - 0.3), 1.0)
        }
        "Snow" => {
            let n = fbm(uv, 4, 5, 1);
            let g = fbm(uv, 180, 1, 2);
            Tx { h: n * 8.0 + g * 1.1, c: Vec3::new(0.93, 0.96, 1.0) * (0.92 + 0.08 * n), r: 0.85 + 0.3 * g, m: 1.0 }
        }
        "Ice" => {
            let w = fbm(uv, 4, 4, 3) * 0.22;
            let (a, b, _) = cells(uv + Vec2::splat(w), 4, 1.0, 2);
            let crack = smooth(0.035, 0.0, b - a);
            let n = fbm(uv, 5, 5, 6);
            Tx { h: -crack * 1.6, c: Vec3::new(0.86, 0.95, 1.0) * (0.82 + 0.18 * n) + crack * 0.12, r: 0.7 + 0.9 * n, m: 1.0 }
        }
        "Fabric" => {
            let p = uv * 64.0;
            let c = p.floor();
            let f = p - c - 0.5;
            let over = (c.x as i32 + c.y as i32) & 1 == 0;
            let (a, b) = if over { (f.y, f.x) } else { (f.x, f.y) };
            let h = (1.0 - (a * 2.0).powi(2)).max(0.0).sqrt() * (1.0 - b * b * 1.6);
            let n = fbm(uv, 8, 4, 1);
            tx(h * 3.0, 0.66 + 0.26 * h + 0.14 * (n - 0.5), 1.0)
        }
        "Glass" => tx(0.0, 1.0, 1.0),
        "SmoothPlastic" | "Neon" | "Water" => tx(0.0, 1.0, 1.0),
        _ => tx(0.0, 1.0, 1.0),
    }
}

pub struct MaterialTex {
    /// sRGB colour, mip chain from full size down to 1x1.
    pub color: Vec<Vec<u8>>,
    /// Normal xy, roughness multiplier, metal multiplier.
    pub normal: Vec<Vec<u8>>,
}
pub fn material_textures(size: u32) -> Vec<MaterialTex> {
    crate::types::MATERIALS
        .par_iter()
        .map(|name| {
            let n = size as usize;
            let t: Vec<Tx> = (0..n * n)
                .into_par_iter()
                .map(|i| material(name, Vec2::new((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / size as f32))
                .collect();
            let mut color = Vec::with_capacity(n * n * 4);
            let mut normal = Vec::with_capacity(n * n * 4);
            let k = size as f32 / 512.0;
            for y in 0..n {
                for x in 0..n {
                    let at = |x: usize, y: usize| t[(y % n) * n + x % n].h;
                    let dx = (at(x + 1, y) - at(x + n - 1, y)) * 0.18 * k;
                    let dy = (at(x, y + 1) - at(x, y + n - 1)) * 0.18 * k;
                    let nn = Vec3::new(-dx, -dy, 1.0).normalize();
                    let s = &t[y * n + x];
                    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    color.extend([q(s.c.x), q(s.c.y), q(s.c.z), 255]);
                    normal.extend([q(nn.x * 0.5 + 0.5), q(nn.y * 0.5 + 0.5), q((s.r - 0.4) / 1.2), q(s.m)]);
                }
            }
            MaterialTex { color: mips(color, size, true), normal: mips(normal, size, false) }
        })
        .collect()
}
fn mips(base: Vec<u8>, size: u32, srgb: bool) -> Vec<Vec<u8>> {
    let mut img = RgbaImage::from_raw(size, size, base).unwrap();
    let mut out = vec![];
    while img.width() > 1 {
        let next = half(&img, srgb);
        out.push(img.into_raw());
        img = next;
    }
    out.push(img.into_raw());
    out
}
/// Halves an image, averaging light rather than sRGB numbers and ignoring invisible pixels' colour.
pub fn half(img: &RgbaImage, srgb: bool) -> RgbaImage {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)));
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
    let (sx, sy) = (img.width() / w, img.height() / h);
    RgbaImage::from_fn(w, h, |x, y| {
        let mut c = [0.0f32; 4];
        let mut wa = 0.0;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let p = img.get_pixel((x * sx + dx).min(img.width() - 1), (y * sy + dy).min(img.height() - 1));
            let a = if srgb { p[3] as f32 / 255.0 + 1e-3 } else { 1.0 };
            for i in 0..3 {
                c[i] += a * if srgb { lut[p[i] as usize] } else { p[i] as f32 / 255.0 };
            }
            c[3] += p[3] as f32;
            wa += a;
        }
        let q = |v: f32| ((if srgb { (v / wa).powf(1.0 / 2.2) } else { v / wa }) * 255.0 + 0.5) as u8;
        Rgba([q(c[0]), q(c[1]), q(c[2]), (c[3] / 4.0 + 0.5) as u8])
    })
}

fn over(dst: &mut [f32; 4], c: Vec3, a: f32) {
    let a = a.clamp(0.0, 1.0);
    let out = a + dst[3] * (1.0 - a);
    if out > 0.0 {
        for i in 0..3 {
            dst[i] = (c[i] * a + dst[i] * dst[3] * (1.0 - a)) / out;
        }
    }
    dst[3] = out;
}
fn paint(size: u32, f: impl Fn(Vec2, f32, &mut [f32; 4]) + Sync) -> RgbaImage {
    let px = 2.0 / size as f32;
    let data: Vec<u8> = (0..size * size)
        .into_par_iter()
        .flat_map_iter(|i| {
            let p = Vec2::new((i % size) as f32 + 0.5, (i / size) as f32 + 0.5) * px - 1.0;
            let mut c = [0.0; 4];
            f(p, px, &mut c);
            c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        })
        .collect();
    RgbaImage::from_raw(size, size, data).unwrap()
}
fn rounded(p: Vec2, half: f32, r: f32) -> f32 {
    let q = p.abs() - Vec2::splat(half - r);
    q.max(Vec2::ZERO).length() + q.max_element().min(0.0) - r
}

/// The ThreeLua mark: a lit moon whose shadow side holds a 3.
fn logo(size: u32, plate: bool) -> RgbaImage {
    let font = fontdue::Font::from_bytes(include_bytes!("../assets/fonts/Montserrat_900Black.ttf") as &[u8], Default::default())
        .expect("bundled font");
    let scale = if plate { 0.74 } else { 0.97 };
    let px_size = size as f32 * 0.74 * scale;
    let (m, glyph) = font.rasterize('3', px_size);
    let gc = Vec2::new(size as f32 * (0.5 + 0.085 * scale), size as f32 * 0.5);
    let o = gc - Vec2::new(m.width as f32, m.height as f32) * 0.5;
    paint(size, |p, px, c| {
        let aa = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
        if plate {
            let k = p.y * 0.5 + 0.5;
            over(c, Vec3::new(0.137, 0.157, 0.184).lerp(Vec3::new(0.071, 0.082, 0.098), k), aa(rounded(p, 0.98, 0.42)));
        }
        let q = p / scale;
        let d = q.length() - 0.98;
        let disc = aa(d * scale);
        if disc <= 0.0 {
            return;
        }
        // Dark side.
        over(c, Vec3::new(0.184, 0.208, 0.239), disc);
        // Lit crescent with a few craters.
        let bite = (q - Vec2::new(0.34, -0.10)).length() - 0.86;
        let lit = aa(-bite * scale) * disc;
        let mut s = Vec3::new(1.0, 0.875, 0.56).lerp(Vec3::new(0.97, 0.74, 0.36), smooth(-0.9, 0.9, q.y));
        for (x, y, r) in [(-0.74, -0.14, 0.10), (-0.60, 0.34, 0.075), (-0.52, -0.56, 0.065), (-0.79, 0.16, 0.045), (-0.28, 0.76, 0.06)] {
            let e = (q - Vec2::new(x, y)).length() - r;
            s = s.lerp(Vec3::new(0.86, 0.62, 0.27), aa(e * scale) * 0.75);
        }
        over(c, s, lit);
        let g = (p * 0.5 + 0.5) * size as f32 - o;
        let (gx, gy) = (g.x.floor(), g.y.floor());
        if gx >= 0.0 && gy >= 0.0 && (gx as usize) < m.width && (gy as usize) < m.height {
            over(c, Vec3::new(1.0, 0.985, 0.95), glyph[gy as usize * m.width + gx as usize] as f32 / 255.0);
        }
    })
}

pub fn builtin(name: &str) -> Option<RgbaImage> {
    Some(match name {
        "logo" => logo(512, false),
        "icon" => logo(512, true),
        "moon" => paint(512, |p, px, c| {
            let d = p.length();
            let n = fbm(p * 0.5 + 0.5, 4, 5, 3);
            let m = smooth(0.42, 0.62, fbm(p * 0.5 + 0.5, 3, 4, 8));
            let mut v = 0.95 - 0.28 * m + 0.14 * (n - 0.5) - 0.18 * smooth(0.6, 1.0, d);
            let (a, _, id) = cells(p * 0.5 + 0.5, 9, 0.9, 4);
            if id > 0.55 {
                v += 0.10 * smooth(0.34, 0.28, a) - 0.18 * smooth(0.28, 0.2, a);
            }
            over(c, Vec3::new(1.0, 0.975, 0.91) * v, (0.5 - (d - 0.97) / px).clamp(0.0, 1.0));
        }),
        // The default character's face.
        "face" => paint(256, |p, px, c| {
            let aa = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
            let ink = Vec3::new(0.10, 0.11, 0.13);
            for x in [-0.34f32, 0.34] {
                let e = (p - Vec2::new(x, -0.14)) / Vec2::new(0.105, 0.17);
                over(c, ink, aa((e.length() - 1.0) * 0.12));
                over(c, Vec3::ONE, aa((p - Vec2::new(x + 0.035, -0.21)).length() - 0.035));
            }
            let m = p - Vec2::new(0.0, 0.08);
            let ang = m.y.atan2(m.x);
            let arc = if (0.55..2.59).contains(&ang) {
                (m.length() - 0.42).abs() - 0.038
            } else {
                let end = Vec2::new(0.42 * 0.55f32.cos() * m.x.signum(), 0.42 * 0.55f32.sin());
                (m - end).length() - 0.038
            };
            over(c, ink, aa(arc));
        }),
        "checker" => paint(256, |p, _, c| {
            let q = ((p * 0.5 + 0.5) * 8.0).floor();
            let v = if (q.x + q.y) as i32 & 1 == 0 { 0.92 } else { 0.72 };
            over(c, Vec3::splat(v), 1.0);
        }),
        "dot" => paint(128, |p, _, c| {
            let k = (1.0 - p.length()).max(0.0);
            over(c, Vec3::ONE, k * k * (3.0 - 2.0 * k));
        }),
        "spark" => paint(128, |p, _, c| {
            let r = p.length().max(1e-3);
            let star = (0.018 / (p.x.abs() * 1.0 + 0.012)).min(1.0) * (1.0 - p.y.abs()).max(0.0).powi(2)
                + (0.018 / (p.y.abs() * 1.0 + 0.012)).min(1.0) * (1.0 - p.x.abs()).max(0.0).powi(2);
            over(c, Vec3::ONE, (star * 0.6 + (1.0 - r).max(0.0).powi(4) * 1.2) * smooth(1.0, 0.85, r));
        }),
        "smoke" => paint(256, |p, _, c| {
            let n = fbm(p * 0.5 + 0.5, 4, 5, 21);
            let r = p.length() + (n - 0.5) * 0.7;
            over(c, Vec3::splat(0.82 + 0.18 * n), smooth(0.85, 0.1, r) * 0.75 * smooth(1.0, 0.8, p.length()));
        }),
        "star" => paint(256, |p, px, c| {
            // Five-pointed star by folding the plane.
            let (k1, k2) = (Vec2::new(0.809017, -0.587785), Vec2::new(-0.809017, -0.587785));
            let mut q = Vec2::new(p.x.abs(), -p.y);
            q -= 2.0 * k1.dot(q).max(0.0) * k1;
            q -= 2.0 * k2.dot(q).max(0.0) * k2;
            q.x = q.x.abs();
            q.y -= 0.9;
            let ba = Vec2::new(-k1.y, k1.x) * 0.5 - Vec2::new(0.0, 1.0);
            let h = (q.dot(ba) / ba.dot(ba)).clamp(0.0, 0.9);
            let d = (q - ba * h).length() * (q.y * ba.x - q.x * ba.y).signum();
            over(c, Vec3::ONE, (0.5 - (d - 0.05) / px).clamp(0.0, 1.0));
        }),
        "arrow" => paint(256, |p, px, c| {
            let head = (p.x.abs() * 0.8 + (p.y + 0.85) * -0.6).max(p.y - 0.0);
            let head = if p.y < -0.85 { 1.0 } else { head };
            let shaft = (p.x.abs() - 0.24).max((p.y - 0.4).abs() - 0.45);
            over(c, Vec3::ONE, (0.5 - head.min(shaft) / px).clamp(0.0, 1.0));
        }),
        _ => return None,
    })
}

/// Windows icon file with PNG-compressed sizes.
pub fn ico(img: &RgbaImage) -> Vec<u8> {
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut head = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut body: Vec<u8> = vec![];
    for s in sizes {
        let r = image::imageops::resize(img, s, s, image::imageops::FilterType::Lanczos3);
        let mut png = vec![];
        r.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).expect("encoding to memory");
        let b = (s % 256) as u8;
        head.extend([b, b, 0, 0, 1, 0, 32, 0]);
        head.extend((png.len() as u32).to_le_bytes());
        head.extend((6 + 16 * sizes.len() as u32 + body.len() as u32).to_le_bytes());
        body.extend(png);
    }
    head.extend(body);
    head
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The committed logo files come from the same drawing the engine uses.
    #[test]
    fn logo_files_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let (ico_file, png) = (dir.join("threelua.ico"), dir.join("logo.png"));
        let (i, l) = (super::ico(&super::builtin("icon").unwrap()), super::builtin("logo").unwrap());
        if std::env::var_os("THREELUA_DOCS").is_some() {
            std::fs::write(&ico_file, &i).unwrap();
            l.save(&png).unwrap();
        }
        assert!(std::fs::read(&ico_file).is_ok_and(|b| b == i), "run the tests once with THREELUA_DOCS=1");
        assert!(image::open(&png).is_ok_and(|p| p.to_rgba8() == l));
    }
    #[test]
    fn builtins_exist_and_materials_tile() {
        for b in BUILTIN {
            assert!(builtin(b).is_some(), "{b}");
        }
        for m in crate::types::MATERIALS {
            // Opposite edges continue into each other, so repeats have no seam.
            // The middle is an edge between cells, bricks or threads, just like the border.
            // Averaged, because cells and bricks have hard edges of their own everywhere.
            let step = |x: f32| {
                let d = |i: i32| {
                    let y = i as f32 / 256.0 + 0.003;
                    (material(m, Vec2::new(x + 0.0002, y)).c - material(m, Vec2::new((x - 0.0002).rem_euclid(1.0), y)).c).length()
                };
                (0..256).map(d).sum::<f32>() / 256.0
            };
            let (edge, inside) = (step(0.0), step(0.47).max(step(0.3)).max(step(0.5)));
            assert!(edge < inside + 0.06, "{m} has a seam: {edge} against {inside} elsewhere");
        }
    }
}
