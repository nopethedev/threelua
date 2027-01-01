//! The instance tree: every scene, part, light, script and UI element is a node in here.
use crate::schema::{class, ClassDef, P};
use crate::types::*;
use glam::Vec3;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Generational handle, safe to keep after the instance is destroyed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id {
    pub index: u32,
    pub gen: u32,
}
impl Id {
    pub fn to_u64(self) -> u64 {
        ((self.gen as u64) << 32) | self.index as u64
    }
    pub fn from_u64(v: u64) -> Id {
        Id { index: v as u32, gen: (v >> 32) as u32 }
    }
}

#[derive(Clone)]
pub struct Instance {
    pub class: &'static ClassDef,
    pub name: Arc<str>,
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    props: Box<[Value]>,
    pub attrs: BTreeMap<String, Value>,
    pub tags: Vec<String>,
}
impl Instance {
    /// Reads a property. Panics only if the class does not have it, which is an engine bug.
    #[track_caller]
    pub fn get(&self, p: P) -> &Value {
        match self.class.slot(p) {
            Some(s) => &self.props[s],
            None => panic!("{} has no property {}", self.class.name, p.name()),
        }
    }
    pub fn try_get(&self, p: P) -> Option<&Value> {
        self.class.slot(p).map(|s| &self.props[s])
    }
    pub fn vec3(&self, p: P) -> Vec3 {
        match self.try_get(p) {
            Some(Value::Vec3(v) | Value::Color(v)) => *v,
            _ => Vec3::ZERO,
        }
    }
    pub fn vec2(&self, p: P) -> glam::Vec2 {
        match self.try_get(p) {
            Some(Value::Vec2(v)) => *v,
            _ => glam::Vec2::ZERO,
        }
    }
    pub fn num(&self, p: P) -> f32 {
        match self.try_get(p) {
            Some(Value::Num(v)) => *v as f32,
            _ => 0.0,
        }
    }
    pub fn opt_num(&self, p: P) -> Option<f32> {
        match self.try_get(p) {
            Some(Value::Num(v)) => Some(*v as f32),
            _ => None,
        }
    }
    pub fn bool(&self, p: P) -> bool {
        matches!(self.try_get(p), Some(Value::Bool(true)))
    }
    pub fn str(&self, p: P) -> Arc<str> {
        match self.try_get(p) {
            Some(Value::Str(v)) => v.clone(),
            _ => Arc::from(""),
        }
    }
    pub fn en(&self, p: P) -> &'static str {
        match self.try_get(p) {
            Some(Value::Enum(v)) => v.name(),
            _ => "",
        }
    }
    pub fn udim2(&self, p: P) -> UDim2 {
        match self.try_get(p) {
            Some(Value::UDim2(v)) => *v,
            _ => UDim2::default(),
        }
    }
    pub fn udim(&self, p: P) -> UDim {
        match self.try_get(p) {
            Some(Value::UDim(v)) => *v,
            _ => UDim::default(),
        }
    }
    pub fn range(&self, p: P) -> (f32, f32) {
        match self.try_get(p) {
            Some(Value::Range(a, b)) => (*a, *b),
            _ => (0.0, 0.0),
        }
    }
    pub fn rf(&self, p: P) -> Option<Id> {
        match self.try_get(p) {
            Some(Value::Ref(v)) => *v,
            _ => None,
        }
    }
    pub fn cframe(&self) -> CFrame {
        CFrame::new(self.vec3(P::Position), euler_to_quat(self.vec3(P::Rotation)))
    }
    pub fn is_a(&self, c: &str) -> bool {
        self.class.is_a(c)
    }
    pub fn props(&self) -> impl Iterator<Item = (&crate::schema::PropDef, &Value)> {
        self.class.props.iter().map(|d| &**d).zip(self.props.iter())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Prop(Id, P),
    Attr(Id, String),
    /// The instance (root of a moved subtree) got a new parent.
    Parented { id: Id, old: Option<Id>, new: Option<Id> },
    /// About to be freed; handles stay readable until the log is drained.
    Destroyed(Id),
}

#[derive(Clone)]
struct Slot {
    gen: u32,
    inst: Option<Instance>,
}

