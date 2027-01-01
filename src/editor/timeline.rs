//! The Animation tab: tracks, keyframes, recording and preview.
//!
//! While an animation is open the 3D view shows the moment under the playhead. The values the
//! objects have in the design are kept in `rest` and put back before anything reads the design
//! for real: saving, undo steps, copying and playing.
use super::theme::{self, glyph_button, Glyph, Shades, ACCENT, RED};
use super::*;
use crate::animation::{self, can_animate, find_target, target_path, Anim, Track, HOLD};
use crate::schema::P;
use egui::{pos2, vec2, Align2, Color32, ComboBox, DragValue, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, TextEdit, Ui};
use std::sync::Arc;

const ROW: f32 = 22.0;
const NAMES: f32 = 236.0;
const RULER: f32 = 24.0;
/// Keys stick to this many seconds unless Alt is held.
const STEP: f32 = 0.05;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    /// Track and key.
    Key(usize, usize),
    Mark(usize),
}
enum Drag {
    Scrub,
    Keys { from: f32, orig: Anim, picks: Vec<Pick>, moved: bool },
    Box(Pos2),
}
#[derive(Clone, PartialEq)]
enum Row {
    Markers,
    Object(String),
    Track(usize),
}
pub struct State {
    pub open: Option<Id>,
    pub time: f32,
    pub previewing: bool,
    pub record: bool,
    pub picks: Vec<Pick>,
    /// Design values of everything the preview changed.
    rest: Vec<(Id, P, Value)>,
    /// What the preview wrote, to notice edits.
    shown: Vec<(Id, P, Value)>,
    seen: Option<(u64, Dom)>,
    /// Turns recorded places into where things are now.
    shift: CFrame,
    parsed: Option<(Arc<str>, Anim)>,
    /// Pixels per second; 0 fits the whole animation.
    zoom: f32,
    scroll: f32,
    down: f32,
    drag: Option<Drag>,
    clip: Vec<(String, P, animation::Key)>,
    /// The mouse is over the timeline, so Delete and friends mean keys, not objects.
    pub hot: bool,
    layout: Option<(Rect, f32, f32, Vec<Row>)>,
    dirty: bool,
}
impl Default for State {
    fn default() -> Self {
        State {
            open: None,
            time: 0.0,
            previewing: false,
            record: true,
            picks: vec![],
            rest: vec![],
            shown: vec![],
            seen: None,
            shift: CFrame::IDENTITY,
            parsed: None,
            zoom: 0.0,
            scroll: 0.0,
            down: 0.0,
            drag: None,
            clip: vec![],
            hot: false,
            layout: None,
            dirty: true,
        }
    }
}
fn stick(t: f32, free: bool) -> f32 {
    let t = if free { (t * 1000.0).round() / 1000.0 } else { ((t / STEP).round() * STEP * 1000.0).round() / 1000.0 };
    t.max(0.0)
}
fn near(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Vec3(a), Value::Vec3(b)) => a.distance_squared(*b) < 1e-8,
        _ => a == b,
    }
}
fn short(v: &Value) -> String {
    let f = |v: f32| {
        let v = (v * 100.0).round() / 100.0;
        format!("{}", if v == 0.0 { 0.0 } else { v })
    };
    match v {
        Value::Num(n) => f(*n as f32),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => s.chars().take(14).collect(),
        Value::Vec3(v) => format!("{}, {}, {}", f(v.x), f(v.y), f(v.z)),
        Value::Vec2(v) => format!("{}, {}", f(v.x), f(v.y)),
        Value::UDim2(u) => format!("{}, {}", f(u.x.scale), f(u.y.scale)),
        Value::Color(c) => hex(*c),
        _ => String::new(),
    }
}

impl Editor {
    /// Whether the 3D view shows an animation instead of the plain design.
    fn animating(&self) -> bool {
        self.bot.tab == super::bottom::Tab::Animation && !self.playing() && self.tl.open.is_some_and(|o| self.cur.get(o).is_some_and(|i| i.is_a("Animation") && i.parent.is_some()))
    }
    pub fn recording(&self) -> bool {
        self.animating() && self.tl.record && !self.tl.previewing
    }
    /// The open animation, its parent and its keys.
    pub fn animation(&mut self) -> Option<(Id, Id, Anim)> {
        let id = self.tl.open?;
        let i = self.design().get(id)?;
        let (text, owner) = (i.str(P::Tracks), i.parent?);
        if self.tl.parsed.as_ref().is_none_or(|p| p.0 != text) {
            let a = match Anim::parse(&text) {
                Ok(a) => a,
                Err(e) => {
                    self.say(Level::Error, format!("This animation cannot be read: {e}"));
                    Anim::default()
                }
            };
            self.tl.parsed = Some((text, a));
        }
        Some((id, owner, self.tl.parsed.as_ref().unwrap().1.clone()))
    }
    /// Saves changed keys into the open animation. Call `mark` first.
    pub fn store_animation(&mut self, id: Id, mut a: Anim) {
        a.tracks.retain(|t| !t.keys.is_empty());
        if a.origin.is_none() {
            a.origin = self.cur.get(id).and_then(|i| i.parent).and_then(|o| self.at_rest(|e| e.cur.world_cframe(o)));
        }
        let end = a.last_key();
        if self.cur.get(id).is_some_and(|i| i.num(P::Length) < end) {
            self.set(id, P::Length, Value::Num((end as f64 * 1000.0).round() / 1000.0));
        }
        self.set(id, P::Tracks, Value::str(&a.text()));
        self.tl.parsed = None;
        self.tl.dirty = true;
    }
    /// Runs something that must see the design instead of the previewed moment.
    fn at_rest<T>(&mut self, f: impl FnOnce(&mut Editor) -> T) -> T {
        let pose = std::mem::take(&mut self.tl.shown);
        let rest = std::mem::take(&mut self.tl.rest);
        for (i, p, v) in &rest {
            let _ = self.cur.set_silent(*i, *p, v.clone());
        }
        let r = f(self);
        for (i, p, v) in &pose {
            let _ = self.cur.set_silent(*i, *p, v.clone());
        }
        (self.tl.shown, self.tl.rest) = (pose, rest);
        r
    }
    /// Puts the design back. The next frame shows the moment again if the tab is still open.
    pub(super) fn unpose(&mut self) {
        for (i, p, v) in std::mem::take(&mut self.tl.rest) {
            let _ = self.cur.set_silent(i, p, v);
        }
        self.tl.shown.clear();
        self.tl.seen = None;
        self.tl.dirty = true;
    }
    /// Forgets the preview after `cur` was replaced by a clean copy.
    pub(super) fn forget_pose(&mut self) {
        self.tl.rest.clear();
        self.tl.shown.clear();
        self.tl.seen = None;
        self.tl.parsed = None;
        self.tl.picks.clear();
        self.tl.dirty = true;
    }
    /// A copy of the tree as it is saved, without the previewed moment.
    pub(super) fn clean(&self) -> Dom {
        let mut d = self.cur.clone();
        for (i, p, v) in &self.tl.rest {
            let _ = d.set_silent(*i, *p, v.clone());
        }
        d
    }

