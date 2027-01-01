//! Lays out UI instances. Used for drawing, for mouse hits and by the editor's UI tools.
//!
//! One UI pixel is 1/1080 of the screen height, so offsets look the same at 720p and 4K.
use crate::dom::{Dom, Id, Instance};
use crate::schema::P;
use crate::types::*;
use glam::{Affine2, Mat4, Vec2, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub size: Vec2,
}
impl Rect {
    pub fn new(min: Vec2, size: Vec2) -> Self {
        Rect { min, size }
    }
    pub fn max(&self) -> Vec2 {
        self.min + self.size
    }
    pub fn center(&self) -> Vec2 {
        self.min + self.size * 0.5
    }
    pub fn contains(&self, p: Vec2) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max()).all()
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let lo = self.min.max(o.min);
        let hi = self.max().min(o.max());
        Rect::new(lo, (hi - lo).max(Vec2::ZERO))
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    /// Before rotation.
    pub rect: Rect,
    /// Rect this node's Position and Size are relative to.
    pub parent_rect: Rect,
    /// Rotation around ancestors' centres, applied to `rect`.
    pub xf: Affine2,
    pub clip: Rect,
    /// Accumulated UIScale, applied to offsets and text.
    pub scale: f32,
    /// Depth-buffer value to test against for world UI, or None when always on top.
    pub depth: Option<f32>,
    pub billboard: bool,
    /// Position is decided by a list or grid layout.
    pub managed: bool,
}
impl Node {
    pub fn hit(&self, p: Vec2) -> bool {
        self.clip.contains(p) && self.rect.contains(self.xf.inverse().transform_point2(p))
    }
}

/// What the layout needs to know about the camera to place billboards.
#[derive(Clone, Copy)]
pub struct View {
    pub view_proj: Mat4,
    pub pos: Vec3,
    pub fov_y: f32,
    pub look: Vec3,
}

pub fn canvas_size(px: Vec2) -> Vec2 {
    Vec2::new(px.x / px.y.max(1.0) * 1080.0, 1080.0)
}

