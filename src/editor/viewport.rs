//! The 3D view: camera, picking, gizmos and interface handles.
use super::theme::{self, Shades, ACCENT};
use super::*;
use crate::input::InputEvent;
use crate::mesh::{self, MeshData};
use crate::ui::{self, Node};
use egui::{pos2, vec2, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui};
use glam::{Mat4, Quat};
use std::cell::RefCell;
use std::rc::Rc;

pub const FOV: f32 = 70.0 * std::f32::consts::PI / 180.0;
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const AXIS_COL: [Color32; 3] = [Color32::from_rgb(224, 84, 76), Color32::from_rgb(110, 190, 86), Color32::from_rgb(76, 138, 226)];
/// Screen shapes to preview the interface on.
pub const DEVICES: &[(&str, f32)] = &[
    ("Fit window", 0.0),
    ("16:9 desktop", 16.0 / 9.0),
    ("21:9 ultrawide", 21.0 / 9.0),
    ("16:10 laptop", 1.6),
    ("4:3 tablet", 4.0 / 3.0),
    ("19.5:9 phone", 19.5 / 9.0),
    ("9:16 upright phone", 9.0 / 16.0),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    Move(usize),
    Turn(usize),
    /// Axis and direction of the face being pulled.
    Size(usize, f32),
}
struct Held {
    id: Id,
    cf: CFrame,
    size: Vec3,
}
enum Drag {
    Gizmo { h: Handle, pivot: CFrame, items: Vec<Held>, t0: f32, started: bool },
    /// Sliding objects over whatever is under the cursor.
    Slide { items: Vec<Held>, center: Vec3, half: Vec3, grab: Vec3, started: bool },
    Box(Pos2),
    /// Edge flags (-1, 0, 1 per axis); both zero moves the element.
    Ui { edge: (i8, i8), items: Vec<(Id, UDim2, UDim2, Node)>, from: Pos2, started: bool },
}
pub struct Hit {
    pub id: Id,
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}
#[derive(Default)]
pub struct State {
    pub pixels: Option<(u32, u32)>,
    pub texture: Option<TextureId>,
    pub nodes: Vec<Node>,
    pub prop_filter: String,
    pub grab_focus: bool,
    pub device: usize,
    /// Interface drags change Offset instead of Scale.
    pub ui_offset: bool,
    /// Raw mouse movement since the last frame, while the window holds the cursor.
    pub raw: Vec2,
    /// The system reports raw mouse movement.
    has_raw: bool,
    pub flying: bool,
    fly_speed: f32,
    drag: Option<Drag>,
    meshes: RefCell<HashMap<String, Option<Rc<MeshData>>>>,
    rect: Option<Rect>,
    last_mouse: Option<Vec2>,
    guides: Vec<(Pos2, Pos2)>,
}

/// Maps between the world, the interface canvas and the editor window.
#[derive(Clone, Copy)]
struct Map {
    r: Rect,
    vp: Mat4,
    eye: Vec3,
}
impl Map {
    fn point(&self, p: Vec3) -> Option<Pos2> {
        let c = self.vp * p.extend(1.0);
        (c.w > 0.05).then(|| self.ndc(c.x / c.w, c.y / c.w))
    }
    fn ndc(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.r.left() + (x * 0.5 + 0.5) * self.r.width(), self.r.top() + (0.5 - y * 0.5) * self.r.height())
    }
    fn line(&self, a: Vec3, b: Vec3) -> Option<[Pos2; 2]> {
        let (mut a, mut b) = (self.vp * a.extend(1.0), self.vp * b.extend(1.0));
        let n = 0.05;
        if a.w < n && b.w < n {
            return None;
        }
        if a.w < n {
            a = a.lerp(b, (n - a.w) / (b.w - a.w));
        } else if b.w < n {
            b = b.lerp(a, (n - b.w) / (a.w - b.w));
        }
        Some([self.ndc(a.x / a.w, a.y / a.w), self.ndc(b.x / b.w, b.y / b.w)])
    }
    fn ray(&self, p: Pos2) -> Vec3 {
        let x = (p.x - self.r.left()) / self.r.width() * 2.0 - 1.0;
        let y = 1.0 - (p.y - self.r.top()) / self.r.height() * 2.0;
        let inv = self.vp.inverse();
        (inv.project_point3(Vec3::new(x, y, 0.5)) - inv.project_point3(Vec3::new(x, y, 1.0))).normalize_or(Vec3::NEG_Z)
    }
    fn canvas(&self, p: Pos2) -> Vec2 {
        Vec2::new(p.x - self.r.left(), p.y - self.r.top()) * (1080.0 / self.r.height())
    }
    fn from_canvas(&self, c: Vec2) -> Pos2 {
        let k = self.r.height() / 1080.0;
        pos2(self.r.left() + c.x * k, self.r.top() + c.y * k)
    }
    /// World length that looks `px` points long at `p`.
    fn size_at(&self, p: Vec3, px: f32) -> f32 {
        let w = (self.vp * p.extend(1.0)).w.max(0.1);
        px * w * 2.0 * (FOV * 0.5).tan() / self.r.height()
    }
}
fn closest_on_axis(o: Vec3, d: Vec3, p: Vec3, a: Vec3) -> f32 {
    let w = o - p;
    let b = d.dot(a);
    let den = 1.0 - b * b;
    if den.abs() < 1e-4 {
        return 0.0;
    }
    (w.dot(a) - b * w.dot(d)) / den
}
fn plane_angle(o: Vec3, d: Vec3, p: Vec3, a: Vec3) -> Option<f32> {
    let den = d.dot(a);
    if den.abs() < 1e-3 {
        return None;
    }
    let q = o + d * ((p - o).dot(a) / den) - p;
    let u = a.any_orthonormal_vector();
    Some(q.dot(a.cross(u)).atan2(q.dot(u)))
}
fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}
fn snap(v: f32, s: f32, on: bool) -> f32 {
    if on && s > 0.0 { (v / s).round() * s } else { v }
}
/// The NormalId of a direction in a part's own space.
pub fn face_of(n: Vec3) -> &'static str {
    let a = n.abs();
    if a.y >= a.x && a.y >= a.z {
        if n.y > 0.0 { "Top" } else { "Bottom" }
    } else if a.x >= a.z {
        if n.x > 0.0 { "Right" } else { "Left" }
    } else if n.z > 0.0 {
        "Back"
    } else {
        "Front"
    }
}