    /// Once per frame after the panels: records edits and shows the current moment.
    pub(super) fn animate(&mut self, dt: f32) {
        if !self.animating() {
            if !self.tl.rest.is_empty() || self.tl.seen.is_some() {
                self.unpose();
            }
            self.tl.previewing = false;
            self.tl.hot = false;
            return;
        }
        if self.recording() {
            self.record_edits();
        } else {
            self.keep_edits();
        }
        let Some((id, owner, a)) = self.animation() else { return };
        if self.tl.previewing {
            let i = self.cur.get(id).unwrap();
            let (len, speed, looped) = (i.num(P::Length).max(0.001), i.num(P::PlaybackSpeed), i.bool(P::Looped));
            let t = self.tl.time + dt * speed;
            self.tl.time = if looped { t.rem_euclid(len) } else { t.clamp(0.0, len) };
            if !looped && (t >= len || t < 0.0) {
                self.tl.previewing = false;
            }
            self.tl.dirty = true;
        }
        let stale = self.tl.seen.as_ref().is_some_and(|s| s.0 != self.cur.version);
        if !self.tl.dirty && !stale {
            return;
        }
        self.tl.dirty = false;
        for (i, p, v) in std::mem::take(&mut self.tl.rest) {
            let _ = self.cur.set_silent(i, p, v);
        }
        self.tl.shown.clear();
        self.tl.shift = match (a.origin, self.cur.world_cframe(owner)) {
            (Some(o), Some(now)) if o.pos.distance(now.pos) > 1e-4 || o.rot.angle_between(now.rot) > 1e-3 => now.mul(&o.inverse()),
            _ => CFrame::IDENTITY,
        };
        for (i, p, v) in a.pose(&self.cur, owner, self.tl.shift, self.tl.time) {
            let Some(old) = self.cur.read(i, p) else { continue };
            if self.cur.set_silent(i, p, v).is_ok() {
                self.tl.rest.push((i, p, old));
                self.tl.shown.push((i, p, self.cur.read(i, p).unwrap()));
            }
        }
        if self.tl.previewing {
            self.tl.seen = None;
        } else {
            self.tl.seen = Some((self.cur.version, self.cur.clone()));
        }
    }
    /// With recording off, an edit changes the design and the preview stays on top of it.
    fn keep_edits(&mut self) {
        for k in 0..self.tl.shown.len() {
            let (i, p, v) = self.tl.shown[k].clone();
            if let Some(now) = self.cur.read(i, p).filter(|n| !near(n, &v)) {
                self.tl.rest[k].2 = now.clone();
                self.tl.shown[k].2 = now;
                self.tl.dirty = true;
            }
        }
    }
    /// Turns what changed since the last frame into keys at the playhead.
    fn record_edits(&mut self) {
        let Some((version, seen)) = self.tl.seen.take() else { return };
        if version == self.cur.version {
            self.tl.seen = Some((version, seen));
            return;
        }
        let Some((id, owner, mut a)) = self.animation() else { return };
        let mut edits = vec![];
        let mut look = |i: Id, now: &crate::dom::Instance| {
            let Some(old) = seen.get(i) else { return };
            for ((d, v), (_, o)) in now.props().zip(old.props()) {
                if !near(v, o) && *v != Value::Nil && can_animate(&self.cur, i, d.id) {
                    edits.push((i, d.id, o.clone(), v.clone()));
                }
            }
        };
        look(owner, self.cur.get(owner).unwrap());
        self.cur.walk(owner, &mut look);
        if edits.is_empty() {
            return;
        }
        let t = self.tl.time;
        for (i, p, old, new) in edits {
            self.key_value(&mut a, owner, i, p, Some(old), new, t);
            // A part that swings around its hinge needs both halves of its place.
            let other = match p {
                P::Position => P::Rotation,
                P::Rotation => P::Position,
                _ => continue,
            };
            let pin = self.cur.get(i).unwrap().try_get(P::PivotOffset).and_then(|v| v.as_vec3());
            if pin.is_some_and(|p| p != Vec3::ZERO) {
                let now = self.cur.read(i, other).unwrap();
                let old = seen.get(i).unwrap().get(other).clone();
                self.key_value(&mut a, owner, i, other, Some(old), now, t);
            }
        }
        // The steps of this edit were already marked by whatever made it.
        self.store_animation(id, a);
    }
    /// Adds one key. A property that had no track yet also gets a key at the start, so the
    /// animation begins with what was there before.
    fn key_value(&mut self, a: &mut Anim, owner: Id, i: Id, p: P, before: Option<Value>, now: Value, t: f32) {
        let Some(target) = target_path(&self.cur, owner, i) else {
            let n = self.name(i);
            return self.toast(format!("Another object here is also called {n}. Rename one of them to animate it."));
        };
        let place = self.cur.get(i).is_some_and(|i| i.is_a("BasePart") || i.is_a("Camera"));
        let back = self.tl.shift.inverse();
        let home = |v: Value| match (p, v) {
            (P::Position, Value::Vec3(v)) if place => Value::Vec3(back.pos + back.rot * v),
            (P::Rotation, Value::Vec3(v)) if place && back.rot.angle_between(glam::Quat::IDENTITY) > 1e-4 => Value::Vec3(quat_to_euler(back.rot * euler_to_quat(v))),
            (_, v) => v,
        };
        let k = a.track(&target, p).unwrap_or_else(|| {
            let mut tr = Track { target: target.clone(), prop: p, keys: vec![] };
            if let Some(b) = before.filter(|_| t > 0.0) {
                self.tl.rest.push((i, p, b.clone()));
                self.tl.shown.push((i, p, now.clone()));
                tr.put(0.0, home(b));
            }
            // Keep the rows of one object together.
            let at = a.tracks.iter().rposition(|o| o.target == target).map_or(a.tracks.len(), |n| n + 1);
            a.tracks.insert(at, tr);
            at
        });
        let mut v = home(now);
        // Turning past half a circle keeps counting, so 350 to 10 degrees goes the short way.
        if let (P::Rotation, Value::Vec3(r), Some(prev)) = (p, &mut v, a.tracks[k].keys.iter().rfind(|x| x.time < t - 0.0015).and_then(|x| x.value.as_vec3())) {
            for n in 0..3 {
                r[n] += ((prev[n] - r[n]) / 360.0).round() * 360.0;
            }
        }
        a.tracks[k].put(t, v);
    }

