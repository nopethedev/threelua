//! Turns laid-out UI nodes into quads.
use super::text::{font_index, Text, ATLAS};
use crate::dom::{Dom, Id, Instance};
use crate::schema::P;
use crate::types::*;
use crate::ui::{canvas_of, Node, Rect};
use glam::{Affine2, Vec2, Vec3, Vec4};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Quad {
    rect: [f32; 4],
    xf: [f32; 4],
    off: [f32; 4],
    uv: [f32; 4],
    c0: [f32; 4],
    c1: [f32; 4],
    shape: [f32; 4],
    clip: [f32; 4],
}
#[derive(Clone, PartialEq, Debug)]
pub enum Tex {
    Glyphs,
    Image(String),
}
/// What the pointer and keyboard are doing, for hover effects, carets and prompts.
#[derive(Clone, Default)]
pub struct UiState {
    pub hover: Option<Id>,
    pub down: Option<Id>,
    pub focus: Option<Id>,
    /// Centre of a proximity prompt in UI pixels, key, action, object, hold progress.
    pub prompt: Option<(Vec2, String, String, String, f32)>,
    pub time: f64,
    /// Shown in the top right corner.
    pub fps: Option<f32>,
}
pub struct Builder<'a> {
    pub text: &'a mut Text,
    pub quads: Vec<Quad>,
    /// Texture and number of quads, in drawing order. None works with any texture.
    pub runs: Vec<(Option<Tex>, u32)>,
    /// Physical pixels per UI pixel.
    pub k: f32,
}
#[derive(Clone, Copy)]
struct Place {
    xf: Affine2,
    clip: Rect,
    depth: f32,
}
fn col(c: Vec3, a: f32) -> Vec4 {
    c.extend(a.clamp(0.0, 1.0))
}

