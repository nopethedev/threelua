//! Keyframe animation: the data inside an `Animation` object, reading values between keys and
//! playing it in a running game. The timeline in the editor edits the same data.
use crate::dom::{Dom, Id};
use crate::engine::World;
use crate::project::{json_value, value_json};
use crate::schema::P;
use crate::tween::ease;
use crate::types::*;
use glam::Vec3;
use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub time: f32,
    pub value: Value,
    /// How the value travels from this key to the next: an EasingStyle, or `Hold` to jump.
    pub style: &'static str,
    pub dir: &'static str,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Names from the animation's parent down to the object, joined by `/`. Empty is the parent.
    pub target: String,
    pub prop: P,
    /// Sorted by time.
    pub keys: Vec<Key>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Anim {
    /// Where the animation's parent was when the keys were made. Copies of it elsewhere play
    /// the same movement from their own place.
    pub origin: Option<CFrame>,
    pub tracks: Vec<Track>,
    pub markers: Vec<(f32, String)>,
}
pub const HOLD: &str = "Hold";
pub fn style_named(n: &str) -> Option<&'static str> {
    if n == HOLD {
        return Some(HOLD);
    }
    ENUMS.iter().find(|e| e.0 == "EasingStyle")?.1.iter().find(|s| **s == n).copied()
}
pub fn dir_named(n: &str) -> Option<&'static str> {
    ["In", "Out", "InOut"].into_iter().find(|d| *d == n)
}
/// Whether a property can have keyframes at all.
pub fn can_animate(dom: &Dom, id: Id, p: P) -> bool {
    let Some(i) = dom.get(id) else { return false };
    if i.is_a("LuaSourceContainer") || i.is_a("Animation") || matches!(p, P::Source | P::Name | P::Parent | P::CFrame | P::PivotOffset) {
        return false;
    }
    i.class.prop(p).is_some_and(|d| d.ty != PType::Ref)
}

impl Track {
    /// The value at a time. Before the first key it is the first, after the last the last.
    pub fn at(&self, t: f32) -> Option<Value> {
        let (a, b, k) = self.span(t)?;
        Some(if k <= 0.0 { a.value.clone() } else { a.value.lerp(&b.value, k).unwrap_or_else(|| a.value.clone()) })
    }
    /// The keys around a time and how far along it is between them, easing included.
    fn span(&self, t: f32) -> Option<(&Key, &Key, f32)> {
        let n = self.keys.partition_point(|k| k.time <= t);
        if n == 0 {
            let f = self.keys.first()?;
            return Some((f, f, 0.0));
        }
        let a = &self.keys[n - 1];
        let Some(b) = self.keys.get(n).filter(|_| a.style != HOLD) else { return Some((a, a, 0.0)) };
        let x = (t - a.time) / (b.time - a.time).max(1e-6);
        Some((a, b, ease(a.style, a.dir, x)))
    }
    pub fn key_at(&self, t: f32) -> Option<usize> {
        self.keys.iter().position(|k| (k.time - t).abs() < 0.0015)
    }
    /// Adds a key, or changes the one already at that time.
    pub fn put(&mut self, t: f32, value: Value) {
        if let Some(k) = self.key_at(t) {
            self.keys[k].value = value;
            return;
        }
        let n = self.keys.partition_point(|k| k.time <= t);
        let (style, dir) = match n.checked_sub(1).map(|p| &self.keys[p]) {
            Some(k) => (k.style, k.dir),
            None => ("Sine", "InOut"),
        };
        self.keys.insert(n, Key { time: t, value, style, dir });
    }
}