    pub fn new_animation(&mut self) {
        let parent = match self.sel.last().copied().filter(|s| self.cur.exists(*s)) {
            Some(s) if self.cur.get(s).unwrap().is_a("Animation") || self.cur.get(s).unwrap().is_a("LuaSourceContainer") => self.cur.get(s).unwrap().parent.unwrap(),
            Some(s) if !self.is_fixed(s) => s,
            _ => self.scene,
        };
        self.unpose();
        let id = self.insert("Animation", Some(parent));
        self.open_animation(id);
        // The object itself stays selected, ready to be moved.
        if parent != self.scene {
            self.sel = vec![parent];
        }
    }
    pub fn open_animation(&mut self, id: Id) {
        self.unpose();
        self.bot.tab = super::bottom::Tab::Animation;
        self.tab = super::Tab::Scene;
        self.tl.open = Some(id);
        (self.tl.time, self.tl.zoom, self.tl.scroll, self.tl.down) = (0.0, 0.0, 0.0, 0.0);
        self.tl.previewing = false;
        self.tl.picks.clear();
    }
    pub fn seek(&mut self, t: f32) {
        self.tl.time = t;
        self.tl.dirty = true;
    }
    /// Adds keys at the playhead: for the tracks of the selected objects, or their place when
    /// they have none yet.
    pub fn add_keys(&mut self) {
        let Some((id, owner, mut a)) = self.animation() else { return };
        let inside: Vec<Id> = self.sel.iter().copied().filter(|s| *s == owner || self.cur.is_descendant(*s, owner)).filter(|s| *s != id).collect();
        let t = self.tl.time;
        let mut n = 0;
        self.mark("");
        for i in inside {
            let Some(target) = target_path(&self.cur, owner, i) else { continue };
            let mut props: Vec<P> = a.tracks.iter().filter(|t| t.target == target).map(|t| t.prop).collect();
            if props.is_empty() {
                let wanted: &[P] = if self.cur.get(i).unwrap().is_a("GuiObject") { &[P::Position] } else { &[P::Position, P::Rotation] };
                props = wanted.iter().copied().filter(|p| can_animate(&self.cur, i, *p)).collect();
            }
            for p in props {
                let v = self.cur.read(i, p).unwrap();
                self.key_value(&mut a, owner, i, p, None, v, t);
                n += 1;
            }
        }
        if n == 0 {
            let o = self.name(owner);
            self.undo.pop();
            return self.toast(format!("Select {o} or something inside it, then add a key"));
        }
        self.store_animation(id, a);
    }
    fn delete_picks(&mut self) {
        let Some((id, _, mut a)) = self.animation() else { return };
        let picks = std::mem::take(&mut self.tl.picks);
        if picks.is_empty() {
            return;
        }
        self.mark("");
        for (n, t) in a.tracks.iter_mut().enumerate() {
            let mut k = 0;
            t.keys.retain(|_| {
                k += 1;
                !picks.contains(&Pick::Key(n, k - 1))
            });
        }
        let mut k = 0;
        a.markers.retain(|_| {
            k += 1;
            !picks.contains(&Pick::Mark(k - 1))
        });
        self.store_animation(id, a);
    }
    /// Keys pressed while the mouse is over the timeline.
    pub(super) fn timeline_keys(&mut self, ctx: &egui::Context) {
        let hit = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if hit(Key::Delete) || hit(Key::Backspace) {
            self.delete_picks();
        }
        if hit(Key::K) {
            self.add_keys();
        }
        if hit(Key::Space) {
            self.preview(!self.tl.previewing);
        }
        for (k, d) in [(Key::ArrowLeft, -STEP), (Key::ArrowRight, STEP)] {
            if hit(k) {
                self.seek(stick(self.tl.time + d, false));
            }
        }
        let (c, v) = ctx.input_mut(|i| {
            let c = i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut));
            let v = i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
            i.events.retain(|e| !matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            (c, v)
        });
        if c {
            if let Some((_, _, a)) = self.animation() {
                let keys: Vec<_> = self.tl.picks.iter().filter_map(|p| if let Pick::Key(t, k) = p { Some((a.tracks[*t].target.clone(), a.tracks[*t].prop, a.tracks[*t].keys[*k].clone())) } else { None }).collect();
                if !keys.is_empty() {
                    let first = keys.iter().map(|k| k.2.time).fold(f32::MAX, f32::min);
                    self.tl.clip = keys.into_iter().map(|(t, p, k)| (t, p, animation::Key { time: k.time - first, ..k })).collect();
                    ctx.copy_text("Keyframes".into());
                }
            }
        }
        if v && !self.tl.clip.is_empty() {
            if let Some((id, _, mut a)) = self.animation() {
                self.mark("");
                let t0 = self.tl.time;
                let clip = self.tl.clip.clone();
                let mut places = vec![];
                for (target, p, k) in clip {
                    if let Some(n) = a.track(&target, p) {
                        a.tracks[n].put(t0 + k.time, k.value);
                        let at = a.tracks[n].key_at(t0 + k.time).unwrap();
                        (a.tracks[n].keys[at].style, a.tracks[n].keys[at].dir) = (k.style, k.dir);
                        places.push((n, t0 + k.time));
                    }
                }
                self.tl.picks = places.iter().filter_map(|(n, t)| Some(Pick::Key(*n, a.tracks[*n].key_at(*t)?))).collect();
                self.store_animation(id, a);
            }
        }
    }
    fn preview(&mut self, on: bool) {
        if on {
            let len = self.tl.open.and_then(|o| self.cur.get(o)).map_or(0.0, |i| i.num(P::Length));
            if self.tl.time >= len - 1e-4 {
                self.tl.time = 0.0;
            }
        }
        self.tl.previewing = on;
        self.tl.dirty = true;
    }

    // ---- interface ----
    /// Where a moment of a row is on screen. Row 0 is the markers, as listed on the left.
    pub fn timeline_at(&self, row: usize, t: f32) -> Pos2 {
        let (r, scale, scroll, _) = self.tl.layout.as_ref().expect("the timeline is shown");
        pos2(r.left() + 10.0 + t * scale - scroll, r.top() + RULER + ROW * (row as f32 + 0.5) - self.tl.down)
    }
    /// The moment on the ruler, for scrubbing.
    pub fn ruler_at(&self, t: f32) -> Pos2 {
        pos2(self.timeline_at(0, t).x, self.tl.layout.as_ref().unwrap().0.top() + RULER * 0.5)
    }
    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        let s = Shades::from(ui);
        if self.playing() {
            ui.add_space(26.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("Stop the game to edit animations").color(s.dim)));
            return;
        }
        // Selecting an Animation in the tree opens it.
        if let [one] = self.sel[..] {
            if self.tl.open != Some(one) && self.cur.get(one).is_some_and(|i| i.is_a("Animation")) {
                self.open_animation(one);
            }
        }
        let all: Vec<(Id, String)> = self.cur.descendants(self.scene).into_iter().chain(self.cur.descendants(self.cur.storage)).filter(|i| self.cur.get(*i).unwrap().is_a("Animation")).map(|i| (i, self.label_of(i))).collect();
        if !all.iter().any(|a| Some(a.0) == self.tl.open) {
            self.unpose();
            self.tl.open = None;
        }
        if self.tl.open.is_none() {
            ui.add_space(22.0);
            ui.vertical_centered(|ui| {
                let what = self.sel.last().filter(|s| !self.is_fixed(**s)).map_or("the whole scene".to_string(), |s| self.name(*s));
                ui.label(RichText::new("Animations move objects, turn them, and change any other property over time.").color(s.dim));
                ui.add_space(8.0);
                if ui.button(format!("New animation for {what}")).clicked() {
                    self.new_animation();
                }
                if !all.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Open:").color(s.dim));
                        for (id, n) in &all {
                            if ui.button(n).clicked() {
                                self.open_animation(*id);
                            }
                        }
                    });
                }
            });
            return;
        }
        let Some((id, owner, a)) = self.animation() else { return };
        self.timeline_bar(ui, id, owner, &a, &all);
        let Some((id, owner, a)) = self.animation() else { return };
        self.timeline_body(ui, id, owner, a);
    }
    fn label_of(&self, id: Id) -> String {
        let p = self.cur.get(id).and_then(|i| i.parent).map(|p| self.name(p)).unwrap_or_default();
        format!("{p}.{}", self.name(id))
    }
    fn timeline_bar(&mut self, ui: &mut Ui, id: Id, owner: Id, a: &Anim, all: &[(Id, String)]) {
        let s = Shades::from(ui);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, s.line));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut bar;
        ui.spacing_mut().item_spacing.x = 5.0;
        ComboBox::from_id_salt("which animation").selected_text(self.label_of(id)).width(150.0).show_ui(ui, |ui| {
            for (o, n) in all {
                if ui.selectable_label(*o == id, n).clicked() {
                    self.open_animation(*o);
                }
            }
            ui.separator();
            if ui.button("New animation").clicked() {
                self.new_animation();
                ui.close();
            }
        });
        if glyph_button(ui, Glyph::Start, false, None, "To the start").clicked() {
            self.tl.previewing = false;
            self.seek(0.0);
        }
        let on = self.tl.previewing;
        if glyph_button(ui, if on { Glyph::Pause } else { Glyph::Play }, on, None, "Preview (Space)").clicked() {
            self.preview(!on);
        }
        let rec = self.tl.record;
        if glyph_button(ui, Glyph::Record, rec, Some(if rec { RED } else { s.dim }), "Recording: changing an object adds keys at the playhead").clicked() {
            self.tl.record = !rec;
            self.tl.dirty = true;
        }
        let mut t = self.tl.time;
        if ui.add(DragValue::new(&mut t).range(0.0..=3600.0).speed(0.01).max_decimals(3).suffix(" s")).on_hover_text("Playhead").changed() {
            self.seek(t);
        }
        let i = self.cur.get(id).unwrap();
        let (mut len, mut looped) = (i.num(P::Length), i.bool(P::Looped));
        ui.label(RichText::new("of").color(s.dim));
        if ui.add(DragValue::new(&mut len).range(0.05..=3600.0).speed(0.01).max_decimals(3).suffix(" s")).on_hover_text("Length of the animation").changed() {
            self.mark("anim length");
            self.set(id, P::Length, Value::Num((len as f64 * 1000.0).round() / 1000.0));
        }
        if ui.checkbox(&mut looped, "Loop").changed() {
            self.mark("");
            self.set(id, P::Looped, Value::Bool(looped));
        }
        let mut auto = self.cur.get(id).unwrap().bool(P::Playing);
        if ui.checkbox(&mut auto, "Autoplay").on_hover_text("Starts when the scene starts. Otherwise a script calls :Play()").changed() {
            self.mark("");
            self.set(id, P::Playing, Value::Bool(auto));
        }
        ui.separator();
        if ui.button("Add key").on_hover_text("Keep the selected object as it is now at the playhead (K)").clicked() {
            self.add_keys();
        }
        let chosen = self.sel.last().copied().filter(|i| *i == owner || self.cur.is_descendant(*i, owner)).filter(|i| *i != id);
        ui.menu_button("Add property", |ui| match chosen {
            None => {
                ui.label(format!("Select {} or something inside it first", self.name(owner)));
            }
            Some(c) => {
                let target = target_path(&self.cur, owner, c).unwrap_or_default();
                let class = self.cur.get(c).unwrap().class;
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    ui.set_min_width(170.0);
                    let mut cat = "";
                    for d in &class.props {
                        if !can_animate(&self.cur, c, d.id) || a.track(&target, d.id).is_some() || *self.cur.get(c).unwrap().get(d.id) == Value::Nil {
                            continue;
                        }
                        if d.category != cat {
                            cat = d.category;
                            ui.label(RichText::new(cat).color(s.dim).size(11.5));
                        }
                        if ui.button(d.id.name()).on_hover_text(d.doc.replace('`', "")).clicked() {
                            let v = self.cur.get(c).unwrap().get(d.id).clone();
                            let mut a = a.clone();
                            self.mark("");
                            self.key_value(&mut a, owner, c, d.id, None, v, self.tl.time);
                            self.store_animation(id, a);
                            ui.close();
                        }
                    }
                });
            }
        });
    }
    /// Easing of the selected keys, or the name of the selected marker, above the track names.
    fn pick_bar(&mut self, ui: &mut Ui, id: Id, a: &Anim) {
        let keys: Vec<(usize, usize)> = self.tl.picks.iter().filter_map(|p| if let Pick::Key(t, k) = p { Some((*t, *k)) } else { None }).filter(|(t, k)| a.tracks.get(*t).is_some_and(|t| *k < t.keys.len())).collect();
        if let Some((t, k)) = keys.first() {
            let first = &a.tracks[*t].keys[*k];
            let (mut style, mut dir) = (first.style, first.dir);
            let styles = ENUMS.iter().find(|e| e.0 == "EasingStyle").unwrap().1;
            ComboBox::from_id_salt("ease style").selected_text(style).width(84.0).show_ui(ui, |ui| {
                for n in styles.iter().chain([&HOLD]) {
                    ui.selectable_value(&mut style, *n, *n);
                }
            });
            if style != HOLD && style != "Linear" {
                ComboBox::from_id_salt("ease dir").selected_text(dir).width(58.0).show_ui(ui, |ui| {
                    for n in ["In", "Out", "InOut"] {
                        ui.selectable_value(&mut dir, n, n);
                    }
                });
            }
            if (style, dir) != (first.style, first.dir) {
                let mut a = a.clone();
                for (t, k) in &keys {
                    (a.tracks[*t].keys[*k].style, a.tracks[*t].keys[*k].dir) = (style, dir);
                }
                self.mark("");
                self.store_animation(id, a);
            }
            if glyph_button(ui, Glyph::Close, false, None, "Delete the selected keys (Del)").clicked() {
                self.delete_picks();
            }
        } else if let [Pick::Mark(m)] = self.tl.picks[..] {
            if let Some((_, n)) = a.markers.get(m) {
                let mut n = n.clone();
                if ui.add(TextEdit::singleline(&mut n).desired_width(150.0).hint_text("Marker name")).on_hover_text("Scripts get this name from MarkerReached").changed() {
                    let mut a = a.clone();
                    a.markers[m].1 = n;
                    self.mark("marker name");
                    self.store_animation(id, a);
                }
                if glyph_button(ui, Glyph::Close, false, None, "Delete the marker (Del)").clicked() {
                    self.delete_picks();
                }
            }
        }
    }
    fn timeline_body(&mut self, ui: &mut Ui, id: Id, owner: Id, a: Anim) {
        let s = Shades::from(ui);
        let all = ui.available_rect_before_wrap();
        let area = Rect::from_min_max(pos2(all.left() + NAMES, all.top()), all.max);
        let len = self.cur.get(id).unwrap().num(P::Length);
        let span = len.max(a.last_key()).max(0.1);
        let fit = ((area.width() - 40.0) / span).max(4.0);
        let scale = if self.tl.zoom > 0.0 { self.tl.zoom } else { fit };
        // The rows, objects in the order they were first keyed.
        let mut rows = vec![Row::Markers];
        let mut names: Vec<&str> = vec![];
        for t in &a.tracks {
            if !names.contains(&t.target.as_str()) {
                names.push(&t.target);
            }
        }
        for n in names {
            rows.push(Row::Object(n.to_string()));
            rows.extend(a.tracks.iter().enumerate().filter(|t| t.1.target == n).map(|t| Row::Track(t.0)));
        }
        let most = (rows.len() as f32 * ROW + 8.0 - (area.height() - RULER)).max(0.0);
        self.tl.down = self.tl.down.clamp(0.0, most);
        self.tl.scroll = self.tl.scroll.clamp(0.0, ((span + 1.0) * scale - area.width() * 0.5).max(0.0));
        self.tl.layout = Some((area, scale, self.tl.scroll, rows.clone()));

        let input = ui.input(|i| i.clone());
        let mouse = input.pointer.latest_pos().filter(|p| all.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        self.tl.hot = mouse.is_some();
        if let Some(m) = mouse {
            let wheel = input.raw_scroll_delta;
            if input.modifiers.command && wheel.y != 0.0 {
                // Zooms around the mouse.
                let t = (m.x - area.left() - 10.0 + self.tl.scroll) / scale;
                let z = (scale * (wheel.y * 0.004).exp()).clamp(fit.min(20.0), 2000.0);
                self.tl.zoom = z;
                self.tl.scroll = t * z - (m.x - area.left() - 10.0);
            } else if input.modifiers.shift {
                self.tl.scroll -= wheel.x + wheel.y;
            } else {
                self.tl.scroll -= wheel.x;
                self.tl.down -= wheel.y;
            }
        }
        let free = input.modifiers.alt;
        let time_of = |e: &Editor, x: f32| (x - area.left() - 10.0 + e.tl.scroll) / scale;
        let row_of = |e: &Editor, y: f32| {
            let k = (y - area.top() - RULER + e.tl.down) / ROW;
            (k >= 0.0 && y > area.top() + RULER).then_some(k as usize).filter(|k| *k < rows.len())
        };

        let corner = Rect::from_min_size(all.min, vec2(NAMES, RULER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(corner.shrink2(vec2(8.0, 1.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().interact_size.y = 20.0;
            ui.spacing_mut().button_padding.y = 1.0;
            self.pick_bar(ui, id, &a);
        });
        let Some((_, _, a)) = self.animation() else { return };

        // ---- names ----
        let clip = Rect::from_min_max(pos2(all.left(), all.top() + RULER), pos2(area.left(), all.bottom()));
        let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let mut drop_track = None;
        for (n, row) in rows.iter().enumerate() {
            let y = self.timeline_at(n, 0.0).y;
            let r = Rect::from_min_max(pos2(all.left(), y - ROW * 0.5), pos2(area.left(), y + ROW * 0.5));
            if r.bottom() < clip.top() || r.top() > clip.bottom() {
                continue;
            }
            let hit = r.intersect(clip);
            let resp = ui.interact(hit, ui.id().with(("track", n)), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, 0.0, ui.visuals().faint_bg_color);
            }
            match row {
                Row::Markers => {
                    p.text(pos2(r.left() + 12.0, y), Align2::LEFT_CENTER, "Markers", FontId::proportional(12.5), s.dim);
                    resp.on_hover_text("Double-click this row on the right to add a marker. Scripts hear about it through MarkerReached.");
                }
                Row::Object(target) => {
                    let o = find_target(&self.cur, owner, target);
                    let n = target.rsplit('/').next().filter(|n| !n.is_empty()).map_or_else(|| self.name(owner), String::from);
                    let on = o.is_some_and(|o| self.sel.contains(&o));
                    if let Some(i) = o.and_then(|o| self.cur.get(o)) {
                        theme::class_icon(&p, Rect::from_center_size(pos2(r.left() + 18.0, y), vec2(13.0, 13.0)), i.class, &s);
                    }
                    p.text(pos2(r.left() + 30.0, y), Align2::LEFT_CENTER, &n, theme::bold(12.5), if o.is_none() { RED } else if on && s.dark { ACCENT } else { s.text });
                    match o {
                        Some(o) if resp.clicked() => self.sel = vec![o],
                        None => {
                            resp.on_hover_text(format!("{target} is gone or was renamed, so its keys do nothing"));
                        }
                        _ => {}
                    }
                }
                Row::Track(t) => {
                    let tr = &a.tracks[*t];
                    p.text(pos2(r.left() + 30.0, y), Align2::LEFT_CENTER, tr.prop.name(), FontId::proportional(12.5), s.text);
                    let hover = resp.hovered() || resp.contains_pointer();
                    let x = Rect::from_center_size(pos2(r.right() - 14.0, y), vec2(16.0, 16.0));
                    if hover {
                        let b = ui.interact(x, ui.id().with(("drop track", n)), Sense::click()).on_hover_text("Remove this track");
                        theme::glyph(&p, x.shrink(3.0), Glyph::Close, if b.hovered() { s.text } else { s.dim });
                        if b.clicked() {
                            drop_track = Some(*t);
                        }
                    }
                    let now = tr.at(self.tl.time);
                    let w = if hover { 26.0 } else { 10.0 };
                    if let Some(Value::Color(c)) = &now {
                        let c = c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
                        p.rect_filled(Rect::from_center_size(pos2(r.right() - w - 9.0, y), vec2(18.0, 11.0)), 2.0, Color32::from_rgb(c.x as u8, c.y as u8, c.z as u8));
                    } else if let Some(v) = now {
                        p.text(pos2(r.right() - w, y), Align2::RIGHT_CENTER, short(&v), FontId::proportional(11.5), s.dim);
                    }
                    if resp.clicked() {
                        self.tl.picks = (0..tr.keys.len()).map(|k| Pick::Key(*t, k)).collect();
                        if let Some(o) = find_target(&self.cur, owner, &tr.target) {
                            self.sel = vec![o];
                        }
                    }
                }
            }
        }

        // ---- keys ----
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        p.rect_filled(area, 0.0, s.line);
        let end = pos2(area.left() + 10.0 + len * scale - self.tl.scroll, 0.0).x;
        p.rect_filled(Rect::from_min_max(pos2(area.left(), area.top() + RULER), pos2(end.max(area.left()), area.bottom())), 0.0, s.panel);
        let keys_clip = p.with_clip_rect(Rect::from_min_max(pos2(area.left(), area.top() + RULER), area.max).intersect(p.clip_rect()));
        // Ruler: a label at least every 70 pixels.
        let big = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0].into_iter().find(|b| b * scale >= 70.0).unwrap_or(600.0);
        let mut k = (self.tl.scroll / scale / (big / 5.0)).floor().max(0.0) as i32;
        loop {
            let t = k as f32 * big / 5.0;
            let x = area.left() + 10.0 + t * scale - self.tl.scroll;
            if x > area.right() {
                break;
            }
            let main = k % 5 == 0;
            p.vline(x, (area.top() + if main { 12.0 } else { 18.0 })..=(area.top() + RULER), Stroke::new(1.0_f32, s.dim.gamma_multiply(0.6)));
            if main {
                p.text(pos2(x + 3.0, area.top() + 2.0), Align2::LEFT_TOP, format!("{}", (t * 100.0).round() / 100.0), FontId::proportional(10.5), s.dim);
                keys_clip.vline(x, area.top() + RULER..=area.bottom(), Stroke::new(1.0_f32, s.line));
            }
            k += 1;
        }
        let diamond = |at: Pos2, size: f32, hold: bool, fill: Color32, edge: Color32| {
            let pts = if hold {
                vec![at + vec2(-size, -size) * 0.8, at + vec2(size, -size) * 0.8, at + vec2(size, size) * 0.8, at + vec2(-size, size) * 0.8]
            } else {
                vec![at + vec2(0.0, -size), at + vec2(size, 0.0), at + vec2(0.0, size), at + vec2(-size, 0.0)]
            };
            keys_clip.add(Shape::convex_polygon(pts, fill, Stroke::new(1.0_f32, edge)));
        };
        // Every key on screen with where it is, for clicks.
        let mut spots: Vec<(Pos2, Vec<Pick>)> = vec![];
        for (n, row) in rows.iter().enumerate() {
            let y = self.timeline_at(n, 0.0).y;
            keys_clip.hline(area.x_range(), y + ROW * 0.5, Stroke::new(1.0_f32, s.line));
            match row {
                Row::Markers => {
                    for (m, (t, name)) in a.markers.iter().enumerate() {
                        let at = self.timeline_at(n, *t);
                        let on = self.tl.picks.contains(&Pick::Mark(m));
                        let c = if on { ACCENT } else { s.dim };
                        keys_clip.add(Shape::convex_polygon(vec![at + vec2(-4.5, -6.0), at + vec2(4.5, -6.0), at + vec2(0.0, 6.0)], c, Stroke::NONE));
                        keys_clip.text(at + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(11.5), if on { s.text } else { s.dim });
                        spots.push((at, vec![Pick::Mark(m)]));
                    }
                }
                Row::Object(target) => {
                    let mut at: Vec<(f32, Vec<Pick>)> = vec![];
                    for (t, tr) in a.tracks.iter().enumerate().filter(|t| t.1.target == *target) {
                        for (k, key) in tr.keys.iter().enumerate() {
                            match at.iter_mut().find(|x| (x.0 - key.time).abs() < 0.0015) {
                                Some(x) => x.1.push(Pick::Key(t, k)),
                                None => at.push((key.time, vec![Pick::Key(t, k)])),
                            }
                        }
                    }
                    for (t, picks) in at {
                        let c = self.timeline_at(n, t);
                        let on = picks.iter().all(|p| self.tl.picks.contains(p));
                        diamond(c, 4.5, false, if on { ACCENT } else { s.dim.gamma_multiply(0.7) }, s.panel);
                        spots.push((c, picks));
                    }
                }
                Row::Track(t) => {
                    let tr = &a.tracks[*t];
                    for w in tr.keys.windows(2) {
                        if !near(&w[0].value, &w[1].value) {
                            let (x, z) = (self.timeline_at(n, w[0].time), self.timeline_at(n, w[1].time));
                            keys_clip.line_segment([x, z], Stroke::new(if w[0].style == HOLD { 1.0_f32 } else { 3.0 }, s.dim.gamma_multiply(0.35)));
                        }
                    }
                    for (k, key) in tr.keys.iter().enumerate() {
                        let c = self.timeline_at(n, key.time);
                        let on = self.tl.picks.contains(&Pick::Key(*t, k));
                        diamond(c, 6.0, key.style == HOLD, if on { ACCENT } else { s.text }, s.panel);
                        spots.push((c, vec![Pick::Key(*t, k)]));
                    }
                }
            }
        }
        let head = area.left() + 10.0 + self.tl.time * scale - self.tl.scroll;
        let red = if self.recording() { RED } else { ACCENT };
        p.vline(head, area.top() + RULER * 0.6..=area.bottom(), Stroke::new(1.5_f32, red));
        p.add(Shape::convex_polygon(vec![pos2(head - 6.0, area.top() + 6.0), pos2(head + 6.0, area.top() + 6.0), pos2(head + 6.0, area.top() + 13.0), pos2(head, area.top() + 20.0), pos2(head - 6.0, area.top() + 13.0)], red, Stroke::NONE));

        // ---- mouse ----
        let resp = ui.interact(area, ui.id().with("timeline"), Sense::click_and_drag());
        let over = |q: Pos2| spots.iter().filter(|s| (s.0 - q).abs().max_elem() < 8.0).min_by(|a, b| a.0.distance(q).total_cmp(&b.0.distance(q))).map(|s| s.1.clone());
        if let Some(q) = resp.hover_pos() {
            if over(q).is_some() && q.y > area.top() + RULER {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
        if let (true, Some(q)) = (resp.is_pointer_button_down_on() && input.pointer.primary_pressed(), input.pointer.interact_pos()) {
            if q.y < area.top() + RULER {
                self.tl.previewing = false;
                self.tl.drag = Some(Drag::Scrub);
            } else if let Some(hit) = over(q) {
                let add = input.modifiers.command || input.modifiers.shift;
                let had = hit.iter().all(|h| self.tl.picks.contains(h));
                if add && had {
                    self.tl.picks.retain(|p| !hit.contains(p));
                } else {
                    if !add && !had {
                        self.tl.picks.clear();
                    }
                    self.tl.picks.extend(hit.iter().copied().filter(|_| !had));
                }
                self.tl.drag = Some(Drag::Keys { from: time_of(self, q.x), orig: a.clone(), picks: self.tl.picks.clone(), moved: false });
            } else {
                self.tl.drag = Some(Drag::Box(q));
            }
        }
        if let (Some(mut d), Some(q)) = (self.tl.drag.take(), input.pointer.latest_pos()) {
            let held = input.pointer.primary_down();
            match &mut d {
                Drag::Scrub => self.seek(stick(time_of(self, q.x).max(0.0), free)),
                Drag::Keys { from, orig, picks, moved } => {
                    let by = time_of(self, q.x) - *from;
                    if *moved || (by * scale).abs() > 4.0 {
                        if !*moved {
                            self.mark("");
                            *moved = true;
                        }
                        let (b, now) = shifted(orig, picks, by, free);
                        self.tl.picks = now;
                        self.store_animation(id, b);
                    }
                }
                Drag::Box(from) => {
                    let r = Rect::from_two_pos(*from, q);
                    if r.size().max_elem() > 4.0 {
                        p.rect(r, 0.0, ACCENT.gamma_multiply(0.12), Stroke::new(1.0_f32, ACCENT), egui::StrokeKind::Inside);
                    }
                    if !held {
                        let add = input.modifiers.command || input.modifiers.shift;
                        if !add {
                            self.tl.picks.clear();
                        }
                        for (at, picks) in &spots {
                            if r.contains(*at) && r.size().max_elem() > 4.0 {
                                for p in picks {
                                    if !self.tl.picks.contains(p) {
                                        self.tl.picks.push(*p);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if held {
                self.tl.drag = Some(d);
            }
        }
        if resp.double_clicked() {
            if let Some((q, row)) = resp.interact_pointer_pos().and_then(|q| Some((q, row_of(self, q.y)?))).filter(|(q, _)| over(*q).is_none()) {
                let t = stick(time_of(self, q.x), free);
                let mut b = a.clone();
                match &rows[row] {
                    Row::Markers => {
                        b.markers.push((t, format!("Marker{}", b.markers.len() + 1)));
                        b.markers.sort_by(|a, b| a.0.total_cmp(&b.0));
                        self.tl.picks = b.markers.iter().position(|m| m.0 == t).map(Pick::Mark).into_iter().collect();
                    }
                    Row::Track(n) => {
                        if let Some(v) = b.tracks[*n].at(t) {
                            b.tracks[*n].put(t, v);
                            self.tl.picks = b.tracks[*n].key_at(t).map(|k| Pick::Key(*n, k)).into_iter().collect();
                        }
                    }
                    Row::Object(target) => {
                        for tr in b.tracks.iter_mut().filter(|t| t.target == *target) {
                            if let Some(v) = tr.at(t) {
                                tr.put(t, v);
                            }
                        }
                    }
                }
                self.mark("");
                self.store_animation(id, b);
            }
        }
        if let Some(t) = drop_track {
            let mut b = a.clone();
            b.tracks.remove(t);
            self.tl.picks.clear();
            self.mark("");
            self.store_animation(id, b);
        }
        if a.tracks.is_empty() {
            let text = if self.tl.record { "Move the playhead, then move, turn or change the object. Each change becomes a key." } else { "Recording is off. Press the red button, or add keys with Add key." };
            p.text(pos2(area.center().x, area.center().y + 10.0), Align2::CENTER_CENTER, text, FontId::proportional(13.0), s.dim);
        }
        if self.tl.previewing {
            ui.ctx().request_repaint();
        }
    }
}
/// The animation with some keys moved in time, and where those keys ended up. A key dropped on
/// another one replaces it.
fn shifted(orig: &Anim, picks: &[Pick], by: f32, free: bool) -> (Anim, Vec<Pick>) {
    let mut b = orig.clone();
    let mut now = vec![];
    // Nothing moves before the start, and the spacing between the keys stays.
    let first = picks.iter().map(|p| time_at(orig, *p)).fold(f32::MAX, f32::min);
    let by = (stick((first + by).max(0.0), free) - first).max(-first);
    for (n, t) in b.tracks.iter_mut().enumerate() {
        let mine: Vec<usize> = picks.iter().filter_map(|p| if let Pick::Key(a, k) = p { (*a == n).then_some(*k) } else { None }).collect();
        if mine.is_empty() {
            continue;
        }
        let mut moved = vec![];
        let mut k = 0;
        t.keys.retain(|key| {
            k += 1;
            let m = mine.contains(&(k - 1));
            if m {
                moved.push(key.clone());
            }
            !m
        });
        for mut key in moved {
            key.time = ((key.time + by) * 1000.0).round() / 1000.0;
            if let Some(o) = t.key_at(key.time) {
                t.keys.remove(o);
            }
            let at = t.keys.partition_point(|k| k.time < key.time);
            now.push((n, key.time));
            t.keys.insert(at, key);
        }
    }
    let mut out: Vec<Pick> = now.iter().filter_map(|(n, t)| Some(Pick::Key(*n, b.tracks[*n].key_at(*t)?))).collect();
    let mut marks: Vec<(f32, String, bool)> = b.markers.iter().enumerate().map(|(n, m)| (m.0, m.1.clone(), picks.contains(&Pick::Mark(n)))).collect();
    for m in &mut marks {
        if m.2 {
            m.0 += by;
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.extend(marks.iter().enumerate().filter(|m| m.1 .2).map(|m| Pick::Mark(m.0)));
    b.markers = marks.into_iter().map(|m| (m.0, m.1)).collect();
    (b, out)
}
fn time_at(a: &Anim, p: Pick) -> f32 {
    match p {
        Pick::Key(t, k) => a.tracks.get(t).and_then(|t| t.keys.get(k)).map_or(0.0, |k| k.time),
        Pick::Mark(m) => a.markers.get(m).map_or(0.0, |m| m.0),
    }
}