impl Editor {
    fn map(&self) -> Map {
        let r = self.vp.rect.unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0)));
        let v = crate::engine::view_from(&self.cam.cframe(), FOV, Vec2::new(r.width(), r.height()));
        Map { r, vp: v.view_proj, eye: self.cam.pos }
    }
    fn mesh_of(&self, i: &crate::dom::Instance) -> Option<Rc<MeshData>> {
        let key = match i.class.name {
            "MeshPart" => i.str(P::MeshId).to_string(),
            "Part" => i.en(P::Shape).to_string(),
            _ => return None,
        };
        if key == "Block" || key.is_empty() {
            return None;
        }
        let mut c = self.vp.meshes.borrow_mut();
        c.entry(key.clone())
            .or_insert_with(|| {
                let m = if i.class.name == "Part" { Some(mesh::primitive(&key)) } else { mesh::load(&self.project.files, &key).ok() };
                m.map(Rc::new)
            })
            .clone()
    }
    /// Closest part under a ray.
    pub fn raycast(&self, o: Vec3, d: Vec3, skip: &dyn Fn(Id) -> bool) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        self.cur.walk(self.scene, &mut |id, i| {
            if !i.is_a("BasePart") || i.num(P::Transparency) >= 1.0 && !self.sel.contains(&id) || skip(id) {
                return;
            }
            let (cf, size) = (i.cframe(), i.vec3(P::Size).max(Vec3::splat(0.001)));
            let inv = cf.rot.inverse();
            let (lo, ld) = ((inv * (o - cf.pos)) / size, (inv * d) / size);
            let r = Vec3::ONE / ld;
            let (a, b) = ((Vec3::splat(-0.5) - lo) * r, (Vec3::splat(0.5) - lo) * r);
            let (near, far) = (a.min(b), a.max(b));
            let (t0, t1) = (near.max_element(), far.min_element());
            if t1 < t0.max(0.0) || best.as_ref().is_some_and(|b| t0 > b.t) {
                return;
            }
            let (t, ln) = match self.mesh_of(i) {
                None => {
                    if t0 < 0.0 {
                        return; // the camera is inside the block
                    }
                    let k = if near.x == t0 { Vec3::X } else if near.y == t0 { Vec3::Y } else { Vec3::Z };
                    (t0, -k * ld.signum())
                }
                Some(m) => {
                    let v = |k: u32| Vec3::from(m.verts[k as usize].pos);
                    let mut hit: Option<(f32, Vec3)> = None;
                    for t in m.indices.chunks_exact(3) {
                        let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
                        let (e1, e2) = (b - a, c - a);
                        let p = ld.cross(e2);
                        let det = e1.dot(p);
                        if det.abs() < 1e-9 {
                            continue;
                        }
                        let s = (lo - a) / det;
                        let u = s.dot(p);
                        let q = s.cross(e1);
                        let w = ld.dot(q);
                        let tt = e2.dot(q);
                        if u >= 0.0 && w >= 0.0 && u + w <= 1.0 && tt > 0.0 && hit.is_none_or(|h| tt < h.0) {
                            hit = Some((tt, e1.cross(e2)));
                        }
                    }
                    let Some(h) = hit else { return };
                    h
                }
            };
            if best.as_ref().is_none_or(|b| t < b.t) {
                let mut n = (cf.rot * (ln / size)).normalize_or(Vec3::Y);
                if n.dot(d) > 0.0 {
                    n = -n;
                }
                best = Some(Hit { id, t, point: o + d * t, normal: n });
            }
        });
        best
    }
    /// Where a new object of this size should appear: on the surface in the middle of the view.
    pub(super) fn drop_point(&self, size: Vec3) -> Vec3 {
        let d = self.cam.cframe().look();
        let p = match self.raycast(self.cam.pos, d, &|_| false).filter(|h| h.t < 300.0) {
            Some(h) => h.point + h.normal * (size * 0.5).dot(h.normal.abs()),
            None if d.y < -0.05 && self.cam.pos.y > 0.0 && self.cam.pos.y / -d.y < 200.0 => self.cam.pos + d * (self.cam.pos.y / -d.y) + Vec3::Y * size.y * 0.5,
            None => self.cam.pos + d * 24.0,
        };
        let g = self.snap_move;
        let f = |v: f32| snap(v, g, self.snap);
        Vec3::new(f(p.x), (p.y * 1000.0).round() / 1000.0, f(p.z))
    }
    pub fn frame_selection(&mut self) {
        let mut b: Option<(Vec3, Vec3)> = None;
        for s in &self.sel {
            if let Some((a, c)) = self.cur.bounds(*s) {
                b = Some(b.map_or((a, c), |(x, y)| (x.min(a), y.max(c))));
            }
        }
        if let Some((a, c)) = b {
            let r = ((c - a).length() * 0.5).max(1.0);
            self.cam.pos = (a + c) * 0.5 - self.cam.cframe().look() * (r / (FOV * 0.5).tan() * 1.35);
        }
    }
    /// Parts and cameras that move with the selection.
    fn held(&self) -> Vec<Held> {
        let mut out: Vec<Held> = vec![];
        for r in self.roots() {
            let mut add = |id: Id, i: &crate::dom::Instance| {
                if i.is_a("BasePart") || i.class.name == "Camera" {
                    let size = if i.is_a("BasePart") { i.vec3(P::Size) } else { Vec3::ONE };
                    out.push(Held { id, cf: i.cframe(), size });
                }
            };
            add(r, self.cur.get(r).unwrap());
            self.cur.walk(r, &mut add);
        }
        out
    }
    fn pivot(&self) -> Option<CFrame> {
        let h = self.held();
        let last = h.last()?;
        let rot = if self.local_axes || self.tool == Tool::Scale && h.len() == 1 { last.cf.rot } else { Quat::IDENTITY };
        let pos = if h.len() == 1 && self.tool == Tool::Rotate {
            // Doors turn around their hinge.
            let pin = self.cur.get(last.id).and_then(|i| i.try_get(P::PivotOffset)?.as_vec3()).unwrap_or(Vec3::ZERO);
            last.cf.pos + last.cf.rot * pin
        } else if h.len() == 1 {
            last.cf.pos
        } else {
            let (a, b) = h.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), i| (a.min(i.cf.pos), b.max(i.cf.pos)));
            (a + b) * 0.5
        };
        Some(CFrame::new(pos, rot))
    }
    /// Handle positions on screen; used both for drawing and for hit tests.
    fn handles(&self, m: &Map) -> Vec<(Handle, Vec<Pos2>)> {
        let Some(c) = self.pivot() else { return vec![] };
        let l = m.size_at(c.pos, 84.0);
        let mut out = vec![];
        match self.tool {
            Tool::Select => {}
            Tool::Move => {
                for (k, a) in AXES.iter().enumerate() {
                    let d = c.rot * *a;
                    if let Some(s) = m.line(c.pos + d * l * 0.16, c.pos + d * l) {
                        out.push((Handle::Move(k), s.to_vec()));
                    }
                }
            }
            Tool::Rotate => {
                for (k, a) in AXES.iter().enumerate() {
                    let d = c.rot * *a;
                    let u = d.any_orthonormal_vector();
                    let v = d.cross(u);
                    let pts = (0..=48).filter_map(|i| {
                        let t = i as f32 / 48.0 * std::f32::consts::TAU;
                        m.point(c.pos + (u * t.cos() + v * t.sin()) * l)
                    });
                    out.push((Handle::Turn(k), pts.collect()));
                }
            }
            Tool::Scale => {
                let h = self.held();
                let one = (h.len() == 1).then(|| h[0].size);
                let gap = m.size_at(c.pos, 16.0);
                for (k, a) in AXES.iter().enumerate() {
                    for s in [1.0, -1.0] {
                        let r = one.map_or(l * 0.8, |z| z[k] * 0.5 + gap);
                        if let Some(p) = m.point(c.pos + c.rot * *a * s * r) {
                            out.push((Handle::Size(k, s), vec![p]));
                        }
                    }
                }
            }
        }
        out
    }
    fn handle_at(&self, m: &Map, p: Pos2) -> Option<Handle> {
        let mut best = (9.0f32, None);
        for (h, pts) in self.handles(m) {
            let d = if pts.len() == 1 { (p - pts[0]).length() - 3.0 } else { pts.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f32::MAX, f32::min) };
            if d < best.0 {
                best = (d, Some(h));
            }
        }
        best.1
    }

    // ---- interface picking ----
    fn ui_at(&self, m: &Map, p: Pos2) -> Option<Id> {
        if !self.show_ui {
            return None;
        }
        let c = m.canvas(p);
        self.vp
            .nodes
            .iter()
            .rev()
            .find(|n| {
                n.hit(c)
                    && self.cur.get(n.id).is_some_and(|i| {
                        // See-through containers let clicks pass to what is behind them.
                        !matches!(i.class.name, "Frame" | "ScrollingFrame") || i.num(P::BackgroundTransparency) < 1.0
                    })
            })
            .map(|n| n.id)
    }
    fn ui_sel(&self) -> Vec<&Node> {
        if !self.show_ui {
            return vec![];
        }
        self.sel.iter().filter_map(|s| self.vp.nodes.iter().find(|n| n.id == *s)).collect()
    }
    fn ui_corner(n: &Node, m: &Map, x: f32, y: f32) -> Pos2 {
        m.from_canvas(n.xf.transform_point2(n.rect.min + n.rect.size * Vec2::new(x, y)))
    }
    fn ui_edge_at(&self, m: &Map, p: Pos2) -> Option<(i8, i8)> {
        let v = self.ui_sel();
        let n = v.last().filter(|_| v.len() == 1)?;
        for y in -1i8..=1 {
            for x in -1i8..=1 {
                if (x, y) != (0, 0) && (Self::ui_corner(n, m, x as f32 * 0.5 + 0.5, y as f32 * 0.5 + 0.5) - p).length() < 8.0 {
                    return Some((x, y));
                }
            }
        }
        None
    }

    // ---- the panel ----
    pub(super) fn viewport(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        let aspect = DEVICES[self.vp.device.min(DEVICES.len() - 1)].1;
        let rect = if aspect > 0.0 {
            let (w, h) = (full.width(), full.height());
            let s = if w / h > aspect { vec2(h * aspect, h) } else { vec2(w, w / aspect) };
            Rect::from_center_size(full.center(), (s - vec2(16.0, 16.0)).max(vec2(32.0, 32.0)))
        } else {
            full
        };
        let ppp = ui.ctx().pixels_per_point();
        self.vp.rect = Some(rect);
        self.vp.pixels = Some((((rect.width() * ppp) as u32).clamp(16, 7680), ((rect.height() * ppp) as u32).clamp(16, 4320)));
        let resp = ui.interact(rect, ui.id().with("view"), Sense::click_and_drag());
        ui.painter().rect_filled(full, 0.0, Shades::from(ui).line);
        if let Some(t) = self.vp.texture {
            ui.painter().image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if self.playing() {
            self.play_input(ui, &resp, rect);
        } else {
            self.edit_input(ui, &resp);
        }
    }
    fn play_input(&mut self, ui: &mut Ui, resp: &egui::Response, rect: Rect) {
        let grab = std::mem::take(&mut self.vp.grab_focus);
        if grab {
            ui.memory_mut(|m| m.stop_text_input());
        }
        let m = Map { r: rect, vp: Mat4::IDENTITY, eye: Vec3::ZERO };
        let last = self.vp.last_mouse;
        let p = self.play.as_mut().unwrap();
        {
            let mut w = p.engine.world.borrow_mut();
            let (x, y) = self.vp.pixels.unwrap();
            w.viewport = Vec2::new(x as f32, y as f32);
        }
        if grab {
            p.focused = true;
        }
        let over = resp.contains_pointer();
        let (events, pressed_outside) = ui.input(|i| (i.events.clone(), i.pointer.any_pressed() && !over));
        if pressed_outside && p.focused {
            p.focused = false;
            p.engine.push_input(InputEvent::Blur);
        }
        if ui.input(|i| i.pointer.any_pressed()) && over {
            p.focused = true;
            ui.memory_mut(|m| m.stop_text_input());
        }
        if !p.focused || p.paused {
            return;
        }
        // While the mouse is held still, only its raw movement counts.
        let held = self.vp.has_raw && crate::app::player::cursor_wishes(&p.engine.world.borrow()).0;
        let mut raw = held;
        if self.vp.raw != Vec2::ZERO {
            p.engine.push_input(InputEvent::Delta(std::mem::take(&mut self.vp.raw)));
            raw = true;
            self.vp.has_raw = true;
        }
        let mut at = last;
        for e in events {
            match e {
                egui::Event::PointerMoved(q) => {
                    let c = m.canvas(q);
                    if let (Some(l), false) = (at, raw) {
                        p.engine.push_input(InputEvent::Delta((c - l) * rect.height() / 1080.0));
                    }
                    at = Some(c);
                    p.engine.push_input(InputEvent::Move(c));
                }
                egui::Event::PointerButton { button, pressed, .. } if over || !pressed => {
                    let b = match button {
                        PointerButton::Primary => 1,
                        PointerButton::Secondary => 2,
                        PointerButton::Middle => 3,
                        _ => continue,
                    };
                    p.engine.push_input(InputEvent::Mouse(b, pressed));
                }
                egui::Event::MouseWheel { delta, unit, .. } if over => {
                    let k = if unit == egui::MouseWheelUnit::Point { 1.0 / 50.0 } else { 1.0 };
                    p.engine.push_input(InputEvent::Wheel(delta.y * k));
                }
                _ => {}
            }
        }
        self.vp.last_mouse = at;
        let hide = { crate::app::player::cursor_wishes(&p.engine.world.borrow()) };
        if over || hide.0 {
            if hide.0 || hide.1 {
                ui.ctx().set_cursor_icon(CursorIcon::None);
            } else if p.engine.pointing() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
    }
    /// Whether the window should hold the mouse still, for looking around.
    pub fn wants_grab(&self) -> bool {
        match &self.play {
            Some(p) => p.focused && !p.paused && self.tab == Tab::Scene && crate::app::player::cursor_wishes(&p.engine.world.borrow()).0,
            None => self.vp.flying,
        }
    }
    pub fn raw_mouse(&mut self, d: Vec2) {
        if self.wants_grab() {
            self.vp.raw += d;
        }
    }
    /// Keys go straight to the game while it has focus. Returns whether the key was taken.
    pub fn game_key(&mut self, k: Option<&'static str>, down: bool, text: Option<&str>) -> bool {
        let Some(p) = &self.play else { return false };
        // A release always arrives, or the key would stay held after a pause or a click elsewhere.
        if let (false, Some(k)) = (down, k) {
            p.engine.push_input(InputEvent::Key(k, false));
        }
        if !p.focused || p.paused || self.tab != Tab::Scene || matches!(k, Some("F5" | "F6" | "F8")) {
            return false;
        }
        if let Some(k) = k.filter(|_| down) {
            p.engine.push_input(InputEvent::Key(k, true));
        }
        if let (true, Some(t)) = (down, text) {
            if t.chars().all(|c| !c.is_control()) {
                p.engine.push_input(InputEvent::Text(t.to_string()));
            }
        }
        true
    }

    fn fly(&mut self, ui: &Ui, resp: &egui::Response) {
        let i = ui.input(|i| i.clone());
        let over = resp.contains_pointer();
        if over && i.pointer.button_pressed(PointerButton::Secondary) {
            self.vp.flying = true;
            ui.memory_mut(|m| m.stop_text_input());
        }
        if !i.pointer.secondary_down() {
            self.vp.flying = false;
        }
        let raw = std::mem::take(&mut self.vp.raw);
        self.vp.has_raw |= raw != Vec2::ZERO;
        let d = if self.vp.has_raw && self.vp.flying { raw } else { Vec2::new(i.pointer.delta().x, i.pointer.delta().y) };
        let c = self.cam.cframe();
        if self.vp.flying {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            self.cam.yaw -= d.x * 0.22 * self.prefs.look_speed;
            self.cam.pitch = (self.cam.pitch - d.y * 0.22 * self.prefs.look_speed).clamp(-89.0, 89.0);
            let mut v = Vec3::ZERO;
            for (k, a) in [(Key::W, c.look()), (Key::S, -c.look()), (Key::D, c.right()), (Key::A, -c.right()), (Key::E, Vec3::Y), (Key::Q, Vec3::NEG_Y)] {
                if i.key_down(k) {
                    v += a;
                }
            }
            if v != Vec3::ZERO {
                // Starts gently and speeds up while keys are held.
                self.vp.fly_speed = (self.vp.fly_speed + i.stable_dt * 26.0).clamp(22.0, 130.0);
                let k = if i.modifiers.shift { 0.25 } else { 1.0 };
                self.cam.pos += v.normalize() * self.vp.fly_speed * self.prefs.fly_speed * k * i.stable_dt.min(0.1);
            } else {
                self.vp.fly_speed = 0.0;
            }
            ui.ctx().request_repaint();
        }
        if i.pointer.middle_down() && resp.dragged_by(PointerButton::Middle) {
            let k = 0.05 * (self.cam.pos.length() * 0.02).clamp(0.6, 3.0);
            self.cam.pos += (-c.right() * d.x + c.up() * d.y) * k;
        }
        if over && i.raw_scroll_delta.y != 0.0 {
            let m = self.map();
            let dir = i.pointer.hover_pos().map_or(c.look(), |p| m.ray(p));
            let dist = self.raycast(m.eye, dir, &|_| false).map_or(40.0, |h| h.t).clamp(4.0, 200.0);
            self.cam.pos += dir * (i.raw_scroll_delta.y / 50.0) * dist * 0.12;
        }
    }

    fn edit_input(&mut self, ui: &mut Ui, resp: &egui::Response) {
        self.fly(ui, resp);
        let m = self.map();
        let canvas = ui::canvas_size(Vec2::new(m.r.width(), m.r.height()));
        let view = ui::View { view_proj: m.vp, pos: m.eye, fov_y: FOV, look: self.cam.cframe().look() };
        self.vp.nodes = if self.show_ui { ui::layout(&self.cur, self.scene, canvas, Some(view)) } else { vec![] };
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
        let mods = ui.input(|i| i.modifiers);
        let over = resp.contains_pointer() && !self.vp.flying;
        let hot_ui = if over && self.vp.drag.is_none() { self.ui_edge_at(&m, mouse) } else { None };
        let hot = if over && self.vp.drag.is_none() && hot_ui.is_none() && self.ui_sel().is_empty() { self.handle_at(&m, mouse) } else { None };

        if resp.drag_started_by(PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
            self.begin_drag(&m, from, mods.command || mods.shift);
        }
        if resp.dragged_by(PointerButton::Primary) {
            self.vp.guides.clear();
            if let Some(mut d) = self.vp.drag.take() {
                self.continue_drag(&m, mouse, mods, &mut d);
                self.vp.drag = Some(d);
            }
        }
        if resp.drag_stopped_by(PointerButton::Primary) {
            if let Some(Drag::Box(a)) = self.vp.drag.take() {
                self.box_select(&m, Rect::from_two_pos(a, mouse), mods.shift || mods.command);
            }
            self.vp.guides.clear();
        }
        if resp.clicked() {
            ui.memory_mut(|m| m.stop_text_input());
            let hit = self.ui_at(&m, mouse).or_else(|| self.pick(&m, mouse, mods.alt));
            match hit {
                Some(h) if mods.command || mods.shift => {
                    if let Some(k) = self.sel.iter().position(|s| *s == h) {
                        self.sel.remove(k);
                    } else {
                        self.sel.push(h);
                    }
                }
                Some(h) => self.sel = vec![h],
                None if !(mods.command || mods.shift) => self.sel.clear(),
                None => {}
            }
            self.ex.reveal = hit;
        }
        if resp.double_clicked() {
            // Into the model, or straight to the script of what was clicked.
            if let Some(h) = self.ui_at(&m, mouse).or_else(|| self.pick(&m, mouse, true)) {
                if self.sel == [h] {
                    if let Some(s) = self.cur.children(h).iter().copied().find(|c| self.cur.get(*c).unwrap().is_a("LuaSourceContainer")) {
                        self.open_script(s, None);
                    }
                }
                self.sel = vec![h];
                self.ex.reveal = Some(h);
            }
        }
        // Files dragged from the asset list.
        if let Some(a) = resp.dnd_release_payload::<DragAsset>() {
            let hit = self.raycast(m.eye, m.ray(mouse), &|_| false);
            self.drop_asset(&a.0, None, Some(hit));
        }
        let p = ui.painter().with_clip_rect(m.r);
        self.draw_overlay(&p, &m, hot, hot_ui, mouse);
        if let Some((x, y)) = hot_ui {
            let c = match (x, y) {
                (0, _) => CursorIcon::ResizeVertical,
                (_, 0) => CursorIcon::ResizeHorizontal,
                _ if x == y => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            };
            ui.ctx().set_cursor_icon(c);
        } else if hot.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }
    fn pick(&self, m: &Map, p: Pos2, inner: bool) -> Option<Id> {
        let h = self.raycast(m.eye, m.ray(p), &|i| self.cur.get(i).is_some_and(|i| i.bool(P::Locked)))?;
        if inner {
            return Some(h.id);
        }
        // A click selects the whole model; Alt or a double click reaches inside.
        let mut out = h.id;
        let mut at = self.cur.get(h.id)?.parent;
        while let Some(a) = at {
            let i = self.cur.get(a)?;
            if i.class.name == "Model" {
                out = a;
            }
            at = i.parent;
        }
        Some(out)
    }
    fn begin_drag(&mut self, m: &Map, p: Pos2, add: bool) {
        let (o, d) = (m.eye, m.ray(p));
        if let Some(edge) = self.ui_edge_at(m, p) {
            self.begin_ui(edge, p);
            return;
        }
        if self.ui_sel().is_empty() {
            if let (Some(h), Some(pivot)) = (self.handle_at(m, p), self.pivot()) {
                let t0 = match h {
                    Handle::Move(k) | Handle::Size(k, _) => closest_on_axis(o, d, pivot.pos, pivot.rot * AXES[k]),
                    Handle::Turn(k) => plane_angle(o, d, pivot.pos, pivot.rot * AXES[k]).unwrap_or(0.0),
                };
                self.vp.drag = Some(Drag::Gizmo { h, pivot, items: self.held(), t0, started: false });
                return;
            }
        }
        if let Some(u) = self.ui_at(m, p) {
            if !self.sel.contains(&u) {
                // Keep dragging a selected container even when the cursor is over something inside it.
                let inside = self.gui_roots().iter().any(|s| self.cur.is_descendant(u, *s));
                if !inside {
                    self.sel = vec![u];
                    self.ex.reveal = Some(u);
                }
            }
            self.begin_ui((0, 0), p);
            return;
        }
        let hit = if add { None } else { self.pick(m, p, false) };
        if let Some(id) = hit.filter(|_| matches!(self.tool, Tool::Select | Tool::Move)) {
            let inside = self.sel.iter().any(|s| *s == id || self.cur.is_descendant(id, *s));
            if !inside {
                self.sel = vec![id];
                self.ex.reveal = Some(id);
            }
            let items = self.held();
            let (mut a, mut b) = (Vec3::MAX, Vec3::MIN);
            for r in self.roots() {
                if let Some((x, y)) = self.cur.bounds(r) {
                    a = a.min(x);
                    b = b.max(y);
                }
            }
            let t = self.raycast(o, d, &|_| false).map_or(0.0, |h| h.t);
            let center = (a + b) * 0.5;
            self.vp.drag = Some(Drag::Slide { items, center, half: (b - a) * 0.5, grab: o + d * t - center, started: false });
            return;
        }
        self.vp.drag = Some(Drag::Box(p));
    }
    fn gui_roots(&self) -> Vec<Id> {
        self.roots().into_iter().filter(|i| self.cur.get(*i).is_some_and(|i| i.is_a("GuiObject"))).collect()
    }
    fn begin_ui(&mut self, edge: (i8, i8), from: Pos2) {
        let items: Vec<_> = self
            .gui_roots()
            .into_iter()
            .filter_map(|id| {
                let i = self.cur.get(id)?;
                Some((id, i.udim2(P::Position), i.udim2(P::Size), self.vp.nodes.iter().find(|n| n.id == id)?.clone()))
            })
            .collect();
        if edge == (0, 0) && items.iter().any(|i| i.3.managed) {
            self.toast("A list or grid layout decides this position. Change LayoutOrder to reorder.");
            return;
        }
        self.vp.drag = Some(Drag::Ui { edge, items, from, started: false });
    }
    fn continue_drag(&mut self, m: &Map, p: Pos2, mods: Modifiers, drag: &mut Drag) {
        let (o, d) = (m.eye, m.ray(p));
        // Holding Alt ignores the grid.
        let on = self.snap && !mods.alt;
        match drag {
            Drag::Box(_) => {}
            Drag::Gizmo { h, pivot, items, t0, started } => {
                if !std::mem::replace(started, true) {
                    self.mark("");
                }
                match *h {
                    Handle::Move(k) => {
                        let a = pivot.rot * AXES[k];
                        let t = snap(closest_on_axis(o, d, pivot.pos, a) - *t0, self.snap_move, on);
                        for i in items.iter() {
                            self.set(i.id, P::Position, Value::Vec3(i.cf.pos + a * t));
                        }
                    }
                    Handle::Turn(k) => {
                        let a = pivot.rot * AXES[k];
                        let Some(t) = plane_angle(o, d, pivot.pos, a) else { return };
                        let t = snap((t - *t0).to_degrees(), self.snap_turn, on).to_radians();
                        let q = Quat::from_axis_angle(a, t);
                        for i in items.iter() {
                            self.set(i.id, P::Position, Value::Vec3(pivot.pos + q * (i.cf.pos - pivot.pos)));
                            self.set(i.id, P::Rotation, Value::Vec3(round3(quat_to_euler((q * i.cf.rot).normalize()))));
                        }
                    }
                    Handle::Size(k, s) => {
                        let a = pivot.rot * AXES[k] * s;
                        let t = (closest_on_axis(o, d, pivot.pos, pivot.rot * AXES[k]) - *t0) * s;
                        if let [i] = &items[..] {
                            let both = mods.command;
                            let z = snap(i.size[k] + t * if both { 2.0 } else { 1.0 }, self.snap_move, on).max(if on { self.snap_move.min(0.2) } else { 0.05 });
                            let mut size = i.size;
                            size[k] = z;
                            if mods.shift {
                                size = i.size * (z / i.size[k]);
                            }
                            self.set(i.id, P::Size, Value::Vec3(size));
                            let shift = if both { 0.0 } else { (size[k] - i.size[k]) * 0.5 };
                            self.set(i.id, P::Position, Value::Vec3(i.cf.pos + a * shift));
                        } else {
                            let l = m.size_at(pivot.pos, 84.0);
                            let f = (1.0 + t / l).max(0.05);
                            for i in items.iter() {
                                self.set(i.id, P::Position, Value::Vec3(pivot.pos + (i.cf.pos - pivot.pos) * f));
                                if self.cur.get(i.id).is_some_and(|i| i.is_a("BasePart")) {
                                    self.set(i.id, P::Size, Value::Vec3(i.size * f));
                                }
                            }
                        }
                    }
                }
            }
            Drag::Slide { items, center, half, grab, started } => {
                let ids: HashSet<Id> = items.iter().map(|i| i.id).collect();
                let hit = self.raycast(o, d, &|i| ids.contains(&i)).filter(|h| h.t < 600.0);
                let n = hit.as_ref().map_or(Vec3::Y, |h| h.normal).abs();
                let to = match hit {
                    Some(h) => {
                        let n = h.normal;
                        // Keep the grabbed spot under the cursor along the surface.
                        let side = *grab - n * grab.dot(n);
                        h.point - side + n * half.dot(n.abs())
                    }
                    None => {
                        let y = center.y - half.y;
                        if d.y.abs() < 0.02 || (y - o.y) / d.y < 0.0 || (y - o.y) / d.y > 600.0 {
                            return;
                        }
                        let q = o + d * ((y - o.y) / d.y);
                        Vec3::new(q.x - grab.x, center.y, q.z - grab.z)
                    }
                };
                let mut mv = to - *center;
                for k in 0..3 {
                    // Snap along the surface only, so things rest exactly on it.
                    if n[k] < 0.7 {
                        mv[k] = snap(mv[k], self.snap_move, on);
                    }
                }
                if !*started {
                    if mv.length() < 0.01 {
                        return;
                    }
                    *started = true;
                    self.mark("");
                }
                for i in items.iter() {
                    self.set(i.id, P::Position, Value::Vec3(i.cf.pos + mv));
                }
            }
            Drag::Ui { edge, items, from, started } => {
                if !std::mem::replace(started, true) {
                    self.mark("");
                }
                let k = 1080.0 / m.r.height();
                let delta = Vec2::new(p.x - from.x, p.y - from.y) * k;
                let single = items.len() == 1;
                for (id, pos, size, n) in items.iter() {
                    let i = self.cur.get(*id).unwrap();
                    let anchor = i.vec2(P::AnchorPoint);
                    let d = n.xf.inverse().transform_vector2(delta);
                    let (mut a, mut b) = (n.rect.min, n.rect.max());
                    let (ex, ey) = *edge;
                    if (ex, ey) == (0, 0) {
                        a += d;
                        b += d;
                    } else {
                        if ex < 0 { a.x = (a.x + d.x).min(b.x - 4.0) } else if ex > 0 { b.x = (b.x + d.x).max(a.x + 4.0) }
                        if ey < 0 { a.y = (a.y + d.y).min(b.y - 4.0) } else if ey > 0 { b.y = (b.y + d.y).max(a.y + 4.0) }
                        if mods.shift && ex != 0 && ey != 0 {
                            let r = n.rect.size.x / n.rect.size.y.max(1.0);
                            let w = b.x - a.x;
                            if ey < 0 { a.y = b.y - w / r } else { b.y = a.y + w / r }
                        }
                    }
                    if single && !mods.alt && n.xf.matrix2.x_axis.y.abs() < 1e-4 {
                        self.align(m, n, *edge, &mut a, &mut b);
                    }
                    let ps = n.parent_rect.size.max(Vec2::ONE);
                    let put = |u: &UDim2, px: Vec2| {
                        // px is the change, in canvas units.
                        let mut u = *u;
                        if self.vp.ui_offset {
                            u.x.offset = (u.x.offset + px.x / n.scale).round();
                            u.y.offset = (u.y.offset + px.y / n.scale).round();
                        } else {
                            let r = |v: f32| (v * 10000.0).round() / 10000.0;
                            u.x.scale = r(u.x.scale + px.x / ps.x);
                            u.y.scale = r(u.y.scale + px.y / ps.y);
                        }
                        u
                    };
                    let (z0, z1) = (n.rect.size, b - a);
                    let (c0, c1) = (n.rect.min + anchor * z0, a + anchor * z1);
                    let (np, nz) = (put(pos, c1 - c0), put(size, z1 - z0));
                    if !n.managed {
                        self.set(*id, P::Position, Value::UDim2(np));
                    }
                    if *edge != (0, 0) {
                        self.set(*id, P::Size, Value::UDim2(nz));
                    }
                }
            }
        }
    }
    /// Snaps a dragged element to edges and centres of its parent and siblings, and records guide lines.
    fn align(&mut self, m: &Map, n: &Node, edge: (i8, i8), a: &mut Vec2, b: &mut Vec2) {
        let parent = self.cur.get(n.id).and_then(|i| i.parent);
        let mut xs = vec![n.parent_rect.min.x, n.parent_rect.center().x, n.parent_rect.max().x];
        let mut ys = vec![n.parent_rect.min.y, n.parent_rect.center().y, n.parent_rect.max().y];
        for o in &self.vp.nodes {
            if o.id != n.id && self.cur.get(o.id).and_then(|i| i.parent) == parent {
                xs.extend([o.rect.min.x, o.rect.center().x, o.rect.max().x]);
                ys.extend([o.rect.min.y, o.rect.center().y, o.rect.max().y]);
            }
        }
        let reach = 6.0 * 1080.0 / m.r.height();
        let find = |vals: &[f32], own: &[f32]| {
            let mut best: Option<(f32, f32)> = None;
            for o in own {
                for v in vals {
                    if (v - o).abs() < best.map_or(reach, |b| b.0.abs()) {
                        best = Some((v - o, *v));
                    }
                }
            }
            best
        };
        let own = |e: i8, lo: f32, hi: f32| match e {
            0 if edge == (0, 0) => vec![lo, (lo + hi) * 0.5, hi],
            0 => vec![],
            e if e < 0 => vec![lo],
            _ => vec![hi],
        };
        if let Some((d, v)) = find(&xs, &own(edge.0, a.x, b.x)) {
            if edge.0 <= 0 { a.x += d }
            if edge.0 > 0 || edge == (0, 0) { b.x += d }
            self.vp.guides.push((m.from_canvas(Vec2::new(v, n.parent_rect.min.y)), m.from_canvas(Vec2::new(v, n.parent_rect.max().y))));
        }
        if let Some((d, v)) = find(&ys, &own(edge.1, a.y, b.y)) {
            if edge.1 <= 0 { a.y += d }
            if edge.1 > 0 || edge == (0, 0) { b.y += d }
            self.vp.guides.push((m.from_canvas(Vec2::new(n.parent_rect.min.x, v)), m.from_canvas(Vec2::new(n.parent_rect.max().x, v))));
        }
    }
    fn box_select(&mut self, m: &Map, r: Rect, add: bool) {
        if !add {
            self.sel.clear();
        }
        let mut out = vec![];
        self.cur.walk(self.scene, &mut |id, i| {
            if i.is_a("BasePart") && !i.bool(P::Locked) && m.point(i.vec3(P::Position)).is_some_and(|p| r.contains(p)) {
                let mut top = id;
                let mut at = i.parent;
                while let Some(a) = at {
                    let x = self.cur.get(a).unwrap();
                    if x.class.name == "Model" {
                        top = a;
                    }
                    at = x.parent;
                }
                out.push(top);
            }
        });
        for o in out {
            if !self.sel.contains(&o) {
                self.sel.push(o);
            }
        }
    }

    // ---- drawing ----
    fn draw_overlay(&self, p: &egui::Painter, m: &Map, hot: Option<Handle>, hot_ui: Option<(i8, i8)>, mouse: Pos2) {
        let edge = |a: Vec3, b: Vec3, s: Stroke| {
            if let Some(l) = m.line(a, b) {
                p.line_segment(l, s);
            }
        };
        let wire = |cf: &CFrame, h: Vec3, s: Stroke| {
            let c = |k: usize| cf.point(Vec3::new(if k & 1 > 0 { h.x } else { -h.x }, if k & 2 > 0 { h.y } else { -h.y }, if k & 4 > 0 { h.z } else { -h.z }));
            for a in 0..8 {
                for b in [1, 2, 4] {
                    if a & b == 0 {
                        edge(c(a), c(a | b), s);
                    }
                }
            }
        };
        let sel = Stroke::new(1.5_f32, ACCENT);
        // Cameras and attachments have no shape of their own.
        self.cur.walk(self.scene, &mut |id, i| {
            if i.class.name == "Camera" {
                let c = i.cframe();
                if (c.pos - m.eye).length() > 1.5 {
                    let on = self.sel.contains(&id);
                    let st = Stroke::new(1.2_f32, if on { ACCENT } else { Color32::from_white_alpha(150) });
                    let f = (i.num(P::FieldOfView).to_radians() * 0.5).tan() * 3.0;
                    let q = [(-1.6, 1.0), (1.6, 1.0), (1.6, -1.0), (-1.6, -1.0)].map(|(x, y)| c.point(Vec3::new(x * f, y * f, -3.0)));
                    for k in 0..4 {
                        edge(c.pos, q[k], st);
                        edge(q[k], q[(k + 1) % 4], st);
                    }
                }
            } else if i.class.name == "Attachment" {
                if let Some(q) = self.cur.world_cframe(id).and_then(|c| m.point(c.pos)) {
                    p.circle(q, 3.5, Color32::from_black_alpha(120), Stroke::new(1.5_f32, if self.sel.contains(&id) { ACCENT } else { Color32::WHITE }));
                }
            }
        });
        for s in &self.sel {
            let Some(i) = self.cur.get(*s) else { continue };
            if i.is_a("BasePart") {
                wire(&i.cframe(), i.vec3(P::Size) * 0.5, sel);
            } else if matches!(i.class.name, "Model" | "Folder") {
                if let Some((a, b)) = self.cur.bounds(*s) {
                    wire(&CFrame::new((a + b) * 0.5, Quat::IDENTITY), (b - a) * 0.5 + Vec3::splat(0.05), sel);
                }
            } else if i.is_a("Light") {
                if let Some(c) = self.cur.world_cframe(*s) {
                    let r = i.num(P::Range);
                    for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::X, Vec3::Z)] {
                        for k in 0..40 {
                            let f = |k: i32| {
                                let (s, co) = (k as f32 / 40.0 * std::f32::consts::TAU).sin_cos();
                                c.pos + (u * co + v * s) * r
                            };
                            edge(f(k), f(k + 1), Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.7)));
                        }
                    }
                }
            }
        }
        if self.ui_sel().is_empty() {
            self.draw_gizmo(p, m, hot);
        }
        // Interface outlines and handles.
        let v = self.ui_sel();
        for n in &v {
            let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Self::ui_corner(n, m, x, y));
            p.add(Shape::closed_line(c.to_vec(), sel));
            if v.len() == 1 {
                for y in -1i8..=1 {
                    for x in -1i8..=1 {
                        if (x, y) != (0, 0) {
                            let q = Self::ui_corner(n, m, x as f32 * 0.5 + 0.5, y as f32 * 0.5 + 0.5);
                            let r = Rect::from_center_size(q, vec2(8.0, 8.0));
                            p.rect(r, 1.5, if hot_ui == Some((x, y)) { ACCENT } else { Color32::WHITE }, Stroke::new(1.0_f32, Color32::from_black_alpha(190)), egui::StrokeKind::Inside);
                        }
                    }
                }
                let a = self.cur.get(n.id).map(|i| i.vec2(P::AnchorPoint)).unwrap_or_default();
                let q = Self::ui_corner(n, m, a.x, a.y);
                p.circle(q, 4.0, ACCENT, Stroke::new(1.5_f32, Color32::from_black_alpha(200)));
                // The size, while resizing.
                if matches!(self.vp.drag, Some(Drag::Ui { .. })) {
                    let t = format!("{:.0} x {:.0}", n.rect.size.x, n.rect.size.y);
                    label(p, mouse + vec2(16.0, 18.0), &t);
                }
            }
        }
        for (a, b) in &self.vp.guides {
            p.line_segment([*a, *b], Stroke::new(1.0_f32, Color32::from_rgb(235, 90, 110)));
        }
        if let Some(Drag::Box(a)) = self.vp.drag {
            let r = Rect::from_two_pos(a, mouse);
            p.rect(r, 0.0, ACCENT.gamma_multiply(0.12), Stroke::new(1.0_f32, ACCENT), egui::StrokeKind::Inside);
        }
    }
    fn draw_gizmo(&self, p: &egui::Painter, m: &Map, hot: Option<Handle>) {
        let held = match &self.vp.drag {
            Some(Drag::Gizmo { h, .. }) => Some(*h),
            _ => None,
        };
        let Some(c) = self.pivot() else { return };
        for (h, pts) in self.handles(m) {
            let k = match h {
                Handle::Move(k) | Handle::Turn(k) | Handle::Size(k, _) => k,
            };
            let on = held == Some(h) || (held.is_none() && hot == Some(h));
            if held.is_some() && !on {
                continue;
            }
            let col = if on { Color32::WHITE } else { AXIS_COL[k] };
            match h {
                Handle::Move(_) => {
                    let d = (pts[1] - pts[0]).normalized();
                    p.line_segment([pts[0], pts[1]], Stroke::new(3.0_f32, col));
                    let (tip, n) = (pts[1] + d * 13.0, d.rot90() * 5.5);
                    p.add(Shape::convex_polygon(vec![tip, pts[1] + n, pts[1] - n], col, Stroke::NONE));
                }
                Handle::Turn(_) => {
                    // The far half of each ring is dimmer, which makes the rings readable.
                    let a = c.rot * AXES[k];
                    let (u, l) = (a.any_orthonormal_vector(), m.size_at(c.pos, 84.0));
                    let v = a.cross(u);
                    for (i, w) in pts.windows(2).enumerate() {
                        let t = (i as f32 + 0.5) / 48.0 * std::f32::consts::TAU;
                        let front = (u * t.cos() + v * t.sin()).dot(m.eye - c.pos) > -l * 0.02;
                        p.line_segment([w[0], w[1]], Stroke::new(2.5_f32, if front { col } else { col.gamma_multiply(0.28) }));
                    }
                }
                Handle::Size(..) => {
                    p.circle(pts[0], 6.5, col, Stroke::new(1.5_f32, Color32::from_black_alpha(160)));
                }
            }
        }
        if let Some(Drag::Gizmo { h, items, pivot, .. }) = &self.vp.drag {
            let Some(i) = items.last().and_then(|i| self.cur.get(i.id).map(|n| (i, n))) else { return };
            let t = match h {
                Handle::Move(_) => format!("{} studs", fmt_num((((i.1.vec3(P::Position) - i.0.cf.pos).length() * 100.0).round() / 100.0) as f64)),
                Handle::Turn(_) => {
                    let ang = (i.1.cframe().rot * i.0.cf.rot.inverse()).normalize().to_axis_angle().1.to_degrees();
                    format!("{:.0} degrees", if ang > 180.0 { 360.0 - ang } else { ang })
                }
                Handle::Size(..) => {
                    let s = i.1.try_get(P::Size).map(|_| i.1.vec3(P::Size)).unwrap_or(Vec3::ONE);
                    format!("{} x {} x {}", fmt_num(r2(s.x)), fmt_num(r2(s.y)), fmt_num(r2(s.z)))
                }
            };
            if let Some(q) = m.point(pivot.pos) {
                label(p, q + vec2(18.0, 24.0), &t);
            }
        }
    }

    // ---- assets ----
    /// Uses a file from the asset list: a mesh becomes a MeshPart, an image a Decal, and so on.
    pub(super) fn drop_asset(&mut self, a: &str, onto: Option<Id>, hit: Option<Option<Hit>>) {
        let stem = a.rsplit('/').next().unwrap_or(a).split('.').next().unwrap_or("Asset").to_string();
        let hit = hit.flatten();
        let part = onto.filter(|o| self.cur.get(*o).is_some_and(|i| i.is_a("BasePart"))).or(hit.as_ref().map(|h| h.id));
        let holder = onto.unwrap_or(self.scene);
        if super::props::has_ext(a, &["glb", "gltf", "obj"]) {
            let size = mesh::load(&self.project.files, a).map(|m| m.native_size).unwrap_or(Vec3::splat(4.0));
            let id = self.insert("MeshPart", Some(if onto.is_some() { holder } else { self.scene }));
            let n = self.free_name(self.cur.get(id).unwrap().parent.unwrap(), &stem);
            self.set(id, P::Name, Value::str(&n));
            self.set(id, P::MeshId, Value::str(a));
            // Files may use metres or centimetres; bring extremes into a usable range.
            let big = size.max_element().max(1e-4);
            let size = size * if big > 200.0 { 20.0 / big } else if big < 0.5 { 4.0 / big } else { 1.0 };
            self.set(id, P::Size, Value::Vec3(round3(size)));
            let at = hit.map(|h| h.point + Vec3::Y * size.y * 0.5).unwrap_or_else(|| self.drop_point(size));
            self.set(id, P::Position, Value::Vec3(round3(at)));
        } else if super::props::has_ext(a, &["png", "jpg", "jpeg", "webp", "bmp", "tga"]) {
            let gui = onto.and_then(|o| self.cur.get(o)).is_some_and(|i| i.is_a("GuiObject") || i.is_a("LayerCollector"));
            if gui {
                let id = self.insert("ImageLabel", onto);
                self.set(id, P::Image, Value::str(a));
                return;
            }
            let Some(p) = part else {
                self.toast("Drop images on a part to make a decal, or on a ScreenGui to make an ImageLabel");
                return;
            };
            let id = self.insert("Decal", Some(p));
            self.set(id, P::Image, Value::str(a));
            if let Some(h) = hit {
                let n = self.cur.get(p).unwrap().cframe().rot.inverse() * h.normal;
                self.set(id, P::Face, Value::Enum(EnumVal::of("NormalId", face_of(n))));
            }
        } else if super::props::has_ext(a, &["ogg", "wav", "mp3"]) {
            let id = self.insert("Sound", Some(part.unwrap_or(holder)));
            self.set(id, P::SoundId, Value::str(a));
        } else {
            self.toast("This kind of file cannot be placed in a scene");
        }
    }
    pub fn view_rect(&self) -> Rect {
        self.vp.rect.unwrap_or(Rect::ZERO)
    }
    pub fn forget_meshes(&self) {
        self.vp.meshes.borrow_mut().clear();
    }
}
fn r2(v: f32) -> f64 {
    ((v * 100.0).round() / 100.0) as f64
}
fn round3(v: Vec3) -> Vec3 {
    (v * 1000.0).round() / 1000.0
}
fn label(p: &egui::Painter, at: Pos2, t: &str) {
    let g = p.layout_no_wrap(t.to_string(), theme::bold(12.0), Color32::WHITE);
    p.rect_filled(Rect::from_min_size(at, g.size() + vec2(12.0, 6.0)), 4.0, Color32::from_black_alpha(190));
    p.add(Shape::galley(at + vec2(6.0, 3.0), g, Color32::WHITE));
}
impl Editor {
    /// Uses an imported file at a point of the editor window, when that point is in the scene.
    pub(super) fn drop_at(&mut self, p: Pos2, a: &str) {
        if self.tab == Tab::Scene && self.vp.rect.is_some_and(|r| r.contains(p)) {
            let m = self.map();
            let hit = self.raycast(m.eye, m.ray(p), &|_| false);
            self.drop_asset(a, None, Some(hit));
        }
    }
}