pub fn layout(dom: &Dom, scene: Id, canvas: Vec2, view: Option<View>) -> Vec<Node> {
    let full = Rect::new(Vec2::ZERO, canvas);
    let mut screens: Vec<(f32, Id)> = vec![];
    let mut boards: Vec<(f32, Id, Vec3)> = vec![];
    let mut visit = |id: Id, i: &Instance| {
        let Some(pid) = i.parent else { return };
        let p = dom.get(pid);
        if i.is_a("ScreenGui") {
            if i.bool(P::Enabled) {
                screens.push((i.num(P::DisplayOrder), id));
            }
        } else if i.is_a("BillboardGui") || (i.is_a("GuiObject") && p.is_some_and(|p| p.is_a("BasePart") || p.is_a("Attachment"))) {
            let on = if i.is_a("GuiObject") { i.bool(P::Visible) } else { i.bool(P::Enabled) };
            if let (true, Some(v), Some(c)) = (on, view, dom.world_cframe(pid)) {
                let off = if i.is_a("BillboardGui") {
                    i.vec3(P::StudsOffset)
                } else {
                    Vec3::Y * (p.map(|p| p.vec3(P::Size).y * 0.5).unwrap_or(0.0) + 1.2)
                };
                let at = c.pos + off;
                let d = (at - v.pos).length();
                let max = if i.is_a("BillboardGui") { i.num(P::MaxDistance) } else { 150.0 };
                if d < max && (at - v.pos).dot(v.look) > 0.1 {
                    boards.push((d, id, at));
                }
            }
        } else if i.is_a("GuiObject") && p.is_some_and(|p| !p.is_a("GuiObject") && !p.is_a("LayerCollector")) {
            screens.push((0.0, id));
        }
    };
    dom.walk(scene, &mut visit);
    dom.walk(dom.global, &mut visit);
    screens.sort_by(|a, b| a.0.total_cmp(&b.0));
    boards.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![];
    let base = Ctx { clip: full, xf: Affine2::IDENTITY, scale: 1.0, depth: None, billboard: false };
    for (dist, id, at) in boards {
        let v = view.unwrap();
        let clip = v.view_proj * at.extend(1.0);
        if clip.w <= 0.0 {
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        let c = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * canvas;
        let i = dom.get(id).unwrap();
        let ppu = canvas.y / (2.0 * (v.fov_y * 0.5).tan() * dist.max(0.1));
        let on_top = i.is_a("BillboardGui") && i.bool(P::AlwaysOnTop);
        let ctx = Ctx { depth: (!on_top).then_some(ndc.z), billboard: true, ..base };
        if i.is_a("BillboardGui") {
            let s = i.udim2(P::Size);
            let size = Vec2::new(s.x.scale * ppu + s.x.offset, s.y.scale * ppu + s.y.offset);
            children(dom, id, Rect::new(c - size * 0.5, size), ctx, &mut out);
        } else {
            // A GuiObject directly in a part: size it in pixels, shrinking with distance.
            let k = (28.0 / dist.max(1.0)).clamp(0.3, 1.6);
            let s = i.udim2(P::Size);
            let size = Vec2::new(s.x.offset + s.x.scale * 200.0, s.y.offset + s.y.scale * 200.0) * k;
            let r = Rect::new(c - size * 0.5, size);
            place(dom, id, r, r, Ctx { scale: k, ..ctx }, false, &mut out);
        }
    }
    for (_, id) in screens {
        if dom.get(id).unwrap().is_a("ScreenGui") {
            children(dom, id, full, base, &mut out);
        } else if dom.get(id).unwrap().bool(P::Visible) {
            one(dom, id, full, base, &mut out);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Ctx {
    clip: Rect,
    xf: Affine2,
    scale: f32,
    depth: Option<f32>,
    billboard: bool,
}

fn size_of(dom: &Dom, id: Id, parent: Vec2, scale: f32, over: Option<Vec2>) -> Vec2 {
    let i = dom.get(id).unwrap();
    let u = i.udim2(P::Size);
    let mut s =
        over.unwrap_or(Vec2::new(u.x.scale * parent.x + u.x.offset * scale, u.y.scale * parent.y + u.y.offset * scale));
    for c in &i.children {
        let Some(c) = dom.get(*c) else { continue };
        match c.class.name {
            "UIAspectRatioConstraint" => {
                let r = c.num(P::AspectRatio).max(0.01);
                s = if c.en(P::DominantAxis) == "Width" {
                    if s.x / r <= s.y || s.y <= 0.0 { Vec2::new(s.x, s.x / r) } else { Vec2::new(s.y * r, s.y) }
                } else if s.y * r <= s.x || s.x <= 0.0 {
                    Vec2::new(s.y * r, s.y)
                } else {
                    Vec2::new(s.x, s.x / r)
                };
            }
            "UIScale" => s *= c.num(P::Scale).max(0.0),
            _ => {}
        }
    }
    s.max(Vec2::ZERO)
}

fn one(dom: &Dom, id: Id, parent: Rect, ctx: Ctx, out: &mut Vec<Node>) {
    let i = dom.get(id).unwrap();
    let size = size_of(dom, id, parent.size, ctx.scale, None);
    let u = i.udim2(P::Position);
    let pos = parent.min
        + Vec2::new(u.x.scale * parent.size.x + u.x.offset * ctx.scale, u.y.scale * parent.size.y + u.y.offset * ctx.scale)
        - i.vec2(P::AnchorPoint) * size;
    place(dom, id, Rect::new(pos, size), parent, ctx, false, out);
}

fn place(dom: &Dom, id: Id, rect: Rect, parent_rect: Rect, mut ctx: Ctx, managed: bool, out: &mut Vec<Node>) {
    let i = dom.get(id).unwrap();
    let rot = i.num(P::Rotation);
    if rot != 0.0 {
        let c = rect.center();
        ctx.xf = ctx.xf * Affine2::from_translation(c) * Affine2::from_angle(rot.to_radians()) * Affine2::from_translation(-c);
    }
    for c in &i.children {
        if let Some(c) = dom.get(*c).filter(|c| c.class.name == "UIScale") {
            ctx.scale *= c.num(P::Scale).max(0.0);
        }
    }
    out.push(Node {
        id,
        rect,
        parent_rect,
        xf: ctx.xf,
        clip: ctx.clip,
        scale: ctx.scale,
        depth: ctx.depth,
        billboard: ctx.billboard,
        managed,
    });
    if i.children.is_empty() {
        return;
    }
    if i.bool(P::ClipsDescendants) {
        ctx.clip = ctx.clip.intersect(&rect);
    }
    let mut inner = rect;
    if i.is_a("ScrollingFrame") {
        inner.size = canvas_of(i, rect.size, ctx.scale);
        inner.min -= i.vec2(P::CanvasPosition);
    }
    children(dom, id, inner, ctx, out);
}

/// Size of a ScrollingFrame's content, never smaller than the frame itself.
pub fn canvas_of(i: &Instance, size: Vec2, scale: f32) -> Vec2 {
    let c = i.udim2(P::CanvasSize);
    Vec2::new(c.x.scale * size.x + c.x.offset * scale, c.y.scale * size.y + c.y.offset * scale).max(size)
}

fn children(dom: &Dom, id: Id, mut rect: Rect, ctx: Ctx, out: &mut Vec<Node>) {
    let i = dom.get(id).unwrap();
    let mut layout = None;
    let mut kids: Vec<(f32, f32, Id)> = vec![];
    for c in &i.children {
        let Some(ci) = dom.get(*c) else { continue };
        match ci.class.name {
            "UIPadding" => {
                let (l, r) = (ci.udim(P::PaddingLeft), ci.udim(P::PaddingRight));
                let (t, b) = (ci.udim(P::PaddingTop), ci.udim(P::PaddingBottom));
                let px = |u: UDim, s: f32| u.scale * s + u.offset * ctx.scale;
                let a = Vec2::new(px(l, rect.size.x), px(t, rect.size.y));
                let z = Vec2::new(px(r, rect.size.x), px(b, rect.size.y));
                rect = Rect::new(rect.min + a, (rect.size - a - z).max(Vec2::ZERO));
            }
            "UIListLayout" | "UIGridLayout" => layout = Some(ci),
            _ if ci.is_a("GuiObject") && ci.bool(P::Visible) => kids.push((ci.num(P::ZIndex), ci.num(P::LayoutOrder), *c)),
            _ => {}
        }
    }
    let Some(l) = layout else {
        kids.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, _, c) in kids {
            one(dom, c, rect, ctx, out);
        }
        return;
    };
    if l.en(P::SortOrder) == "Name" {
        kids.sort_by(|a, b| dom.get(a.2).unwrap().name.cmp(&dom.get(b.2).unwrap().name));
    } else {
        kids.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    let horiz = l.en(P::FillDirection) == "Horizontal";
    let frac = |s: &str| match s {
        "Center" => 0.5,
        "Right" | "Bottom" => 1.0,
        _ => 0.0,
    };
    let (ax, ay) = (frac(l.en(P::HorizontalAlignment)), frac(l.en(P::VerticalAlignment)));
    let mut placed: Vec<(f32, Id, Rect)> = vec![];
    if l.is_a("UIGridLayout") {
        let px = |u: UDim2| {
            Vec2::new(u.x.scale * rect.size.x + u.x.offset * ctx.scale, u.y.scale * rect.size.y + u.y.offset * ctx.scale)
        };
        let cell = px(l.udim2(P::CellSize)).max(Vec2::ONE);
        let gap = px(l.udim2(P::CellPadding));
        let room = if horiz { (rect.size.x + gap.x) / (cell.x + gap.x) } else { (rect.size.y + gap.y) / (cell.y + gap.y) };
        let per = ((room + 0.001).floor() as usize).max(1);
        let n = kids.len();
        let lines = n.div_ceil(per);
        for (k, (z, _, c)) in kids.iter().enumerate() {
            let (line, slot) = (k / per, k % per);
            let in_line = if line + 1 == lines { n - line * per } else { per };
            let (col, row, cols, rows) = if horiz { (slot, line, in_line, lines) } else { (line, slot, lines, in_line) };
            let total = Vec2::new(cols as f32, rows as f32) * (cell + gap) - gap;
            let o = rect.min + (rect.size - total) * Vec2::new(ax, ay);
            let size = size_of(dom, *c, rect.size, ctx.scale, Some(cell));
            let at = o + Vec2::new(col as f32, row as f32) * (cell + gap) + (cell - size) * 0.5;
            placed.push((*z, *c, Rect::new(at, size)));
        }
    } else {
        let pad = l.udim(P::Padding);
        let gap = pad.scale * (if horiz { rect.size.x } else { rect.size.y }) + pad.offset * ctx.scale;
        let sizes: Vec<Vec2> = kids.iter().map(|k| size_of(dom, k.2, rect.size, ctx.scale, None)).collect();
        let along = |v: Vec2| if horiz { v.x } else { v.y };
        let total = sizes.iter().map(|s| along(*s)).sum::<f32>() + gap * kids.len().saturating_sub(1) as f32;
        let mut cur = (along(rect.size) - total) * if horiz { ax } else { ay };
        for ((z, _, c), s) in kids.iter().zip(sizes) {
            let at = if horiz {
                Vec2::new(cur, (rect.size.y - s.y) * ay)
            } else {
                Vec2::new((rect.size.x - s.x) * ax, cur)
            };
            placed.push((*z, *c, Rect::new(rect.min + at, s)));
            cur += along(s) + gap;
        }
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, c, r) in placed {
        place(dom, c, r, rect, ctx, true, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_offset_anchor_and_lists() {
        let mut d = Dom::new();
        let s = d.add("Scene", "S", d.scenes);
        let g = d.add("ScreenGui", "G", s);
        let f = d.add("Frame", "F", g);
        d.set(f, P::Size, Value::UDim2(UDim2::new(0.5, 0.0, 0.0, 300.0))).unwrap();
        d.set(f, P::Position, Value::UDim2(UDim2::new(0.5, 0.0, 0.5, 0.0))).unwrap();
        d.set(f, P::AnchorPoint, Value::Vec2(Vec2::splat(0.5))).unwrap();
        let l = d.add("UIListLayout", "L", f);
        d.set(l, P::VerticalAlignment, Value::str("Center")).unwrap();
        for (n, o) in [("A", 2.0), ("B", 1.0)] {
            let b = d.add("TextButton", n, f);
            d.set(b, P::LayoutOrder, Value::Num(o)).unwrap();
        }
        let c = canvas_size(Vec2::new(3840.0, 2160.0));
        assert_eq!(c, Vec2::new(1920.0, 1080.0), "4K uses the same UI pixels as 1080p");
        let n = layout(&d, s, c, None);
        assert_eq!(n[0].rect, Rect::new(Vec2::new(480.0, 390.0), Vec2::new(960.0, 300.0)));
        let y = |name: &str| n.iter().find(|x| &*d.get(x.id).unwrap().name == name).unwrap().rect.min.y;
        // Two 50 px buttons with an 8 px gap, centred in 300 px.
        assert_eq!((y("B"), y("A")), (390.0 + 96.0, 390.0 + 96.0 + 58.0));
        assert!(n[0].hit(Vec2::new(960.0, 540.0)) && !n[0].hit(Vec2::ZERO));
    }
}