#[derive(Clone)]
pub struct Dom {
    slots: Vec<Slot>,
    free: Vec<u32>,
    pub changes: Vec<Change>,
    /// Set while the game runs so that changes are only logged when somebody reads them.
    pub log: bool,
    pub root: Id,
    pub scenes: Id,
    pub storage: Id,
    pub global: Id,
    pub players: Id,
    /// Bumped on every mutation; cheap way for caches to notice that something happened.
    pub version: u64,
}

impl Default for Dom {
    fn default() -> Self {
        Self::new()
    }
}

impl Dom {
    pub fn new() -> Self {
        let z = Id { index: 0, gen: 0 };
        let mut d = Dom {
            slots: vec![],
            free: vec![],
            changes: vec![],
            log: false,
            root: z,
            scenes: z,
            storage: z,
            global: z,
            players: z,
            version: 1,
        };
        d.root = d.create("DataModel");
        d.get_mut(d.root).unwrap().name = Arc::from("game");
        for c in ["Scenes", "Storage", "Global", "Players"] {
            let i = d.create(c);
            d.set_parent(i, Some(d.root)).unwrap();
            match c {
                "Scenes" => d.scenes = i,
                "Storage" => d.storage = i,
                "Global" => d.global = i,
                _ => d.players = i,
            }
        }
        d
    }

    pub fn create(&mut self, class_name: &str) -> Id {
        self.try_create(class_name).unwrap_or_else(|| panic!("unknown class {class_name}"))
    }
    pub fn try_create(&mut self, class_name: &str) -> Option<Id> {
        let class = class(class_name)?;
        let inst = Instance {
            class,
            name: Arc::from(class.name),
            parent: None,
            children: vec![],
            props: class.props.iter().map(|p| p.default.clone()).collect(),
            attrs: BTreeMap::new(),
            tags: vec![],
        };
        Some(self.insert(inst))
    }
    fn insert(&mut self, inst: Instance) -> Id {
        self.version += 1;
        if let Some(index) = self.free.pop() {
            let s = &mut self.slots[index as usize];
            s.inst = Some(inst);
            Id { index, gen: s.gen }
        } else {
            self.slots.push(Slot { gen: 1, inst: Some(inst) });
            Id { index: self.slots.len() as u32 - 1, gen: 1 }
        }
    }
    /// Creates, names and parents in one go.
    pub fn add(&mut self, class: &str, name: &str, parent: Id) -> Id {
        let i = self.create(class);
        self.get_mut(i).unwrap().name = Arc::from(name);
        self.set_parent(i, Some(parent)).unwrap();
        i
    }