impl Builder<'_> {
    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, p: Place, r: Rect, kind: f32, uv: [f32; 4], c0: Vec4, c1: Vec4, shape: [f32; 3], tex: Option<Tex>) {
        if (c0.w <= 0.0 && c1.w <= 0.0) || r.size.x <= 0.0 || r.size.y <= 0.0 || p.clip.size.min_element() <= 0.0 {
            return;
        }
        let m = p.xf.matrix2;
        let t = p.xf.translation;
        let hi = p.clip.max();
        self.quads.push(Quad {
            rect: [r.min.x, r.min.y, r.size.x, r.size.y],
            xf: [m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y],
            off: [t.x, t.y, p.depth, kind],
            uv,
            c0: c0.into(),
            c1: c1.into(),
            shape: [shape[0], shape[1], shape[2], 0.0],
            clip: [p.clip.min.x, p.clip.min.y, hi.x, hi.y],
        });
        match self.runs.last_mut() {
            Some((t, n)) if *t == tex || tex.is_none() || t.is_none() => {
                *n += 1;
                if t.is_none() {
                    *t = tex;
                }
            }
            _ => self.runs.push((tex, 1)),
        }
    }
    fn fill(&mut self, p: Place, r: Rect, c: Vec4, radius: f32) {
        self.push(p, r, 0.0, [0.0; 4], c, c, [radius, 0.0, 0.0], None);
    }
    /// One line of text starting at a pen position on the baseline.
    fn line(&mut self, p: Place, f: u8, s: &str, size: f32, at: Vec2, c: Vec4) -> f32 {
        let px = size * self.k;
        let mut x = 0.0;
        let mut prev = None;
        // Sharp text needs whole pixels; rotated text cannot have them anyway.
        let upright = p.xf.matrix2 == glam::Mat2::IDENTITY;
        for ch in s.chars() {
            let (g, adv) = self.text.glyph(f, ch, prev, px);
            if let Some(g) = g.filter(|g| g.size[0] > 0) {
                let mut o = at * self.k + Vec2::new(x, 0.0) + g.off;
                if upright {
                    o = o.round();
                }
                let sz = Vec2::new(g.size[0] as f32, g.size[1] as f32);
                let a = ATLAS as f32;
                let uv0 = Vec2::new(g.at[0] as f32, g.at[1] as f32) / a;
                let uv1 = uv0 + sz / a;
                let r = Rect::new(o / self.k, sz / self.k);
                self.push(p, r, 2.0, [uv0.x, uv0.y, uv1.x, uv1.y], c, c, [0.0; 3], Some(Tex::Glyphs));
            }
            x += adv;
            prev = Some(ch);
        }
        x / self.k
    }
    fn text_node(&mut self, p: Place, n: &Node, i: &Instance, st: &UiState, pad: Vec4) {
        let f = font_index(i.en(P::Font));
        let mut s = i.str(P::Text).to_string();
        let mut c = col(i.vec3(P::TextColor3), 1.0 - i.num(P::TextTransparency));
        let focused = st.focus == Some(n.id);
        if i.class.name == "TextBox" && s.is_empty() && !focused {
            s = i.str(P::PlaceholderText).to_string();
            c = col(i.vec3(P::PlaceholderColor3), 1.0 - i.num(P::TextTransparency));
        }
        if s.is_empty() && !focused {
            return;
        }
        let r = Rect::new(n.rect.min + Vec2::new(pad.x, pad.y), (n.rect.size - Vec2::new(pad.x + pad.z, pad.y + pad.w)).max(Vec2::ZERO));
        let wrapped = i.bool(P::TextWrapped) && i.class.name != "TextBox";
        let size = if i.bool(P::TextScaled) {
            self.text.fit(f, &s, r.size, wrapped)
        } else {
            i.num(P::TextSize).clamp(1.0, 400.0) * n.scale
        };
        let lines = self.text.wrap(f, &s, wrapped.then_some(r.size.x / size));
        let (asc, lh) = self.text.metrics(f);
        let h = lines.len() as f32 * lh * size;
        let y0 = r.min.y
            + match i.en(P::TextYAlignment) {
                "Top" => 0.0,
                "Bottom" => r.size.y - h,
                _ => (r.size.y - h) * 0.5,
            };
        let stroke = col(i.vec3(P::TextStrokeColor3), (1.0 - i.num(P::TextStrokeTransparency)) * c.w);
        let mut end = Vec2::ZERO;
        for (k, l) in lines.iter().enumerate() {
            let w = self.text.width(f, l.trim_end()) * size;
            let mut x = match i.en(P::TextXAlignment) {
                "Left" => 0.0,
                "Right" => r.size.x - w,
                _ => (r.size.x - w) * 0.5,
            };
            if i.class.name == "TextBox" && w > r.size.x {
                // Keep the end of long input in view.
                x = r.size.x - w;
            }
            let at = Vec2::new(r.min.x + x, y0 + (k as f32 * lh + asc) * size);
            if stroke.w > 0.0 {
                let o = (size * 0.055).clamp(1.0, 5.0);
                for a in 0..8 {
                    let d = Vec2::from_angle(a as f32 * std::f32::consts::FRAC_PI_4) * o;
                    self.line(p, f, l, size, at + d, stroke);
                }
            }
            self.line(p, f, l, size, at, c);
            end = Vec2::new(at.x + self.text.width(f, l) * size, at.y);
        }
        if focused && st.time.fract() < 0.55 {
            self.fill(p, Rect::new(Vec2::new(end.x + 1.0, end.y - asc * size * 0.92), Vec2::new(2.0, size * 1.05)), c, 0.0);
        }
    }
    fn image_node(&mut self, p: Place, n: &Node, i: &Instance, radius: f32, dim: f32, size_of: &mut dyn FnMut(&str) -> Vec2) {
        let path = i.str(P::Image);
        if path.is_empty() {
            return;
        }
        let c = col(i.vec3(P::ImageColor3) * dim, 1.0 - i.num(P::ImageTransparency));
        let t = size_of(&path).max(Vec2::ONE);
        let mut r = n.rect;
        let mut uv = [0.0, 0.0, 1.0, 1.0];
        match i.en(P::ScaleType) {
            "Fit" => {
                let k = (r.size / t).min_element();
                r = Rect::new(r.center() - t * k * 0.5, t * k);
            }
            "Crop" => {
                let k = (r.size / t).max_element();
                let u = r.size / (t * k);
                let o = (1.0 - u) * 0.5;
                uv = [o.x, o.y, o.x + u.x, o.y + u.y];
            }
            "Tile" => {
                let ts = i.udim2(P::TileSize).px(r.size).max(Vec2::ONE);
                uv = [0.0, 0.0, r.size.x / ts.x, r.size.y / ts.y];
            }
            _ => {}
        }
        self.push(p, r, 1.0, uv, c, c, [radius, 0.0, 0.0], Some(Tex::Image(path.to_string())));
    }

    pub fn nodes(&mut self, dom: &Dom, nodes: &[Node], st: &UiState, size_of: &mut dyn FnMut(&str) -> Vec2) {
        // Scroll bars belong on top of the frame's content, which comes later in the list.
        let mut bars: Vec<(Id, Place, Rect, f32)> = vec![];
        for n in nodes {
            while let Some(b) = bars.last() {
                if dom.is_descendant(n.id, b.0) {
                    break;
                }
                let b = bars.pop().unwrap();
                self.fill(b.1, b.2, Vec4::new(0.45, 0.46, 0.48, 0.85), b.3);
            }
            let Some(i) = dom.get(n.id) else { continue };
            let p = Place { xf: n.xf, clip: n.clip, depth: n.depth.unwrap_or(-1.0) };
            let mut dim = 1.0;
            if i.try_get(P::AutoButtonColor).is_some() && i.bool(P::AutoButtonColor) && st.hover == Some(n.id) {
                dim = if st.down == Some(n.id) { 0.78 } else { 0.9 };
            }
            let (mut radius, mut grad, mut strokes, mut pad) = (0.0, None, vec![], Vec4::ZERO);
            for c in &i.children {
                let Some(c) = dom.get(*c) else { continue };
                match c.class.name {
                    "UICorner" => {
                        let u = c.udim(P::CornerRadius);
                        radius = (u.scale * n.rect.size.min_element() + u.offset * n.scale).max(0.0);
                    }
                    "UIGradient" => grad = Some(c),
                    "UIStroke" => strokes.push(c),
                    "UIPadding" => {
                        let px = |p: P, s: f32| {
                            let u = c.udim(p);
                            u.scale * s + u.offset * n.scale
                        };
                        let s = n.rect.size;
                        pad = Vec4::new(px(P::PaddingLeft, s.x), px(P::PaddingTop, s.y), px(P::PaddingRight, s.x), px(P::PaddingBottom, s.y));
                    }
                    _ => {}
                }
            }
            let bg = i.vec3(P::BackgroundColor3) * dim;
            let a = 1.0 - i.num(P::BackgroundTransparency);
            if a > 0.0 {
                let (mut c0, mut c1, mut ang) = (bg, bg, 0.0);
                if let Some(Value::ColorSeq(s)) = grad.map(|g| g.get(P::ColorSequence)) {
                    c0 *= sample_color(s, 0.0);
                    c1 *= sample_color(s, 1.0);
                    ang = grad.unwrap().num(P::Rotation).to_radians();
                }
                self.push(p, n.rect, 0.0, [0.0; 4], col(c0, a), col(c1, a), [radius, 0.0, ang], None);
            }
            if i.try_get(P::ImageColor3).is_some() {
                self.image_node(p, n, i, radius, dim, size_of);
            }
            if i.try_get(P::TextColor3).is_some() {
                self.text_node(p, n, i, st, pad);
            }
            for s in strokes {
                let c = col(s.vec3(P::Color), 1.0 - s.num(P::Transparency));
                let t = s.num(P::Thickness) * n.scale;
                if t > 0.0 {
                    self.push(p, n.rect, 0.0, [0.0; 4], c, c, [radius, t, 0.0], None);
                }
            }
            if i.is_a("ScrollingFrame") {
                let full = canvas_of(i, n.rect.size, n.scale);
                let t = i.num(P::ScrollBarThickness) * n.scale;
                let pos = i.vec2(P::CanvasPosition);
                if t > 0.0 && full.y > n.rect.size.y + 0.5 {
                    let h = (n.rect.size.y / full.y * n.rect.size.y).max(t * 2.0);
                    let y = pos.y / (full.y - n.rect.size.y) * (n.rect.size.y - h);
                    bars.push((n.id, p, Rect::new(Vec2::new(n.rect.max().x - t - 2.0, n.rect.min.y + y), Vec2::new(t, h)), t * 0.5));
                }
            }
        }
        while let Some(b) = bars.pop() {
            self.fill(b.1, b.2, Vec4::new(0.45, 0.46, 0.48, 0.85), b.3);
        }
    }
    pub fn fps(&mut self, st: &UiState, canvas: Vec2) {
        let Some(fps) = st.fps else { return };
        let p = Place { xf: Affine2::IDENTITY, clip: Rect::new(Vec2::ZERO, canvas), depth: -1.0 };
        let (f, t) = (font_index("MontserratBold"), format!("{fps:.0} fps"));
        let w = self.text.width(f, &t) * 18.0 + 20.0;
        let r = Rect::new(Vec2::new(canvas.x - w - 12.0, 12.0), Vec2::new(w, 30.0));
        self.fill(p, r, Vec4::new(0.07, 0.08, 0.09, 0.7), 8.0);
        self.line(p, f, &t, 18.0, Vec2::new(r.min.x + 10.0, r.center().y + 6.5), Vec4::ONE);
    }
    pub fn prompt(&mut self, st: &UiState, canvas: Vec2) {
        let Some((at, key, action, object, hold)) = &st.prompt else { return };
        let p = Place { xf: Affine2::IDENTITY, clip: Rect::new(Vec2::ZERO, canvas), depth: -1.0 };
        let (bold, body) = (font_index("MontserratBold"), font_index("Inter"));
        let two = !object.is_empty();
        let w = (self.text.width(bold, action) * 22.0).max(if two { self.text.width(body, object) * 16.0 } else { 0.0 });
        let kw = (self.text.width(bold, key) * 22.0 + 24.0).max(44.0);
        let size = Vec2::new(kw + w + 42.0, 64.0);
        let r = Rect::new((*at - size * 0.5).round(), size);
        self.fill(p, r, Vec4::new(0.07, 0.08, 0.09, 0.82), 14.0);
        let kr = Rect::new(r.min + Vec2::new(10.0, 10.0), Vec2::new(kw, 44.0));
        self.fill(p, kr, Vec4::new(0.97, 0.97, 0.95, 1.0), 9.0);
        if *hold > 0.0 {
            let clip = Rect::new(kr.min, Vec2::new(kw * hold.min(1.0), 44.0));
            self.fill(Place { clip, ..p }, kr, Vec4::new(0.96, 0.75, 0.32, 1.0), 9.0);
        }
        let kx = kr.center().x - self.text.width(bold, key) * 11.0;
        self.line(p, bold, key, 22.0, Vec2::new(kx, kr.center().y + 8.0), Vec4::new(0.1, 0.11, 0.12, 1.0));
        let x = kr.max().x + 14.0;
        if two {
            self.line(p, body, object, 16.0, Vec2::new(x, r.min.y + 25.0), Vec4::new(0.72, 0.74, 0.76, 1.0));
            self.line(p, bold, action, 22.0, Vec2::new(x, r.min.y + 49.0), Vec4::ONE);
        } else {
            self.line(p, bold, action, 22.0, Vec2::new(x, r.center().y + 8.0), Vec4::ONE);
        }
    }
}