impl Anim {
    pub fn parse(text: &str) -> Result<Anim, String> {
        if text.trim().is_empty() {
            return Ok(Anim::default());
        }
        let j: J = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Anim::from_json(&j)
    }
    pub fn from_json(j: &J) -> Result<Anim, String> {
        let mut a = Anim { origin: None, ..Default::default() };
        if let Some(Value::CFrame(c)) = json_value(&j["origin"], PType::CFrame) {
            a.origin = Some(*c);
        }
        for t in j["tracks"].as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
            let target = t["target"].as_str().unwrap_or("").to_string();
            let name = t["property"].as_str().ok_or("a track has no property")?;
            let at = format!("track {target}.{name}");
            let prop = P::from_name(name).ok_or(format!("{at}: unknown property"))?;
            let ty = match t["type"].as_str() {
                Some(s) => type_named(s).ok_or(format!("{at}: unknown type {s}"))?,
                None => return Err(format!("{at}: no type")),
            };
            let mut keys = vec![];
            for k in t["keys"].as_array().ok_or(format!("{at}: no keys"))? {
                let time = k["time"].as_f64().filter(|t| t.is_finite() && *t >= 0.0).ok_or(format!("{at}: a key has no valid time"))? as f32;
                let value = json_value(&k["value"], ty).ok_or(format!("{at}: the value at {time} s is not a {}", ty.label()))?;
                let style = k["style"].as_str().unwrap_or("Sine");
                let dir = k["direction"].as_str().unwrap_or("InOut");
                keys.push(Key {
                    time,
                    value,
                    style: style_named(style).ok_or(format!("{at}: unknown easing {style}"))?,
                    dir: dir_named(dir).ok_or(format!("{at}: unknown direction {dir}"))?,
                });
            }
            keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            a.tracks.push(Track { target, prop, keys });
        }
        for m in j["markers"].as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
            if let (Some(t), Some(n)) = (m["time"].as_f64(), m["name"].as_str()) {
                a.markers.push((t as f32, n.to_string()));
            }
        }
        a.markers.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(a)
    }
    pub fn to_json(&self) -> J {
        let num = |v: f32| serde_json::from_str::<J>(&format!("{v}")).unwrap_or(json!(0));
        let tracks: Vec<J> = self
            .tracks
            .iter()
            .filter(|t| !t.keys.is_empty())
            .map(|t| {
                let keys: Vec<J> = t
                    .keys
                    .iter()
                    .map(|k| json!({ "time": num(k.time), "value": value_json(&k.value), "style": k.style, "direction": k.dir }))
                    .collect();
                json!({ "target": t.target, "property": t.prop.name(), "type": type_of(&t.keys[0].value), "keys": keys })
            })
            .collect();
        let mut j = json!({ "tracks": tracks });
        if let Some(o) = self.origin {
            j["origin"] = value_json(&Value::CFrame(Box::new(o)));
        }
        if !self.markers.is_empty() {
            j["markers"] = self.markers.iter().map(|(t, n)| json!({ "time": num(*t), "name": n })).collect();
        }
        j
    }
    pub fn text(&self) -> String {
        if self.tracks.iter().all(|t| t.keys.is_empty()) && self.markers.is_empty() {
            return String::new();
        }
        self.to_json().to_string()
    }
    pub fn last_key(&self) -> f32 {
        let k = self.tracks.iter().flat_map(|t| t.keys.last()).map(|k| k.time);
        k.chain(self.markers.iter().map(|m| m.0)).fold(0.0, f32::max)
    }
    pub fn track(&self, target: &str, p: P) -> Option<usize> {
        self.tracks.iter().position(|t| t.prop == p && t.target == target)
    }
    fn moves(&self, target: &str) -> bool {
        self.tracks.iter().any(|t| t.target == target && matches!(t.prop, P::Position | P::Rotation))
    }
    /// Every value at a time, ready to be written. `shift` takes the recorded places to where
    /// the animation's parent is now.
    pub fn pose(&self, dom: &Dom, owner: Id, shift: CFrame, t: f32) -> Vec<(Id, P, Value)> {
        let mut out = Vec::with_capacity(self.tracks.len());
        for tr in &self.tracks {
            let Some(id) = find_target(dom, owner, &tr.target) else { continue };
            let Some(mut v) = tr.at(t) else { continue };
            let i = dom.get(id).unwrap();
            if i.is_a("BasePart") || i.is_a("Camera") {
                if let (P::Position, Value::Vec3(p)) = (tr.prop, &mut v) {
                    let pin = i.try_get(P::PivotOffset).and_then(|v| v.as_vec3()).unwrap_or(Vec3::ZERO);
                    let turn = self.track(&tr.target, P::Rotation).map(|r| &self.tracks[r]);
                    if let (true, Some(r), Some((a, b, k))) = (pin != Vec3::ZERO, turn, tr.span(t)) {
                        // The pivot travels in a straight line and the part swings around it.
                        let q = |t: f32| euler_to_quat(r.at(t).and_then(|v| v.as_vec3()).unwrap_or(Vec3::ZERO));
                        let at = |k: &Key| k.value.as_vec3().unwrap_or(Vec3::ZERO) + q(k.time) * pin;
                        *p = at(a).lerp(at(b), k) - q(t) * pin;
                    }
                    *p = shift.pos + shift.rot * *p;
                }
                if let (P::Rotation, Value::Vec3(r)) = (tr.prop, &mut v) {
                    if shift.rot.angle_between(glam::Quat::IDENTITY) > 1e-4 {
                        *r = quat_to_euler(shift.rot * euler_to_quat(*r));
                    }
                }
            }
            out.push((id, tr.prop, v));
        }
        out
    }
}
fn type_named(s: &str) -> Option<PType> {
    Some(match s {
        "number" => PType::Num,
        "boolean" => PType::Bool,
        "string" => PType::Str,
        "Vector3" => PType::Vec3,
        "Vector2" => PType::Vec2,
        "Color3" => PType::Color,
        "UDim" => PType::UDim,
        "UDim2" => PType::UDim2,
        "NumberRange" => PType::Range,
        "NumberSequence" => PType::NumSeq,
        "ColorSequence" => PType::ColorSeq,
        _ => return None,
    })
}
/// Name of a value's type in saved animations. Enum items are saved by name.
pub fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Num(_) => "number",
        Value::Bool(_) => "boolean",
        Value::Vec3(_) => "Vector3",
        Value::Vec2(_) => "Vector2",
        Value::Color(_) => "Color3",
        Value::UDim(_) => "UDim",
        Value::UDim2(_) => "UDim2",
        Value::Range(..) => "NumberRange",
        Value::NumSeq(_) => "NumberSequence",
        Value::ColorSeq(_) => "ColorSequence",
        _ => "string",
    }
}
pub fn find_target(dom: &Dom, owner: Id, path: &str) -> Option<Id> {
    path.split('/').filter(|s| !s.is_empty()).try_fold(owner, |at, n| dom.find(at, n))
}
/// The path of `id` below `owner`. None when it is not below it, or when the names on the way
/// lead to another object.
pub fn target_path(dom: &Dom, owner: Id, id: Id) -> Option<String> {
    let mut names = vec![];
    let mut at = id;
    while at != owner {
        let i = dom.get(at)?;
        names.push(i.name.to_string());
        at = i.parent?;
    }
    names.reverse();
    let p = names.join("/");
    (find_target(dom, owner, &p) == Some(id)).then_some(p)
}
/// Whether the place of the animation's parent can be read while it plays: a model led by a
/// primary part that this animation does not move.
fn rides(dom: &Dom, owner: Id, a: &Anim) -> bool {
    let Some(i) = dom.get(owner).filter(|i| i.is_a("Model")) else { return false };
    let Some(p) = i.rf(P::PrimaryPart).filter(|p| dom.exists(*p)) else { return false };
    target_path(dom, owner, p).is_none_or(|t| !a.moves(&t))
}