    pub fn get(&self, id: Id) -> Option<&Instance> {
        self.slots.get(id.index as usize).filter(|s| s.gen == id.gen)?.inst.as_ref()
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut Instance> {
        self.slots.get_mut(id.index as usize).filter(|s| s.gen == id.gen)?.inst.as_mut()
    }
    pub fn exists(&self, id: Id) -> bool {
        self.get(id).is_some()
    }
    pub fn count(&self) -> usize {
        self.slots.iter().filter(|s| s.inst.is_some()).count()
    }

    /// Writes a property with type checking and change tracking. Ok(false) means no change.
    pub fn set(&mut self, id: Id, p: P, v: Value) -> Result<bool, String> {
        let changed = self.set_silent(id, p, v)?;
        if changed && self.log {
            self.changes.push(Change::Prop(id, p));
        }
        Ok(changed)
    }
    /// Like `set` but never logged. Physics uses it, so moving parts do not fire `Changed`.
    pub fn set_silent(&mut self, id: Id, p: P, v: Value) -> Result<bool, String> {
        let inst = self.get_mut(id).ok_or("the object has been destroyed")?;
        if p == P::Name {
            let Value::Str(s) = v else { return Err(format!("Name expects a string, got {}", v.type_name())) };
            if inst.name == s {
                return Ok(false);
            }
            inst.name = s;
            self.version += 1;
            return Ok(true);
        }
        if p == P::CFrame && inst.class.slot(P::Position).is_some() && inst.class.slot(P::Rotation).is_some() {
            let Value::CFrame(c) = v else { return Err(format!("CFrame expects a CFrame, got {}", v.type_name())) };
            let a = self.set(id, P::Position, Value::Vec3(c.pos))?;
            let b = self.set(id, P::Rotation, Value::Vec3(quat_to_euler(c.rot)))?;
            return Ok(a || b);
        }
        let class = inst.class;
        let slot = class.slot(p).ok_or_else(|| format!("{} is not a valid member of {}", p.name(), class.name))?;
        let ty = class.props[slot].ty;
        let got = v.type_name();
        let shown = if let Value::Str(s) = &v { format!("\"{s}\"") } else { got.to_string() };
        let v = v.coerce(ty).ok_or_else(|| format!("{}.{} expects {}, got {}", class.name, p.name(), ty.label(), shown))?;
        let bad = match &v {
            Value::Num(n) => n.is_nan(),
            Value::Vec3(v) => !v.is_finite(),
            _ => false,
        };
        if bad {
            return Err(format!("{}.{} cannot be set to NaN or infinity", class.name, p.name()));
        }
        if inst.props[slot] == v {
            return Ok(false);
        }
        inst.props[slot] = v;
        self.version += 1;
        Ok(true)
    }
    /// Reads a property including the virtual ones.
    pub fn read(&self, id: Id, p: P) -> Option<Value> {
        let i = self.get(id)?;
        match p {
            P::Name => Some(Value::Str(i.name.clone())),
            P::Parent => Some(Value::Ref(i.parent)),
            P::CFrame if i.class.slot(P::Position).is_some() && matches!(i.try_get(P::Rotation), Some(Value::Vec3(_))) => {
                Some(Value::CFrame(Box::new(i.cframe())))
            }
            _ => i.try_get(p).cloned(),
        }
    }
    pub fn set_attr(&mut self, id: Id, name: &str, v: Value) {
        if let Some(i) = self.get_mut(id) {
            let same = i.attrs.get(name) == Some(&v) || (v == Value::Nil && !i.attrs.contains_key(name));
            if same {
                return;
            }
            if v == Value::Nil {
                i.attrs.remove(name);
            } else {
                i.attrs.insert(name.to_string(), v);
            }
            self.version += 1;
            if self.log {
                self.changes.push(Change::Attr(id, name.to_string()));
            }
        }
    }

    pub fn set_parent(&mut self, id: Id, parent: Option<Id>) -> Result<(), String> {
        let at = parent.and_then(|p| self.get(p)).map(|p| p.children.len()).unwrap_or(0);
        self.set_parent_at(id, parent, at)
    }
    pub fn set_parent_at(&mut self, id: Id, parent: Option<Id>, index: usize) -> Result<(), String> {
        let old = self.get(id).ok_or("the object has been destroyed")?.parent;
        if let Some(p) = parent {
            if !self.exists(p) {
                return Err("the new parent has been destroyed".into());
            }
            if p == id || self.is_descendant(p, id) {
                return Err(format!("cannot parent {} to itself or its own descendant", self.path(id)));
            }
        }
        let mut index = index;
        if let Some(o) = old {
            if let Some(oi) = self.get_mut(o) {
                if let Some(pos) = oi.children.iter().position(|c| *c == id) {
                    oi.children.remove(pos);
                    if Some(o) == parent && pos < index {
                        index -= 1;
                    }
                }
            }
        }
        if let Some(p) = parent {
            let ch = &mut self.get_mut(p).unwrap().children;
            let at = index.min(ch.len());
            ch.insert(at, id);
        }
        self.get_mut(id).unwrap().parent = parent;
        self.version += 1;
        if old != parent && self.log {
            self.changes.push(Change::Parented { id, old, new: parent });
        }
        Ok(())
    }

    /// Removes an instance and everything inside it.
    pub fn destroy(&mut self, id: Id) {
        if !self.exists(id) {
            return;
        }
        let _ = self.set_parent(id, None);
        let mut all = self.descendants(id);
        all.push(id);
        for d in all {
            if self.log {
                self.changes.push(Change::Destroyed(d));
            }
            let s = &mut self.slots[d.index as usize];
            s.inst = None;
            s.gen += 1;
            self.free.push(d.index);
        }
        self.version += 1;
    }

    pub fn children(&self, id: Id) -> &[Id] {
        self.get(id).map(|i| &i.children[..]).unwrap_or(&[])
    }
    pub fn descendants(&self, id: Id) -> Vec<Id> {
        let mut out = vec![];
        self.walk(id, &mut |c, _| out.push(c));
        out
    }
    /// Depth-first visit of everything below `id`.
    pub fn walk<'a>(&'a self, id: Id, f: &mut impl FnMut(Id, &'a Instance)) {
        let Some(i) = self.get(id) else { return };
        for c in &i.children {
            if let Some(ci) = self.get(*c) {
                f(*c, ci);
                if !ci.children.is_empty() {
                    self.walk(*c, f);
                }
            }
        }
    }
    pub fn is_descendant(&self, id: Id, ancestor: Id) -> bool {
        let mut cur = self.get(id).and_then(|i| i.parent);
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.get(c).and_then(|i| i.parent);
        }
        false
    }
    pub fn find(&self, parent: Id, name: &str) -> Option<Id> {
        self.children(parent).iter().copied().find(|c| self.get(*c).is_some_and(|i| &*i.name == name))
    }
    pub fn find_class(&self, parent: Id, class: &str) -> Option<Id> {
        self.children(parent).iter().copied().find(|c| self.get(*c).is_some_and(|i| i.is_a(class)))
    }
    /// First descendant of a class, searching depth first.
    pub fn find_deep(&self, parent: Id, class: &str) -> Option<Id> {
        for c in self.children(parent) {
            if self.get(*c)?.is_a(class) {
                return Some(*c);
            }
            if let Some(f) = self.find_deep(*c, class) {
                return Some(f);
            }
        }
        None
    }
    pub fn ancestor_of_class(&self, id: Id, class: &str) -> Option<Id> {
        let mut cur = self.get(id)?.parent;
        while let Some(c) = cur {
            let i = self.get(c)?;
            if i.is_a(class) {
                return Some(c);
            }
            cur = i.parent;
        }
        None
    }
    /// Scene that contains `id` (or `id` itself when it is a scene).
    pub fn scene_of(&self, id: Id) -> Option<Id> {
        if self.get(id)?.is_a("Scene") {
            return Some(id);
        }
        self.ancestor_of_class(id, "Scene")
    }
    /// Path as written in Lua: `Scenes.Scene1.Lamp`.
    pub fn path(&self, id: Id) -> String {
        let mut parts = vec![];
        let mut cur = Some(id);
        while let Some(c) = cur {
            let Some(i) = self.get(c) else { break };
            if c == self.root {
                break;
            }
            parts.push(i.name.to_string());
            cur = i.parent;
        }
        if parts.is_empty() {
            return "game".into();
        }
        parts.reverse();
        let mut s = String::new();
        for (n, p) in parts.iter().enumerate() {
            let ident = !p.is_empty()
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !p.starts_with(|c: char| c.is_ascii_digit());
            if n == 0 {
                s.push_str(p);
            } else if ident {
                s.push('.');
                s.push_str(p);
            } else {
                s.push_str(&format!("[\"{}\"]", p.replace('"', "\\\"")));
            }
        }
        s
    }

