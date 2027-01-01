//! Font loading, glyph cache and line breaking.
use fontdue::Font;
use glam::Vec2;
use std::collections::HashMap;

const FILES: [&[u8]; 7] = [
    include_bytes!("../../assets/fonts/Montserrat_500Medium.ttf"),
    include_bytes!("../../assets/fonts/Montserrat_700Bold.ttf"),
    include_bytes!("../../assets/fonts/Montserrat_900Black.ttf"),
    include_bytes!("../../assets/fonts/Inter_400Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter_600SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Fredoka_600SemiBold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono_400Regular.ttf"),
];
pub const ATLAS: u32 = 2048;

#[derive(Clone, Copy)]
pub struct Glyph {
    /// Pixels in the atlas.
    pub at: [u32; 2],
    pub size: [u32; 2],
    /// Offset of the bitmap's top left from the pen on the baseline.
    pub off: Vec2,
}
pub struct Text {
    fonts: Vec<Option<Font>>,
    cache: HashMap<(u8, char, u16), Glyph>,
    fits: HashMap<(u8, [u16; 2], String), f32>,
    pen: [u32; 3],
    /// New bitmaps to copy into the atlas texture: position, size, coverage.
    pub uploads: Vec<([u32; 2], [u32; 2], Vec<u8>)>,
    /// The atlas ran out of room and started over, so this frame's glyphs must be laid out again.
    pub reset: bool,
}
impl Default for Text {
    fn default() -> Self {
        Text {
            fonts: FILES.iter().map(|_| None).collect(),
            cache: HashMap::new(),
            fits: HashMap::new(),
            pen: [1, 1, 0],
            uploads: vec![],
            reset: false,
        }
    }
}
pub fn font_index(name: &str) -> u8 {
    let list = crate::types::ENUMS.iter().find(|e| e.0 == "Font").unwrap().1;
    list.iter().position(|n| *n == name).unwrap_or(0) as u8
}
impl Text {
    fn font(&mut self, f: u8) -> &Font {
        let i = f as usize % FILES.len();
        self.fonts[i].get_or_insert_with(|| Font::from_bytes(FILES[i], Default::default()).expect("bundled font"))
    }
    /// The font that has the character, falling back to Inter.
    fn pick(&mut self, f: u8, c: char) -> u8 {
        if self.font(f).lookup_glyph_index(c) != 0 { f } else { 3 }
    }
    fn advance(&mut self, f: u8, c: char, prev: Option<char>) -> f32 {
        let c = if c == '\t' { ' ' } else { c };
        let g = self.pick(f, c);
        let font = self.font(g);
        let k = prev.and_then(|p| font.horizontal_kern(p, c, 100.0)).unwrap_or(0.0);
        (font.metrics(c, 100.0).advance_width + k) / 100.0
    }
    /// Width of a line at size 1.
    pub fn width(&mut self, f: u8, s: &str) -> f32 {
        let mut prev = None;
        s.chars()
            .map(|c| {
                let a = self.advance(f, c, prev);
                prev = Some(c);
                a
            })
            .sum()
    }
    /// Ascent and line height at size 1.
    pub fn metrics(&mut self, f: u8) -> (f32, f32) {
        let m = self.font(f).horizontal_line_metrics(1.0).unwrap();
        // Centre capitals optically in a 1.2 em line.
        let cap = self.font(f).metrics('H', 100.0).height as f32 / 100.0;
        let _ = m;
        (0.6 + cap * 0.5, 1.2)
    }
    /// Splits text into lines no wider than `max` (at size 1).
    pub fn wrap(&mut self, f: u8, s: &str, max: Option<f32>) -> Vec<String> {
        let mut out = vec![];
        for para in s.split('\n') {
            let para = para.trim_end_matches('\r');
            let Some(max) = max else {
                out.push(para.to_string());
                continue;
            };
            let mut line = String::new();
            let mut w = 0.0;
            for word in para.split_inclusive(' ') {
                let ww = self.width(f, word);
                let bare = self.width(f, word.trim_end());
                if w > 0.0 && w + bare > max + 1e-3 {
                    out.push(std::mem::take(&mut line));
                    w = 0.0;
                }
                if bare > max {
                    // A single word wider than the box breaks anywhere.
                    for c in word.chars() {
                        let a = self.advance(f, c, None);
                        if w + a > max && !line.is_empty() {
                            out.push(std::mem::take(&mut line));
                            w = 0.0;
                        }
                        line.push(c);
                        w += a;
                    }
                } else {
                    line.push_str(word);
                    w += ww;
                }
            }
            out.push(line);
        }
        out
    }
    /// Largest size at which the text fits the box.
    pub fn fit(&mut self, f: u8, s: &str, size: Vec2, wrap: bool) -> f32 {
        let key = (f, [size.x.min(65535.0) as u16, size.y.min(65535.0) as u16], s.to_string());
        if let Some(v) = self.fits.get(&key) {
            return *v;
        }
        let (mut lo, mut hi) = (1.0f32, size.y.clamp(1.0, 400.0));
        for _ in 0..10 {
            let mid = (lo + hi) * 0.5;
            let max = size.x / mid;
            let lines = self.wrap(f, s, wrap.then_some(max));
            let longest_word = s.split_whitespace().map(|w| self.width(f, w)).fold(0.0, f32::max);
            let ok = lines.len() as f32 * 1.2 * mid <= size.y * 1.02
                && longest_word <= max
                && lines.iter().all(|l| self.width(f, l.trim_end()) <= max + 1e-3);
            if ok { lo = mid } else { hi = mid }
        }
        if self.fits.len() > 4000 {
            self.fits.clear();
        }
        self.fits.insert(key, lo);
        lo
    }
    /// Glyph bitmap at a size in physical pixels, and its advance in pixels.
    pub fn glyph(&mut self, f: u8, c: char, prev: Option<char>, px: f32) -> (Option<Glyph>, f32) {
        let adv = self.advance(f, c, prev) * px;
        if c.is_whitespace() {
            return (None, adv);
        }
        let f = self.pick(f, c);
        // Quarter-pixel steps keep the cache small while text animates.
        let q = (px.clamp(4.0, 500.0) * 4.0).round() as u16;
        let real = q as f32 / 4.0;
        if !self.cache.contains_key(&(f, c, q)) {
            let (m, bits) = self.font(f).rasterize(c, real);
            let (w, h) = (m.width as u32, m.height as u32);
            if self.pen[0] + w + 1 > ATLAS {
                self.pen = [1, self.pen[1] + self.pen[2] + 1, 0];
            }
            if self.pen[1] + h + 1 > ATLAS {
                self.cache.clear();
                self.uploads.clear();
                self.pen = [1, 1, 0];
                self.reset = true;
            }
            let at = [self.pen[0], self.pen[1]];
            self.pen[0] += w + 1;
            self.pen[2] = self.pen[2].max(h);
            if w > 0 && h > 0 {
                self.uploads.push((at, [w, h], bits));
            }
            let off = Vec2::new(m.xmin as f32, -(m.ymin as f32) - m.height as f32);
            self.cache.insert((f, c, q), Glyph { at, size: [w, h], off });
        }
        (self.cache.get(&(f, c, q)).copied(), adv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapping_and_fitting() {
        let mut t = Text::default();
        let w = t.width(0, "hello");
        let l = t.wrap(0, "hello world again", Some(w * 1.6));
        assert_eq!(l, ["hello ", "world ", "again"]);
        let s = t.fit(0, "Play", Vec2::new(300.0, 60.0), true);
        assert!((45.0..52.0).contains(&s), "{s}");
        assert!(t.wrap(0, "aaaaaaaaaaaaaaaaaaaa", Some(3.0)).len() > 1);
        assert!(t.glyph(0, 'A', None, 32.0).0.is_some());
    }
}