// ---------------------------------------------------------------- playing

struct Playback {
    text: Arc<str>,
    anim: Arc<Anim>,
    /// What `TimePosition` was set to last, to notice a script changing it.
    shown: f32,
    started: bool,
    /// Time since Play, and how long it blends in.
    since: f32,
    fade: f32,
}
#[derive(Default)]
pub struct Animator {
    play: HashMap<Id, Playback>,
    /// Resting place of animated objects and where the last animation left them.
    rest: HashMap<Id, (CFrame, CFrame)>,
    pub cmds: Vec<(Id, Cmd)>,
    pub problems: Vec<String>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Cmd {
    Play(f32),
    Resume,
    Pause,
    Stop,
}
fn same(a: &CFrame, b: &CFrame) -> bool {
    a.pos.distance_squared(b.pos) < 1e-5 && a.rot.angle_between(b.rot) < 1e-3
}

fn rest_of(w: &mut World, owner: Id) {
    if !w.anims.rest.contains_key(&owner) {
        if let Some(c) = w.dom.world_cframe(owner) {
            w.anims.rest.insert(owner, (c, c));
        }
    }
}
/// Notes where animated objects stand before any script of a scene can touch them.
pub fn scene_started(w: &mut World, scene: Id) {
    for id in w.dom.descendants(scene) {
        let i = w.dom.get(id).unwrap();
        if let (true, Some(o)) = (i.is_a("Animation"), i.parent) {
            rest_of(w, o);
        }
    }
}

/// Advances animations. Those on characters run after the walk cycle, which they replace, and
/// everything else before physics, so moving platforms carry what stands on them.
pub fn step(w: &mut World, dt: f32, characters: bool) -> (Vec<Id>, Vec<(Id, String)>) {
    let (mut ended, mut marks) = (vec![], vec![]);
    let Some(scene) = w.active else { return (ended, marks) };
    let mut list = vec![];
    w.dom.walk(scene, &mut |id, i| {
        if i.is_a("Animation") {
            if let Some(o) = i.parent {
                list.push((id, o));
            }
        }
    });
    if !characters {
        // Forget what was destroyed.
        let d = &w.dom;
        w.anims.play.retain(|k, _| d.exists(*k));
        w.anims.rest.retain(|k, _| d.exists(*k));
    }
    let on_char = |w: &World, o: Id| w.chars.values().any(|c| c.model == o);
    list.retain(|(_, o)| on_char(w, *o) == characters);
    for (id, owner) in &list {
        rest_of(w, *owner);
        let text = w.dom.get(*id).unwrap().str(P::Tracks);
        if w.anims.play.get(id).is_none_or(|p| !Arc::ptr_eq(&p.text, &text) && p.text != text) {
            let anim = Anim::parse(&text).unwrap_or_else(|e| {
                w.anims.problems.push(format!("{}: {e}", w.dom.path(*id)));
                Anim::default()
            });
            let shown = w.dom.get(*id).unwrap().num(P::TimePosition);
            let old = w.anims.play.remove(id);
            let p = Playback { text, anim: Arc::new(anim), shown, started: false, since: 0.0, fade: 0.0 };
            w.anims.play.insert(*id, Playback { started: old.as_ref().is_some_and(|o| o.started), ..p });
        }
    }
    let mut pose_now = vec![];
    let cmds = std::mem::take(&mut w.anims.cmds);
    for (id, c) in cmds {
        if !list.iter().any(|l| l.0 == id) {
            if w.dom.exists(id) {
                w.anims.cmds.push((id, c)); // belongs to the other pass
            }
            continue;
        }
        let on = matches!(c, Cmd::Play(_) | Cmd::Resume);
        let _ = w.dom.set(id, P::Playing, Value::Bool(on));
        let p = w.anims.play.get_mut(&id).unwrap();
        match c {
            Cmd::Play(f) => {
                (p.shown, p.started, p.since, p.fade) = (0.0, false, 0.0, f);
                let _ = w.dom.set_silent(id, P::TimePosition, Value::Num(0.0));
            }
            Cmd::Stop => {
                (p.shown, p.started) = (0.0, false);
                let _ = w.dom.set_silent(id, P::TimePosition, Value::Num(0.0));
                pose_now.push(id);
            }
            _ => {}
        }
    }
    for (id, owner) in list {
        let Some(i) = w.dom.get(id) else { continue };
        let (on, t0) = (i.bool(P::Playing), i.num(P::TimePosition));
        let (len, speed, looped) = (i.num(P::Length).max(0.001), i.num(P::PlaybackSpeed), i.bool(P::Looped));
        let Some(p) = w.anims.play.get_mut(&id) else { continue };
        let moved = t0 != p.shown;
        if !on {
            p.started = false;
            if !moved && !pose_now.contains(&id) {
                continue;
            }
        }
        let anim = p.anim.clone();
        let fresh = on && !p.started;
        let mut t = t0.clamp(0.0, len);
        let mut done = false;
        if on {
            p.started = true;
            p.since += dt;
            let from = t;
            t += dt * speed;
            // Markers passed this frame, across the loop point too.
            let crossed = |a: f32, b: f32, first: bool| anim.markers.iter().filter(move |m| (m.0 > a || (first && m.0 == a)) && m.0 <= b).map(|m| m.1.clone()).collect::<Vec<_>>();
            if speed >= 0.0 {
                marks.extend(crossed(from, t.min(len), fresh || from == 0.0).into_iter().map(|m| (id, m)));
            }
            if t >= len || (speed < 0.0 && t <= 0.0) {
                if looped {
                    let over = t.rem_euclid(len);
                    if speed >= 0.0 {
                        marks.extend(crossed(0.0, over, true).into_iter().map(|m| (id, m)));
                    }
                    t = over;
                } else {
                    t = t.clamp(0.0, len);
                    done = true;
                }
            }
        }
        let blend = if on && p.fade > 0.0 { (p.since / p.fade).min(1.0) } else { 1.0 };
        p.shown = t;
        // Where the recorded places belong now.
        let mut shift = CFrame::IDENTITY;
        if let (Some(origin), Some(now)) = (anim.origin, w.dom.world_cframe(owner)) {
            let base = if rides(&w.dom, owner, &anim) {
                now
            } else {
                let (rest, last) = w.anims.rest.entry(owner).or_insert((now, now));
                if !same(last, &now) {
                    // Something other than an animation moved it, so its resting place moved too.
                    // A part that a script keeps turning still travels along the same line, unless
                    // the animation turns it as well.
                    let part = w.dom.get(owner).is_some_and(|i| i.is_a("BasePart"));
                    if part && anim.track("", P::Rotation).is_none() {
                        rest.pos += now.pos - last.pos;
                    } else {
                        *rest = now.mul(&last.inverse()).mul(rest);
                    }
                    *last = now;
                }
                *rest
            };
            if !same(&base, &origin) {
                shift = base.mul(&origin.inverse());
            }
        }
        for (target, prop, v) in anim.pose(&w.dom, owner, shift, t) {
            let v = match w.dom.read(target, prop).filter(|_| blend < 1.0) {
                Some(Value::Vec3(from)) if prop == P::Rotation => {
                    let to = euler_to_quat(v.as_vec3().unwrap_or(from));
                    Value::Vec3(quat_to_euler(euler_to_quat(from).slerp(to, blend)))
                }
                Some(from) => from.lerp(&v, blend).unwrap_or(v),
                None => v,
            };
            let r = if characters { w.dom.set_silent(target, prop, v) } else { w.dom.set(target, prop, v) };
            if let Err(e) = r {
                w.anims.problems.push(format!("{}: {e}", w.dom.path(id)));
            }
        }
        if let Some(c) = w.dom.world_cframe(owner) {
            if let Some(r) = w.anims.rest.get_mut(&owner) {
                r.1 = c;
            }
        }
        let _ = w.dom.set_silent(id, P::TimePosition, Value::Num(t as f64));
        // Stored as f64, read back as f32: compare what a script would see.
        w.anims.play.get_mut(&id).unwrap().shown = w.dom.get(id).unwrap().num(P::TimePosition);
        if done {
            let _ = w.dom.set(id, P::Playing, Value::Bool(false));
            w.anims.play.get_mut(&id).unwrap().started = false;
            ended.push(id);
        }
    }
    (ended, marks)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(t: f32, v: f64) -> Key {
        Key { time: t, value: Value::Num(v), style: "Linear", dir: "In" }
    }
    #[test]
    fn values_between_keys() {
        let mut t = Track { target: String::new(), prop: P::Transparency, keys: vec![key(1.0, 0.0), key(3.0, 1.0)] };
        let at = |t: &Track, x: f32| match t.at(x) {
            Some(Value::Num(n)) => n,
            _ => panic!(),
        };
        assert_eq!((at(&t, 0.0), at(&t, 2.0), at(&t, 9.0)), (0.0, 0.5, 1.0));
        t.keys[0].style = HOLD;
        assert_eq!((at(&t, 2.9), at(&t, 3.0)), (0.0, 1.0), "Hold waits, then jumps");
        t.put(2.0, Value::Num(7.0));
        assert_eq!(t.keys.len(), 3);
        t.put(2.0, Value::Num(8.0));
        assert_eq!((t.keys.len(), at(&t, 2.0)), (3, 8.0), "one key per moment");
    }
    #[test]
    fn saved_text_reads_back() {
        let mut a = Anim { origin: Some(CFrame::new(Vec3::new(1.0, 2.0, 3.0), glam::Quat::IDENTITY)), ..Default::default() };
        a.tracks.push(Track { target: "Door/Panel".into(), prop: P::Position, keys: vec![Key { time: 0.25, value: Value::Vec3(Vec3::new(0.1, 0.0, 5.0)), style: "Back", dir: "Out" }] });
        a.tracks.push(Track { target: "".into(), prop: P::Color, keys: vec![Key { time: 0.0, value: Value::Color(rgb(10, 20, 30)), style: HOLD, dir: "In" }] });
        a.markers.push((0.5, "Slam".into()));
        assert_eq!(Anim::parse(&a.text()).unwrap(), a);
        assert_eq!(Anim::parse("").unwrap(), Anim::default());
        assert!(Anim::parse(r#"{"tracks":[{"property":"Nope","type":"number","keys":[]}]}"#).unwrap_err().contains("unknown property"));
    }
    #[test]
    fn a_hinge_stays_put() {
        let mut d = Dom::new();
        let s = d.add("Scene", "S", d.scenes);
        let door = d.add("Part", "Door", s);
        d.set(door, P::PivotOffset, Value::Vec3(Vec3::new(-2.0, 0.0, 0.0))).unwrap();
        // Closed, then open by 90 degrees around the left edge.
        let hinge = Vec3::new(-2.0, 0.0, 0.0);
        let open = Vec3::new(0.0, 90.0, 0.0);
        let k = |t: f32, v: Vec3| Key { time: t, value: Value::Vec3(v), style: "Linear", dir: "In" };
        let end = hinge - euler_to_quat(open) * hinge;
        let a = Anim {
            tracks: vec![
                Track { target: "".into(), prop: P::Position, keys: vec![k(0.0, Vec3::ZERO), k(1.0, end)] },
                Track { target: "".into(), prop: P::Rotation, keys: vec![k(0.0, Vec3::ZERO), k(1.0, open)] },
            ],
            ..Default::default()
        };
        for t in [0.0, 0.3, 0.5, 0.9, 1.0] {
            let p = a.pose(&d, door, CFrame::IDENTITY, t);
            let (pos, rot) = (p[0].2.as_vec3().unwrap(), p[1].2.as_vec3().unwrap());
            let h = pos + euler_to_quat(rot) * hinge;
            assert!(h.distance(hinge) < 1e-4, "the hinge moved to {h} at {t}");
        }
    }
}