    /// Deep copy, left unparented. References inside the copy point at the copied objects.
    pub fn clone_tree(&mut self, id: Id) -> Option<Id> {
        let mut map = HashMap::new();
        let new = self.clone_rec(id, None, &mut map)?;
        for n in map.values() {
            let inst = self.get_mut(*n).unwrap();
            for v in inst.props.iter_mut() {
                if let Value::Ref(Some(r)) = v {
                    if let Some(m) = map.get(r) {
                        *v = Value::Ref(Some(*m));
                    }
                }
            }
        }
        Some(new)
    }
    fn clone_rec(&mut self, id: Id, parent: Option<Id>, map: &mut HashMap<Id, Id>) -> Option<Id> {
        let mut c = self.get(id)?.clone();
        let kids = std::mem::take(&mut c.children);
        c.parent = parent;
        let n = self.insert(c);
        map.insert(id, n);
        for k in kids {
            if let Some(nk) = self.clone_rec(k, Some(n), map) {
                self.get_mut(n).unwrap().children.push(nk);
            }
        }
        Some(n)
    }

    /// World placement of a part, attachment, camera or model (its pivot).
    pub fn world_cframe(&self, id: Id) -> Option<CFrame> {
        let i = self.get(id)?;
        if i.is_a("Attachment") {
            let local = i.cframe();
            return Some(match i.parent.and_then(|p| self.world_cframe(p)) {
                Some(p) => p.mul(&local),
                None => local,
            });
        }
        if i.is_a("BasePart") || i.is_a("Camera") {
            return Some(i.cframe());
        }
        if i.is_a("Model") {
            if let Some(p) = i.rf(P::PrimaryPart).and_then(|p| self.get(p)) {
                return Some(p.cframe());
            }
            let (lo, hi) = self.bounds(id)?;
            return Some(CFrame::new((lo + hi) * 0.5, glam::Quat::IDENTITY));
        }
        None
    }
    /// World-space bounding box of every part in the subtree, including `id`.
    pub fn bounds(&self, id: Id) -> Option<(Vec3, Vec3)> {
        let mut lo = Vec3::INFINITY;
        let mut hi = Vec3::NEG_INFINITY;
        let mut add = |i: &Instance| {
            if i.is_a("BasePart") {
                let m = glam::Mat3::from_quat(euler_to_quat(i.vec3(P::Rotation)));
                let h = i.vec3(P::Size) * 0.5;
                let e = m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z;
                let p = i.vec3(P::Position);
                lo = lo.min(p - e);
                hi = hi.max(p + e);
            }
        };
        add(self.get(id)?);
        self.walk(id, &mut |_, i| add(i));
        (lo.x <= hi.x).then_some((lo, hi))
    }
    /// Moves a part or a whole model so that its pivot lands on `cf`.
    pub fn pivot_to(&mut self, id: Id, cf: CFrame) {
        let Some(cur) = self.world_cframe(id) else { return };
        if self.get(id).is_some_and(|i| i.is_a("BasePart") || i.is_a("Camera")) {
            let _ = self.set(id, P::CFrame, Value::CFrame(Box::new(cf)));
            return;
        }
        let d = cf.mul(&cur.inverse());
        for c in self.descendants(id) {
            if self.get(c).is_some_and(|i| i.is_a("BasePart")) {
                let n = d.mul(&self.get(c).unwrap().cframe());
                let _ = self.set(c, P::CFrame, Value::CFrame(Box::new(n)));
            }
        }
    }
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_basics() {
        let mut d = Dom::new();
        let s = d.add("Scene", "Scene1", d.scenes);
        let m = d.add("Model", "House", s);
        let p = d.add("Part", "My Door", m);
        assert_eq!(d.path(p), "Scenes.Scene1.House[\"My Door\"]");
        assert!(d.set_parent(m, Some(p)).is_err(), "cycles are refused");
        assert!(d.set(p, P::Transparency, Value::str("x")).is_err());
        assert!(d.set(p, P::Material, Value::str("Metal")).unwrap());
        assert!(!d.set(p, P::Material, Value::str("Metal")).unwrap(), "same value is no change");
        d.set(m, P::PrimaryPart, Value::Ref(Some(p))).unwrap();
        let c = d.clone_tree(m).unwrap();
        let cp = d.children(c)[0];
        assert_ne!(cp, p);
        assert_eq!(d.get(c).unwrap().rf(P::PrimaryPart), Some(cp), "refs follow the clone");
        d.destroy(m);
        assert!(!d.exists(p));
        assert!(d.exists(cp));
    }

    #[test]
    fn cframe_roundtrip() {
        let mut d = Dom::new();
        let p = d.create("Part");
        for r in [Vec3::new(10.0, 200.0, -35.0), Vec3::new(89.0, 45.0, 10.0), Vec3::new(0.0, 270.0, 0.0)] {
            let cf = CFrame::new(Vec3::ONE, euler_to_quat(r));
            d.set(p, P::CFrame, Value::CFrame(Box::new(cf))).unwrap();
            assert!(d.get(p).unwrap().cframe().rot.angle_between(cf.rot) < 0.01);
        }
        let l = CFrame::look_at(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO);
        assert!((l.look() - Vec3::new(0.0, -5.0, -10.0).normalize()).length() < 1e-5);
    }
}
