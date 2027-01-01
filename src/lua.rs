//! The Lua side of the engine: value types, instance access and the script host.
use crate::api::{self, K};
use crate::dom::{Dom, Id};
use crate::animation::Cmd;
use crate::engine::{Level, LogLine, SoundCmd, World};
use crate::schema::{self, P};
use crate::syntax;
use crate::tween::{State, Tween};
use crate::types::*;
use glam::{Quat, Vec2, Vec3};
use mlua::{
    AnyUserData, Error, FromLua, Function, HookTriggers, IntoLua, Lua, LuaOptions, MetaMethod, MultiValue, Result, StdLib,
    Table, UserData, UserDataFields, UserDataMethods, Value as L, Variadic, VmState,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

type W = Rc<RefCell<World>>;
/// How long a script may run without waiting before it is stopped.
const TIME_LIMIT: Duration = Duration::from_secs(4);

fn err<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::RuntimeError(s.into()))
}

/// Numbers go to Lua as integers when whole, so they print as `3`, not `3.0`.
fn num(v: f64) -> L {
    if v.fract() == 0.0 && v.abs() < 9e15 {
        L::Integer(v as i64)
    } else {
        L::Number(v)
    }
}
/// f32 widened without the 0.10000000149 noise.
fn num32(v: f32) -> L {
    let d = v as f64;
    if (1e-3..1e6).contains(&d.abs()) {
        let r = (d * 1e6).round() / 1e6;
        if r as f32 == v {
            return num(r);
        }
    }
    num(d)
}
fn show(v: f32) -> String {
    let r = (v as f64 * 1e4).round() / 1e4;
    fmt_num(if r == 0.0 { 0.0 } else { r })
}

#[derive(Clone, Copy)]
pub struct Inst(pub Id);
#[derive(Clone, Copy, PartialEq)]
pub struct V3(pub Vec3);
#[derive(Clone, Copy, PartialEq)]
pub struct V2(pub Vec2);
#[derive(Clone, Copy, PartialEq)]
pub struct C3(pub Vec3);
#[derive(Clone, Copy, PartialEq)]
pub struct Cf(pub CFrame);
#[derive(Clone, Copy, PartialEq)]
pub struct Ud(pub UDim);
#[derive(Clone, Copy, PartialEq)]
pub struct Ud2(pub UDim2);
#[derive(Clone, PartialEq)]
struct NRange(f32, f32);
#[derive(Clone)]
struct NSeq(Arc<Vec<(f32, f32)>>);
#[derive(Clone)]
struct CSeq(Arc<Vec<(f32, Vec3)>>);

macro_rules! take {
    ($t:ident, $name:literal) => {
        impl FromLua for $t {
            fn from_lua(v: L, _: &Lua) -> Result<Self> {
                if let L::UserData(u) = &v {
                    if let Ok(x) = u.borrow::<$t>() {
                        return Ok((*x).clone());
                    }
                }
                err(format!("expected {}, got {}", $name, type_of(&v)))
            }
        }
    };
}
take!(V3, "Vector3");
take!(V2, "Vector2");
take!(C3, "Color3");
take!(Cf, "CFrame");
take!(Ud, "UDim");
take!(Ud2, "UDim2");
take!(Inst, "an Instance");

fn readonly<T: UserData>(m: &mut impl UserDataMethods<T>, name: &'static str) {
    m.add_meta_method(MetaMethod::NewIndex, move |_, _, (k, _): (String, L)| -> Result<()> {
        err(format!("{name}.{k} cannot be changed on its own. Create a new {name} and assign that instead"))
    });
}

impl UserData for V3 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        for (n, l, i) in [("X", "x", 0usize), ("Y", "y", 1), ("Z", "z", 2)] {
            f.add_field_method_get(n, move |_, t| Ok(num32(t.0[i])));
            f.add_field_method_get(l, move |_, t| Ok(num32(t.0[i])));
        }
        f.add_field_method_get("Magnitude", |_, t| Ok(t.0.length()));
        f.add_field_method_get("Unit", |_, t| Ok(V3(t.0.normalize_or_zero())));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Dot", |_, t, o: V3| Ok(t.0.dot(o.0)));
        m.add_method("Cross", |_, t, o: V3| Ok(V3(t.0.cross(o.0))));
        m.add_method("Lerp", |_, t, (o, k): (V3, f32)| Ok(V3(t.0 + (o.0 - t.0) * k)));
        m.add_method("Angle", |_, t, o: V3| Ok(t.0.angle_between(o.0)));
        m.add_method("Abs", |_, t, ()| Ok(V3(t.0.abs())));
        m.add_method("Floor", |_, t, ()| Ok(V3(t.0.floor())));
        m.add_method("Min", |_, t, o: V3| Ok(V3(t.0.min(o.0))));
        m.add_method("Max", |_, t, o: V3| Ok(V3(t.0.max(o.0))));
        m.add_method("FuzzyEq", |_, t, (o, e): (V3, Option<f32>)| Ok(t.0.abs_diff_eq(o.0, e.unwrap_or(1e-4))));
        m.add_meta_function(MetaMethod::Add, |_, (a, b): (V3, V3)| Ok(V3(a.0 + b.0)));
        m.add_meta_function(MetaMethod::Sub, |_, (a, b): (V3, V3)| Ok(V3(a.0 - b.0)));
        m.add_meta_method(MetaMethod::Unm, |_, t, ()| Ok(V3(-t.0)));
        m.add_meta_function(MetaMethod::Mul, |l, (a, b): (L, L)| Ok(V3(vec_arg(l, a)? * vec_arg(l, b)?)));
        m.add_meta_function(MetaMethod::Div, |l, (a, b): (L, L)| Ok(V3(vec_arg(l, a)? / vec_arg(l, b)?)));
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (V3, V3)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| Ok(format!("{}, {}, {}", show(t.0.x), show(t.0.y), show(t.0.z))));
        readonly(m, "Vector3");
    }
}
fn vec_arg(l: &Lua, v: L) -> Result<Vec3> {
    match v {
        L::Integer(i) => Ok(Vec3::splat(i as f32)),
        L::Number(n) => Ok(Vec3::splat(n as f32)),
        v => V3::from_lua(v, l).map(|v| v.0),
    }
}
impl UserData for V2 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        for (n, l, i) in [("X", "x", 0usize), ("Y", "y", 1)] {
            f.add_field_method_get(n, move |_, t| Ok(num32(t.0[i])));
            f.add_field_method_get(l, move |_, t| Ok(num32(t.0[i])));
        }
        f.add_field_method_get("Magnitude", |_, t| Ok(t.0.length()));
        f.add_field_method_get("Unit", |_, t| Ok(V2(t.0.normalize_or_zero())));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        fn arg(l: &Lua, v: L) -> Result<Vec2> {
            match v {
                L::Integer(i) => Ok(Vec2::splat(i as f32)),
                L::Number(n) => Ok(Vec2::splat(n as f32)),
                v => V2::from_lua(v, l).map(|v| v.0),
            }
        }
        m.add_method("Dot", |_, t, o: V2| Ok(t.0.dot(o.0)));
        m.add_method("Lerp", |_, t, (o, k): (V2, f32)| Ok(V2(t.0 + (o.0 - t.0) * k)));
        m.add_meta_function(MetaMethod::Add, |_, (a, b): (V2, V2)| Ok(V2(a.0 + b.0)));
        m.add_meta_function(MetaMethod::Sub, |_, (a, b): (V2, V2)| Ok(V2(a.0 - b.0)));
        m.add_meta_method(MetaMethod::Unm, |_, t, ()| Ok(V2(-t.0)));
        m.add_meta_function(MetaMethod::Mul, |l, (a, b): (L, L)| Ok(V2(arg(l, a)? * arg(l, b)?)));
        m.add_meta_function(MetaMethod::Div, |l, (a, b): (L, L)| Ok(V2(arg(l, a)? / arg(l, b)?)));
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (V2, V2)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| Ok(format!("{}, {}", show(t.0.x), show(t.0.y))));
        readonly(m, "Vector2");
    }
}
fn to_hsv(c: Vec3) -> (f32, f32, f32) {
    let (mx, mn) = (c.max_element(), c.min_element());
    let d = mx - mn;
    let h = if d <= 0.0 {
        0.0
    } else if mx == c.x {
        ((c.y - c.z) / d).rem_euclid(6.0)
    } else if mx == c.y {
        (c.z - c.x) / d + 2.0
    } else {
        (c.x - c.y) / d + 4.0
    };
    (h / 6.0, if mx > 0.0 { d / mx } else { 0.0 }, mx)
}
pub fn from_hsv(h: f32, s: f32, v: f32) -> Vec3 {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = |n: f32| {
        let k = (n + h).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Vec3::new(f(5.0), f(3.0), f(1.0))
}
impl UserData for C3 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        for (n, l, i) in [("R", "r", 0usize), ("G", "g", 1), ("B", "b", 2)] {
            f.add_field_method_get(n, move |_, t| Ok(num32(t.0[i])));
            f.add_field_method_get(l, move |_, t| Ok(num32(t.0[i])));
        }
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Lerp", |_, t, (o, k): (C3, f32)| Ok(C3(t.0 + (o.0 - t.0) * k)));
        m.add_method("ToHex", |_, t, ()| Ok(hex(t.0)));
        m.add_method("ToHSV", |_, t, ()| Ok(to_hsv(t.0)));
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (C3, C3)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| Ok(format!("{}, {}, {}", show(t.0.x), show(t.0.y), show(t.0.z))));
        readonly(m, "Color3");
    }
}
impl UserData for Cf {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("Position", |_, t| Ok(V3(t.0.pos)));
        f.add_field_method_get("Rotation", |_, t| Ok(Cf(CFrame::new(Vec3::ZERO, t.0.rot))));
        f.add_field_method_get("LookVector", |_, t| Ok(V3(t.0.look())));
        f.add_field_method_get("RightVector", |_, t| Ok(V3(t.0.right())));
        f.add_field_method_get("UpVector", |_, t| Ok(V3(t.0.up())));
        for (n, i) in [("X", 0usize), ("Y", 1), ("Z", 2)] {
            f.add_field_method_get(n, move |_, t| Ok(num32(t.0.pos[i])));
        }
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Inverse", |_, t, ()| Ok(Cf(t.0.inverse())));
        m.add_method("Lerp", |_, t, (o, k): (Cf, f32)| Ok(Cf(t.0.lerp(&o.0, k))));
        m.add_method("ToWorldSpace", |_, t, o: Cf| Ok(Cf(t.0.mul(&o.0))));
        m.add_method("ToObjectSpace", |_, t, o: Cf| Ok(Cf(t.0.inverse().mul(&o.0))));
        m.add_method("PointToWorldSpace", |_, t, p: V3| Ok(V3(t.0.point(p.0))));
        m.add_method("PointToObjectSpace", |_, t, p: V3| Ok(V3(t.0.inverse().point(p.0))));
        m.add_method("VectorToWorldSpace", |_, t, p: V3| Ok(V3(t.0.rot * p.0)));
        m.add_method("VectorToObjectSpace", |_, t, p: V3| Ok(V3(t.0.rot.inverse() * p.0)));
        m.add_method("ToDegrees", |_, t, ()| Ok(V3(quat_to_euler(t.0.rot))));
        m.add_meta_method(MetaMethod::Mul, |l, t, o: L| {
            if let Ok(c) = Cf::from_lua(o.clone(), l) {
                return Cf(t.0.mul(&c.0)).into_lua(l);
            }
            match V3::from_lua(o, l) {
                Ok(v) => V3(t.0.point(v.0)).into_lua(l),
                Err(_) => err("a CFrame can be multiplied by a CFrame or a Vector3"),
            }
        });
        m.add_meta_method(MetaMethod::Add, |_, t, o: V3| Ok(Cf(CFrame::new(t.0.pos + o.0, t.0.rot))));
        m.add_meta_method(MetaMethod::Sub, |_, t, o: V3| Ok(Cf(CFrame::new(t.0.pos - o.0, t.0.rot))));
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (Cf, Cf)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| {
            let (p, r) = (t.0.pos, quat_to_euler(t.0.rot));
            Ok(format!("{}, {}, {} ({}, {}, {} deg)", show(p.x), show(p.y), show(p.z), show(r.x), show(r.y), show(r.z)))
        });
        readonly(m, "CFrame");
    }
}
impl UserData for Ud {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("Scale", |_, t| Ok(num32(t.0.scale)));
        f.add_field_method_get("Offset", |_, t| Ok(num32(t.0.offset)));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (Ud, Ud)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| Ok(format!("{}, {}", show(t.0.scale), show(t.0.offset))));
        readonly(m, "UDim");
    }
}
impl UserData for Ud2 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("X", |_, t| Ok(Ud(t.0.x)));
        f.add_field_method_get("Y", |_, t| Ok(Ud(t.0.y)));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        fn zip(a: UDim2, b: UDim2, f: impl Fn(f32, f32) -> f32) -> Ud2 {
            Ud2(UDim2::new(f(a.x.scale, b.x.scale), f(a.x.offset, b.x.offset), f(a.y.scale, b.y.scale), f(a.y.offset, b.y.offset)))
        }
        m.add_method("Lerp", |_, t, (o, k): (Ud2, f32)| Ok(zip(t.0, o.0, |a, b| a + (b - a) * k)));
        m.add_meta_function(MetaMethod::Add, |_, (a, b): (Ud2, Ud2)| Ok(zip(a.0, b.0, |a, b| a + b)));
        m.add_meta_function(MetaMethod::Sub, |_, (a, b): (Ud2, Ud2)| Ok(zip(a.0, b.0, |a, b| a - b)));
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (Ud2, Ud2)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| {
            let u = t.0;
            Ok(format!("{{{}, {}}}, {{{}, {}}}", show(u.x.scale), show(u.x.offset), show(u.y.scale), show(u.y.offset)))
        });
        readonly(m, "UDim2");
    }
}
impl UserData for NRange {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("Min", |_, t| Ok(num32(t.0)));
        f.add_field_method_get("Max", |_, t| Ok(num32(t.1)));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::ToString, |_, t, ()| Ok(format!("{} {}", show(t.0), show(t.1))));
    }
}
impl UserData for NSeq {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Sample", |_, t, x: f32| Ok(sample_num(&t.0, x)));
    }
}
impl UserData for CSeq {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Sample", |_, t, x: f32| Ok(C3(sample_color(&t.0, x))));
    }
}

/// Type name as shown to scripts.
fn type_of(v: &L) -> String {
    match v {
        L::Nil => "nil".into(),
        L::Boolean(_) => "boolean".into(),
        L::Integer(_) | L::Number(_) => "number".into(),
        L::String(_) => "string".into(),
        L::Function(_) => "function".into(),
        L::Thread(_) => "thread".into(),
        L::Table(t) => {
            t.metatable().and_then(|m| m.raw_get::<Option<String>>("__type").ok().flatten()).unwrap_or_else(|| "table".into())
        }
        L::UserData(u) => {
            macro_rules! is {
                ($($t:ty => $n:literal),*) => { $(if u.is::<$t>() { return $n.into(); })* };
            }
            is!(Inst => "Instance", V3 => "Vector3", V2 => "Vector2", C3 => "Color3", Cf => "CFrame", Ud => "UDim",
                Ud2 => "UDim2", NRange => "NumberRange", NSeq => "NumberSequence", CSeq => "ColorSequence");
            "userdata".into()
        }
        _ => "userdata".into(),
    }
}

/// Lua value to engine value. None for things properties can never hold.
fn from_lua(v: &L) -> Option<Value> {
    Some(match v {
        L::Nil => Value::Nil,
        L::Boolean(b) => Value::Bool(*b),
        L::Integer(i) => Value::Num(*i as f64),
        L::Number(n) => Value::Num(*n),
        L::String(s) => Value::str(&s.to_string_lossy()),
        L::Table(t) => {
            let e: i64 = t.raw_get::<Option<i64>>("__e").ok()??;
            Value::Enum(EnumVal { ty: (e >> 8) as u8, item: e as u8 })
        }
        L::UserData(u) => {
            macro_rules! get {
                ($($t:ty => |$x:ident| $e:expr),*) => { $(if let Ok($x) = u.borrow::<$t>() { return Some($e); })* };
            }
            get!(V3 => |x| Value::Vec3(x.0), Inst => |x| Value::Ref(Some(x.0)), C3 => |x| Value::Color(x.0),
                V2 => |x| Value::Vec2(x.0), Cf => |x| Value::CFrame(Box::new(x.0)), Ud2 => |x| Value::UDim2(x.0),
                Ud => |x| Value::UDim(x.0), NRange => |x| Value::Range(x.0, x.1), NSeq => |x| Value::NumSeq(x.0.clone()),
                CSeq => |x| Value::ColorSeq(x.0.clone()));
            return None;
        }
        _ => return None,
    })
}

/// Tables shared by the Rust callbacks.
#[derive(Clone)]
struct Shared {
    w: W,
    /// [instance id] = userdata, weak, so one object is always the same Lua value.
    cache: Table,
    methods: Table,
    enums: Rc<RefCell<Option<Table>>>,
    get_signal: Rc<RefCell<Option<Function>>>,
    fire: Rc<RefCell<Option<Function>>>,
}
impl Shared {
    fn inst(&self, lua: &Lua, id: Id) -> Result<L> {
        let k = id.to_u64() as i64;
        let c: L = self.cache.raw_get(k)?;
        if c != L::Nil {
            return Ok(c);
        }
        let u = lua.create_any_userdata(Inst(id))?;
        self.cache.raw_set(k, &u)?;
        Ok(L::UserData(u))
    }
    fn opt_inst(&self, lua: &Lua, id: Option<Id>) -> Result<L> {
        match id {
            Some(i) => self.inst(lua, i),
            None => Ok(L::Nil),
        }
    }
    fn list(&self, lua: &Lua, ids: &[Id]) -> Result<Table> {
        let t = lua.create_table_with_capacity(ids.len(), 0)?;
        for (n, i) in ids.iter().enumerate() {
            t.raw_set(n + 1, self.inst(lua, *i)?)?;
        }
        Ok(t)
    }
    fn to_lua(&self, lua: &Lua, v: &Value) -> Result<L> {
        match v {
            Value::Nil => Ok(L::Nil),
            Value::Bool(b) => Ok(L::Boolean(*b)),
            Value::Num(n) => Ok(num(*n)),
            Value::Str(s) => s.to_string().into_lua(lua),
            Value::Vec3(v) => V3(*v).into_lua(lua),
            Value::Vec2(v) => V2(*v).into_lua(lua),
            Value::Color(v) => C3(*v).into_lua(lua),
            Value::UDim(v) => Ud(*v).into_lua(lua),
            Value::UDim2(v) => Ud2(*v).into_lua(lua),
            Value::Range(a, b) => NRange(*a, *b).into_lua(lua),
            Value::CFrame(c) => Cf(**c).into_lua(lua),
            Value::NumSeq(s) => NSeq(s.clone()).into_lua(lua),
            Value::ColorSeq(s) => CSeq(s.clone()).into_lua(lua),
            Value::Enum(e) => {
                let g = self.enums.borrow();
                let t = g.as_ref().ok_or_else(|| Error::RuntimeError("enums not ready".into()))?;
                t.raw_get::<Table>(e.ty as i64 + 1)?.raw_get(e.item as i64 + 1)
            }
            Value::Ref(r) => self.opt_inst(lua, r.filter(|r| self.w.borrow().dom.exists(*r))),
        }
    }
    /// `object.key`
    fn index(&self, lua: &Lua, id: Id, key: &str) -> Result<L> {
        let w = self.w.borrow();
        let Some(i) = w.dom.get(id) else {
            drop(w);
            // Handlers often hold on to destroyed objects; let them check and clean up.
            return match key {
                "Parent" => Ok(L::Nil),
                "Destroy" => self.methods.raw_get("Destroy"),
                _ => err(format!("cannot read {key}: the object has been destroyed")),
            };
        };
        let class = i.class;
        if let Some(p) = P::from_name(key) {
            if let Some(v) = w.dom.read(id, p) {
                drop(w);
                return self.to_lua(lua, &v);
            }
        }
        if let Some(m) = api::find(class, key) {
            match m.kind {
                K::Method => {
                    drop(w);
                    return self.methods.raw_get(key);
                }
                K::Event => {
                    drop(w);
                    let f = self.get_signal.borrow().clone().expect("runtime ready");
                    return f.call((id.to_u64() as i64, key));
                }
                K::ReadOnly => {
                    let r = match key {
                        "ClassName" => return class.name.into_lua(lua),
                        "CurrentCamera" => Value::Ref(w.dom.find_class(id, "Camera").or_else(|| w.dom.find_deep(id, "Camera"))),
                        "IsPlaying" => Value::Bool(i.bool(P::Playing)),
                        "TimeLength" => {
                            let s = i.str(P::SoundId);
                            drop(w);
                            let c = self.w.borrow_mut().audio.clip(&s);
                            return Ok(L::Number(c.map(|c| c.seconds()).unwrap_or(0.0) as f64));
                        }
                        "MoveDirection" => Value::Vec3(w.chars.get(&id).map(|c| c.move_dir).unwrap_or(Vec3::ZERO)),
                        "State" => {
                            Value::Enum(EnumVal::of("HumanoidState", w.chars.get(&id).map(|c| c.state).unwrap_or("Idle")))
                        }
                        "AbsolutePosition" | "AbsoluteSize" => {
                            let r = w.nodes.iter().find(|n| n.id == id).map(|n| n.rect);
                            Value::Vec2(r.map(|r| if key == "AbsoluteSize" { r.size } else { r.min }).unwrap_or(Vec2::ZERO))
                        }
                        _ => Value::Nil,
                    };
                    drop(w);
                    return self.to_lua(lua, &r);
                }
            }
        }
        if let Some(c) = w.dom.find(id, key) {
            drop(w);
            return self.inst(lua, c);
        }
        let mut msg = format!("{key} is not a valid member of {} \"{}\"", class.name, w.dom.path(id));
        if let Some(s) = suggest(&w.dom, id, key) {
            msg.push_str(&format!(" (did you mean {s}?)"));
        }
        err(msg)
    }
    /// `object.key = value`
    fn newindex(&self, id: Id, key: &str, v: &L) -> Result<()> {
        let mut w = self.w.borrow_mut();
        let Some(i) = w.dom.get(id) else {
            return err(format!("cannot set {key}: the object has been destroyed"));
        };
        let class = i.class;
        if key == "Parent" {
            let p = match v {
                L::Nil => None,
                L::UserData(u) if u.is::<Inst>() => Some(u.borrow::<Inst>()?.0),
                _ => return err(format!("Parent expects an Instance or nil, got {}", type_of(v))),
            };
            if matches!(class.name, "DataModel" | "Scenes" | "Storage" | "Global" | "Players" | "Player") {
                return err(format!("{} cannot be moved", class.name));
            }
            return w.dom.set_parent(id, p).map_err(Error::RuntimeError);
        }
        let prop = P::from_name(key).filter(|p| {
            *p == P::Name
                || class.slot(*p).is_some()
                || (*p == P::CFrame && class.prop(P::Rotation).is_some_and(|d| d.ty == PType::Vec3))
        });
        let Some(p) = prop else {
            if let Some(m) = api::find(class, key) {
                let why = if m.kind == K::Event { "is an event; use :Connect" } else { "is read only" };
                return err(format!("{}.{key} {why}", class.name));
            }
            let mut msg = format!("{key} is not a valid member of {} \"{}\"", class.name, w.dom.path(id));
            if let Some(s) = suggest(&w.dom, id, key) {
                msg.push_str(&format!(" (did you mean {s}?)"));
            }
            return err(msg);
        };
        if matches!(p, P::ActiveScene | P::LocalPlayer) {
            return err(format!("{key} is read only"));
        }
        let Some(val) = from_lua(v) else {
            return err(format!("{}.{key} cannot hold a {}", class.name, type_of(v)));
        };
        w.dom.set(id, p, val).map_err(Error::RuntimeError)?;
        Ok(())
    }
}

/// Closest property, member or child name, for friendlier errors.
fn suggest(dom: &Dom, id: Id, key: &str) -> Option<String> {
    let i = dom.get(id)?;
    let low = key.to_lowercase();
    let mut best: Option<(usize, String)> = None;
    let mut consider = |n: &str| {
        let d = distance(&low, &n.to_lowercase());
        if d <= 1 + key.len() / 4 && best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, n.to_string()));
        }
    };
    i.class.props.iter().for_each(|p| consider(p.id.name()));
    api::members_of(i.class).for_each(|m| consider(m.name));
    dom.children(id).iter().filter_map(|c| dom.get(*c)).for_each(|c| consider(&c.name));
    best.map(|b| b.1)
}
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + (ca != *cb) as usize).min(cur + 1).min(row[j] + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

pub struct LuaHost {
    lua: Lua,
    sh: Shared,
    rt: HashMap<&'static str, Function>,
    natives: Table,
    deadline: Rc<Cell<Instant>>,
    running: RefCell<std::collections::HashSet<Id>>,
}

/// Chunk names are `@s<n>` so Lua never truncates them; this maps n back to a script.
type Chunks = Rc<RefCell<Vec<(Id, String)>>>;

/// Replaces `@s3:12:` markers with the script's path. Returns the first location found.
fn resolve(chunks: &[(Id, String)], text: &str) -> (String, Option<(String, u32)>) {
    let mut out = String::new();
    let mut loc = None;
    let mut rest = text;
    while let Some(p) = rest.find("@s") {
        out.push_str(&rest[..p]);
        let tail = &rest[p + 2..];
        let n = tail.bytes().take_while(|b| b.is_ascii_digit()).count();
        match tail[..n].parse::<usize>().ok().and_then(|i| chunks.get(i)) {
            Some((_, path)) => {
                out.push_str(path);
                if let Some(r) = tail[n..].strip_prefix(':') {
                    let d = r.bytes().take_while(|b| b.is_ascii_digit()).count();
                    if loc.is_none() {
                        loc = r[..d].parse().ok().map(|l| (path.clone(), l));
                    }
                }
            }
            None => out.push_str(&rest[p..p + 2 + n]),
        }
        rest = &tail[n..];
    }
    out.push_str(rest);
    (out, loc)
}
fn clean_error(e: &str) -> String {
    let mut s = e;
    while let Some(r) = s.strip_prefix("runtime error: ").or_else(|| s.strip_prefix("syntax error: ")) {
        s = r;
    }
    s.split("\nstack traceback:").next().unwrap_or(s).trim().to_string()
}

fn compile(lua: &Lua, chunks: &Chunks, src: &str, id: Id, path: &str, env: Table) -> std::result::Result<Function, String> {
    let n = {
        let mut c = chunks.borrow_mut();
        match c.iter().position(|x| x.0 == id) {
            Some(n) => n,
            None => {
                c.push((id, path.to_string()));
                c.len() - 1
            }
        }
    };
    let code = syntax::translate(src).map_err(|e| match e.strip_prefix("line ").and_then(|r| r.split_once(": ")) {
        Some((l, m)) => format!("@s{n}:{l}: {m}"),
        None => e,
    })?;
    lua.load(code).set_name(format!("=@s{n}")).set_environment(env).into_function().map_err(|e| clean_error(&e.to_string()))
}

/// Checks a script for syntax errors without running it: (line, message).
pub fn check_syntax(src: &str) -> Option<(u32, String)> {
    let lua = Lua::new();
    let code = match syntax::translate(src) {
        Ok(c) => c,
        Err(e) => {
            let (l, m) = e.strip_prefix("line ").and_then(|r| r.split_once(": ")).unwrap_or(("1", &e));
            return Some((l.parse().unwrap_or(1), m.to_string()));
        }
    };
    let e = lua.load(code).set_name("=x").into_function().err()?;
    let e = clean_error(&e.to_string());
    let mut it = e.splitn(3, ':');
    let _ = it.next();
    let line = it.next().and_then(|l| l.parse().ok()).unwrap_or(1);
    Some((line, it.next().unwrap_or(&e).trim().to_string()))
}

fn json_to_lua(lua: &Lua, j: &serde_json::Value) -> Result<L> {
    use serde_json::Value as J;
    Ok(match j {
        J::Null => L::Nil,
        J::Bool(b) => L::Boolean(*b),
        J::Number(n) => n.as_i64().map(L::Integer).unwrap_or_else(|| num(n.as_f64().unwrap_or(0.0))),
        J::String(s) => s.as_str().into_lua(lua)?,
        J::Array(a) => {
            let t = lua.create_table()?;
            for (i, v) in a.iter().enumerate() {
                t.raw_set(i + 1, json_to_lua(lua, v)?)?;
            }
            L::Table(t)
        }
        J::Object(o) => {
            let t = lua.create_table()?;
            for (k, v) in o {
                t.raw_set(k.as_str(), json_to_lua(lua, v)?)?;
            }
            L::Table(t)
        }
    })
}
fn lua_to_json(v: &L, depth: u32) -> std::result::Result<serde_json::Value, String> {
    use serde_json::Value as J;
    if depth > 64 {
        return Err("the table is nested too deeply (does it contain itself?)".into());
    }
    Ok(match v {
        L::Nil => J::Null,
        L::Boolean(b) => J::Bool(*b),
        L::Integer(i) => J::from(*i),
        L::Number(n) => serde_json::Number::from_f64(*n).map(J::Number).ok_or("NaN and infinity cannot be stored as JSON")?,
        L::String(s) => J::String(s.to_string_lossy()),
        L::Table(t) => {
            let n = t.raw_len();
            let mut arr = vec![];
            let mut obj = serde_json::Map::new();
            for p in t.pairs::<L, L>() {
                let (k, v) = p.map_err(|e| e.to_string())?;
                match k {
                    L::Integer(i) if n > 0 && i >= 1 && i as usize <= n => arr.push((i, lua_to_json(&v, depth + 1)?)),
                    L::String(s) => {
                        obj.insert(s.to_string_lossy(), lua_to_json(&v, depth + 1)?);
                    }
                    L::Integer(i) => {
                        obj.insert(i.to_string(), lua_to_json(&v, depth + 1)?);
                    }
                    k => return Err(format!("table keys must be strings or numbers, got {}", type_of(&k))),
                }
            }
            if n > 0 && !obj.is_empty() {
                return Err("a table cannot mix list items and named keys".into());
            }
            if n > 0 {
                arr.sort_by_key(|a| a.0);
                J::Array(arr.into_iter().map(|a| a.1).collect())
            } else {
                J::Object(obj)
            }
        }
        v => return Err(format!("{} cannot be stored as JSON", type_of(v))),
    })
}

/// Classic gradient noise, roughly -1..1.
fn noise(x: f64, y: f64, z: f64) -> f64 {
    fn h(x: i64, y: i64, z: i64) -> u32 {
        let mut h = (x as u32).wrapping_mul(0x8DA6B343) ^ (y as u32).wrapping_mul(0xD8163841) ^ (z as u32).wrapping_mul(0xCB1AB31F);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5BD1E995);
        h ^ (h >> 15)
    }
    let g = |h: u32, x: f64, y: f64, z: f64| {
        let u = if h & 8 == 0 { x } else { y };
        let v = if h & 12 == 0 { y } else if h & 13 == 12 { x } else { z };
        (if h & 1 == 0 { u } else { -u }) + if h & 2 == 0 { v } else { -v }
    };
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (dx, dy, dz) = (x - fx, y - fy, z - fz);
    let f = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let c = |i: i64, j: i64, k: i64| {
        g(h(fx as i64 + i, fy as i64 + j, fz as i64 + k), dx - i as f64, dy - j as f64, dz - k as f64)
    };
    let (u, v, w) = (f(dx), f(dy), f(dz));
    l(
        l(l(c(0, 0, 0), c(1, 0, 0), u), l(c(0, 1, 0), c(1, 1, 0), u), v),
        l(l(c(0, 0, 1), c(1, 0, 1), u), l(c(0, 1, 1), c(1, 1, 1), u), v),
        w,
    )
}

impl LuaHost {
    pub fn new(w: W) -> Result<LuaHost> {
        // SAFETY: the debug library is only used by our prelude for tracebacks and is removed
        // from the globals before any game script runs.
        let lua = unsafe { Lua::unsafe_new_with(StdLib::ALL, LuaOptions::default()) };
        let deadline = Rc::new(Cell::new(Instant::now() + TIME_LIMIT));
        let dl = deadline.clone();
        lua.set_global_hook(HookTriggers::new().every_nth_instruction(50_000), move |_, _| {
            if Instant::now() > dl.get() {
                dl.set(Instant::now() + TIME_LIMIT);
                return err(format!(
                    "script ran for {} seconds without waiting, so it was stopped. Put a task.wait() in the loop",
                    TIME_LIMIT.as_secs()
                ));
            }
            Ok(VmState::Continue)
        })?;
        let cache = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set("__mode", "v")?;
        cache.set_metatable(Some(meta))?;
        let sh = Shared {
            w: w.clone(),
            cache,
            methods: lua.create_table()?,
            enums: Default::default(),
            get_signal: Default::default(),
            fire: Default::default(),
        };
        let s = sh.clone();
        let s2 = sh.clone();
        let s3 = sh.clone();
        lua.register_userdata_type::<Inst>(move |r| {
            r.add_meta_function(MetaMethod::Index, move |lua, (u, k): (AnyUserData, mlua::String)| {
                let id = u.borrow::<Inst>()?.0;
                let k = k.to_str()?;
                s.index(lua, id, &k)
            });
            r.add_meta_function(MetaMethod::NewIndex, move |_, (u, k, v): (AnyUserData, String, L)| {
                let id = u.borrow::<Inst>()?.0;
                s2.newindex(id, &k, &v)
            });
            r.add_meta_method(MetaMethod::ToString, move |_, i, ()| {
                Ok(s3.w.borrow().dom.get(i.0).map(|i| i.name.to_string()).unwrap_or_else(|| "<destroyed>".into()))
            });
        })?;
        let chunks: Chunks = Default::default();
        constructors(&lua, &sh)?;
        methods(&lua, &sh)?;
        let natives = natives(&lua, &sh, &chunks)?;
        {
            let g = lua.globals();
            let b = w.borrow();
            let d = &b.dom;
            for (n, id) in [("game", d.root), ("Scenes", d.scenes), ("Storage", d.storage), ("Global", d.global), ("Players", d.players)] {
                let v = sh.inst(&lua, id)?;
                // Services live as long as the game; keep the handles out of the weak cache's reach.
                lua.set_named_registry_value(n, &v)?;
                g.raw_set(n, v)?;
            }
        }
        let prelude = syntax::translate(include_str!("prelude.lua")).expect("prelude syntax");
        let rt_table: Table = lua.load(prelude).set_name("=ThreeLua").call(&natives)?;
        *sh.enums.borrow_mut() = Some(rt_table.raw_get("enums")?);
        *sh.get_signal.borrow_mut() = Some(rt_table.raw_get("get_signal")?);
        *sh.fire.borrow_mut() = Some(rt_table.raw_get("fire")?);
        // GetService looks here first.
        let services: Table = rt_table.raw_get("services")?;
        lua.set_named_registry_value("services", services)?;
        let mut rt = HashMap::new();
        for n in ["tick", "flush", "fire", "drop", "start", "stop", "end_scene", "run_service", "input", "tween_done"] {
            rt.insert(n, rt_table.raw_get::<Function>(n)?);
        }
        // workspace and Lighting always mean the active scene.
        let meta = lua.create_table()?;
        let s = sh.clone();
        meta.raw_set(
            "__index",
            lua.create_function(move |lua, (_, k): (Table, L)| {
                let L::String(k) = &k else { return Ok(L::Nil) };
                let id = match &*k.as_bytes() {
                    b"workspace" | b"Workspace" => s.w.borrow().active,
                    b"Lighting" => s.w.borrow().lighting(),
                    _ => return Ok(L::Nil),
                };
                s.opt_inst(lua, id)
            })?,
        )?;
        lua.globals().set_metatable(Some(meta))?;
        Ok(LuaHost { lua, sh, rt, natives, deadline, running: Default::default() })
    }

    fn call(&self, f: &'static str, args: impl mlua::IntoLuaMulti) {
        self.deadline.set(Instant::now() + TIME_LIMIT);
        if let Err(e) = self.rt[f].call::<()>(args) {
            self.sh.w.borrow_mut().log(Level::Error, clean_error(&e.to_string()));
        }
    }
    fn args(&self, v: &[Value]) -> MultiValue {
        v.iter().map(|v| self.sh.to_lua(&self.lua, v).unwrap_or(L::Nil)).collect()
    }
    pub fn tick(&self, now: f64) {
        self.call("tick", now);
    }
    pub fn flush_deferred(&self) {
        self.call("flush", ());
    }
    pub fn fire(&self, id: Id, name: &str, args: &[Value]) {
        self.fire_dyn(id, name, args)
    }
    pub fn fire_dyn(&self, id: Id, name: &str, args: &[Value]) {
        if !self.sh.w.borrow().watched.contains(&id) {
            return;
        }
        let mut a = self.args(args);
        a.push_front(name.into_lua(&self.lua).unwrap_or(L::Nil));
        a.push_front(L::Integer(id.to_u64() as i64));
        self.call("fire", a);
    }
    pub fn run_service(&self, name: &str, args: &[Value]) {
        let mut a: MultiValue = args.iter().map(|v| if let Value::Num(n) = v { L::Number(*n) } else { L::Nil }).collect();
        a.push_front(name.into_lua(&self.lua).unwrap_or(L::Nil));
        self.call("run_service", a);
    }
    pub fn input(&self, event: &str, ty: &str, key: &str, pos: Vec3, processed: bool) {
        let make = || -> Result<Table> {
            let t = self.lua.create_table()?;
            t.raw_set("UserInputType", self.sh.to_lua(&self.lua, &Value::Enum(EnumVal::of("UserInputType", ty)))?)?;
            t.raw_set("KeyCode", self.sh.to_lua(&self.lua, &Value::Enum(EnumVal::of("KeyCode", key)))?)?;
            t.raw_set("Position", V3(pos))?;
            Ok(t)
        };
        if let Ok(t) = make() {
            self.call("input", (event, t, processed));
        }
    }
    pub fn tween_done(&self, id: u64, s: State) {
        let v = self.sh.to_lua(&self.lua, &state_val(s)).unwrap_or(L::Nil);
        self.call("tween_done", (id as i64, v));
    }
    pub fn drop_signals(&self, id: Id) {
        if self.sh.w.borrow().watched.contains(&id) {
            self.call("drop", id.to_u64() as i64);
        }
    }
    pub fn end_scene(&self) {
        self.call("end_scene", ());
    }
    pub fn is_running(&self, id: Id) -> bool {
        self.running.borrow().contains(&id)
    }
    pub fn start_script(&self, id: Id) {
        if self.is_running(id) {
            return;
        }
        let realm = {
            let w = self.sh.w.borrow();
            if w.dom.is_descendant(id, w.dom.global) { "global" } else { "scene" }
        };
        let r = (|| -> Result<(L, Option<Function>, Option<String>)> {
            let inst = self.sh.inst(&self.lua, id)?;
            let load: Function = self.natives.raw_get("load")?;
            let (f, e) = load.call(inst.clone())?;
            Ok((inst, f, e))
        })();
        match r {
            Ok((inst, Some(f), _)) => {
                self.running.borrow_mut().insert(id);
                self.call("start", (id.to_u64() as i64, inst, realm, f));
            }
            Ok((_, None, e)) => {
                let report: Result<Function> = self.natives.raw_get("report");
                if let Ok(r) = report {
                    let _ = r.call::<()>((id.to_u64() as i64, e.unwrap_or_default(), ""));
                }
            }
            Err(e) => self.sh.w.borrow_mut().log(Level::Error, e.to_string()),
        }
    }
    pub fn stop_script(&self, id: Id) {
        if self.running.borrow_mut().remove(&id) {
            self.call("stop", id.to_u64() as i64);
        }
    }
    /// Runs a line typed into the editor's command bar.
    pub fn eval(&self, src: &str) {
        self.deadline.set(Instant::now() + TIME_LIMIT);
        let r = syntax::translate(src).and_then(|c| {
            let print: Function = self.lua.globals().get("print").map_err(|e| e.to_string())?;
            let f = self
                .lua
                .load(format!("return {c}"))
                .set_name("=command")
                .into_function()
                .or_else(|_| self.lua.load(&c).set_name("=command").into_function());
            let v: MultiValue = f.and_then(|f| f.call(())).map_err(|e| clean_error(&e.to_string()))?;
            if !v.is_empty() {
                print.call::<()>(v).map_err(|e| e.to_string())?;
            }
            Ok(())
        });
        if let Err(e) = r {
            self.sh.w.borrow_mut().log(Level::Error, e);
        }
    }
}

fn state_val(s: State) -> Value {
    Value::Enum(EnumVal::of(
        "PlaybackState",
        match s {
            State::Begin => "Begin",
            State::Playing => "Playing",
            State::Paused => "Paused",
            State::Completed => "Completed",
            State::Cancelled => "Cancelled",
        },
    ))
}

fn constructors(lua: &Lua, sh: &Shared) -> Result<()> {
    let g = lua.globals();
    let o = |v: Option<f32>| v.unwrap_or(0.0);
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(move |_, (x, y, z): (Option<f32>, Option<f32>, Option<f32>)| Ok(V3(Vec3::new(o(x), o(y), o(z)))))?)?;
    for (n, v) in [("zero", Vec3::ZERO), ("one", Vec3::ONE), ("xAxis", Vec3::X), ("yAxis", Vec3::Y), ("zAxis", Vec3::Z)] {
        t.raw_set(n, V3(v))?;
    }
    g.raw_set("Vector3", t)?;
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(move |_, (x, y): (Option<f32>, Option<f32>)| Ok(V2(Vec2::new(o(x), o(y)))))?)?;
    t.raw_set("zero", V2(Vec2::ZERO))?;
    t.raw_set("one", V2(Vec2::ONE))?;
    g.raw_set("Vector2", t)?;

    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(move |_, (r, g, b): (Option<f32>, Option<f32>, Option<f32>)| Ok(C3(Vec3::new(o(r), o(g), o(b)))))?)?;
    t.raw_set("fromRGB", lua.create_function(move |_, (r, g, b): (Option<f32>, Option<f32>, Option<f32>)| Ok(C3(Vec3::new(o(r), o(g), o(b)) / 255.0)))?)?;
    t.raw_set("fromHSV", lua.create_function(|_, (h, s, v): (f32, f32, f32)| Ok(C3(from_hsv(h, s, v))))?)?;
    t.raw_set("fromHex", lua.create_function(|_, s: String| match parse_hex(&s) {
        Some(c) => Ok(C3(c)),
        None => err(format!("\"{s}\" is not a colour such as #FFAA00")),
    })?)?;
    g.raw_set("Color3", t)?;

    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(|l, a: Variadic<L>| {
        if let Some(L::UserData(_)) = a.first() {
            let p = V3::from_lua(a[0].clone(), l)?.0;
            return Ok(Cf(match a.get(1) {
                Some(v) if *v != L::Nil => CFrame::look_at(p, V3::from_lua(v.clone(), l)?.0),
                _ => CFrame::new(p, Quat::IDENTITY),
            }));
        }
        let n: Vec<f32> = a.iter().map(|v| f32::from_lua(v.clone(), l)).collect::<Result<_>>()?;
        let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
        Ok(Cf(CFrame::new(Vec3::new(at(0), at(1), at(2)), Quat::IDENTITY)))
    })?)?;
    t.raw_set("lookAt", lua.create_function(|_, (a, b): (V3, V3)| Ok(Cf(CFrame::look_at(a.0, b.0))))?)?;
    let angles = |deg: bool| {
        move |_: &Lua, (x, y, z): (Option<f32>, Option<f32>, Option<f32>)| {
            let v = Vec3::new(o(x), o(y), o(z));
            // Angles follows Roblox (X, then Y, then Z); fromDegrees matches the Rotation property.
            let q = if deg { euler_to_quat(v) } else { Quat::from_euler(glam::EulerRot::XYZ, v.x, v.y, v.z) };
            Ok(Cf(CFrame::new(Vec3::ZERO, q)))
        }
    };
    t.raw_set("Angles", lua.create_function(angles(false))?)?;
    t.raw_set("fromDegrees", lua.create_function(angles(true))?)?;
    t.raw_set("identity", Cf(CFrame::IDENTITY))?;
    g.raw_set("CFrame", t)?;

    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(move |_, (s, f): (Option<f32>, Option<f32>)| Ok(Ud(UDim::new(o(s), o(f)))))?)?;
    g.raw_set("UDim", t)?;
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(move |l, a: Variadic<L>| {
        if let Some(L::UserData(_)) = a.first() {
            let y = a.get(1).cloned().unwrap_or(L::Nil);
            return Ok(Ud2(UDim2 { x: Ud::from_lua(a[0].clone(), l)?.0, y: Ud::from_lua(y, l)?.0 }));
        }
        let n: Vec<f32> = a.iter().map(|v| f32::from_lua(v.clone(), l)).collect::<Result<_>>()?;
        let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
        Ok(Ud2(UDim2::new(at(0), at(1), at(2), at(3))))
    })?)?;
    t.raw_set("fromScale", lua.create_function(|_, (x, y): (f32, f32)| Ok(Ud2(UDim2::new(x, 0.0, y, 0.0))))?)?;
    t.raw_set("fromOffset", lua.create_function(|_, (x, y): (f32, f32)| Ok(Ud2(UDim2::new(0.0, x, 0.0, y))))?)?;
    g.raw_set("UDim2", t)?;
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(|_, (a, b): (f32, Option<f32>)| Ok(NRange(a, b.unwrap_or(a))))?)?;
    g.raw_set("NumberRange", t)?;
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(|_, (a, b): (L, Option<f32>)| {
        let v = match &a {
            L::Table(t) => {
                let mut v = vec![];
                for k in t.sequence_values::<Table>() {
                    let k = k?;
                    v.push((k.raw_get::<f32>(1)?, k.raw_get::<f32>(2)?));
                }
                v
            }
            a => {
                let Some(Value::Num(n)) = from_lua(a) else { return err("NumberSequence.new expects a number or a list") };
                vec![(0.0, n as f32), (1.0, b.unwrap_or(n as f32))]
            }
        };
        if v.is_empty() {
            return err("a NumberSequence needs at least one key");
        }
        Ok(NSeq(Arc::new(v)))
    })?)?;
    g.raw_set("NumberSequence", t)?;
    let t = lua.create_table()?;
    t.raw_set("new", lua.create_function(|l, (a, b): (L, Option<C3>)| {
        let v = match &a {
            L::Table(t) => {
                let mut v = vec![];
                for k in t.sequence_values::<Table>() {
                    let k = k?;
                    v.push((k.raw_get::<f32>(1)?, k.raw_get::<C3>(2)?.0));
                }
                v
            }
            a => {
                let c = C3::from_lua(a.clone(), l)?.0;
                vec![(0.0, c), (1.0, b.map(|b| b.0).unwrap_or(c))]
            }
        };
        if v.is_empty() {
            return err("a ColorSequence needs at least one key");
        }
        Ok(CSeq(Arc::new(v)))
    })?)?;
    g.raw_set("ColorSequence", t)?;

    let t = lua.create_table()?;
    let s = sh.clone();
    t.raw_set("new", lua.create_function(move |lua, (c, p): (String, Option<Inst>)| {
        let id = {
            let mut w = s.w.borrow_mut();
            if !schema::class(&c).is_some_and(|c| c.creatable) {
                let close = schema::schema()
                    .classes
                    .iter()
                    .filter(|k| k.creatable)
                    .map(|k| (distance(&c.to_lowercase(), &k.name.to_lowercase()), k.name))
                    .min()
                    .filter(|m| m.0 <= 3)
                    .map(|m| format!(" (did you mean {}?)", m.1))
                    .unwrap_or_default();
                return err(format!("Instance.new: \"{c}\" is not a class you can create{close}"));
            }
            let id = w.dom.create(&c);
            if let Some(p) = p {
                w.dom.set_parent(id, Some(p.0)).map_err(Error::RuntimeError)?;
            }
            id
        };
        s.inst(lua, id)
    })?)?;
    g.raw_set("Instance", t)?;
    Ok(())
}

fn methods(lua: &Lua, sh: &Shared) -> Result<()> {
    let m = &sh.methods;
    macro_rules! def {
        ($name:literal, |$s:ident, $lua:ident, $id:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let $s = sh.clone();
            m.raw_set($name, lua.create_function(move |$lua: &Lua, (this, $($a,)*): (Inst, $($t,)*)| {
                let $id = this.0;
                let _ = &$lua;
                if $name != "Destroy" && !$s.w.borrow().dom.exists($id) {
                    return err(concat!("cannot call ", $name, ": the object has been destroyed"));
                }
                $body
            })?)?;
        }};
    }
    def!("Destroy", |s, _l, id| {
        let all = {
            let w = s.w.borrow();
            let Some(i) = w.dom.get(id) else { return Ok(()) };
            if matches!(i.class.name, "DataModel" | "Scenes" | "Storage" | "Global" | "Players" | "Player") || w.active == Some(id) {
                return err(format!("{} cannot be destroyed", i.name));
            }
            let mut v = vec![id];
            v.extend(w.dom.descendants(id));
            v.retain(|d| w.watched.contains(d));
            v
        };
        let fire = s.fire.borrow().clone().expect("runtime ready");
        for d in all {
            fire.call::<()>((d.to_u64() as i64, "Destroying"))?;
        }
        s.w.borrow_mut().dom.destroy(id);
        Ok(())
    });
    def!("Clone", |s, l, id| {
        let c = s.w.borrow_mut().dom.clone_tree(id);
        s.opt_inst(l, c)
    });
    def!("FindFirstChild", |s, l, id, name: String, deep: Option<bool>| {
        let r = {
            let w = s.w.borrow();
            w.dom.find(id, &name).or_else(|| {
                deep.unwrap_or(false)
                    .then(|| w.dom.descendants(id).into_iter().find(|d| &*w.dom.get(*d).unwrap().name == name.as_str()))
                    .flatten()
            })
        };
        s.opt_inst(l, r)
    });
    def!("FindFirstChildOfClass", |s, l, id, c: String| {
        let r = {
            let w = s.w.borrow();
            w.dom.children(id).iter().copied().find(|k| w.dom.get(*k).unwrap().class.name == c)
        };
        s.opt_inst(l, r)
    });
    def!("FindFirstChildWhichIsA", |s, l, id, c: String, deep: Option<bool>| {
        let r = {
            let w = s.w.borrow();
            if deep.unwrap_or(false) { w.dom.find_deep(id, &c) } else { w.dom.find_class(id, &c) }
        };
        s.opt_inst(l, r)
    });
    def!("FindFirstAncestor", |s, l, id, name: String| {
        let r = {
            let w = s.w.borrow();
            let mut c = w.dom.get(id).and_then(|i| i.parent);
            while let Some(x) = c {
                let i = w.dom.get(x).unwrap();
                if *i.name == *name {
                    break;
                }
                c = i.parent;
            }
            c
        };
        s.opt_inst(l, r)
    });
    def!("FindFirstAncestorOfClass", |s, l, id, c: String| {
        let r = s.w.borrow().dom.ancestor_of_class(id, &c);
        s.opt_inst(l, r)
    });
    def!("GetChildren", |s, l, id| {
        let v = s.w.borrow().dom.children(id).to_vec();
        s.list(l, &v)
    });
    def!("GetDescendants", |s, l, id| {
        let v = s.w.borrow().dom.descendants(id);
        s.list(l, &v)
    });
    def!("ClearAllChildren", |s, _l, id| {
        let v = s.w.borrow().dom.children(id).to_vec();
        let mut w = s.w.borrow_mut();
        v.into_iter().for_each(|c| w.dom.destroy(c));
        Ok(())
    });
    def!("IsA", |s, _l, id, c: String| Ok(s.w.borrow().dom.get(id).unwrap().is_a(&c)));
    def!("IsDescendantOf", |s, _l, id, o: Option<Inst>| Ok(o.is_some_and(|o| s.w.borrow().dom.is_descendant(id, o.0))));
    def!("IsAncestorOf", |s, _l, id, o: Option<Inst>| Ok(o.is_some_and(|o| s.w.borrow().dom.is_descendant(o.0, id))));
    def!("GetFullName", |s, _l, id| Ok(s.w.borrow().dom.path(id)));
    def!("SetAttribute", |s, _l, id, n: String, v: L| {
        match from_lua(&v) {
            Some(Value::Ref(_)) | Some(Value::Enum(_)) | None => err(format!("attributes cannot hold a {}", type_of(&v))),
            Some(v) => {
                s.w.borrow_mut().dom.set_attr(id, &n, v);
                Ok(())
            }
        }
    });
    def!("GetAttribute", |s, l, id, n: String| {
        let v = s.w.borrow().dom.get(id).unwrap().attrs.get(&n).cloned().unwrap_or(Value::Nil);
        s.to_lua(l, &v)
    });
    def!("GetAttributes", |s, l, id| {
        let a = s.w.borrow().dom.get(id).unwrap().attrs.clone();
        let t = l.create_table()?;
        for (k, v) in a {
            t.raw_set(k, s.to_lua(l, &v)?)?;
        }
        Ok(t)
    });
    def!("AddTag", |s, _l, id, t: String| {
        let mut w = s.w.borrow_mut();
        let tags = &mut w.dom.get_mut(id).unwrap().tags;
        if !tags.contains(&t) {
            tags.push(t);
        }
        Ok(())
    });
    def!("RemoveTag", |s, _l, id, t: String| {
        s.w.borrow_mut().dom.get_mut(id).unwrap().tags.retain(|x| *x != t);
        Ok(())
    });
    def!("HasTag", |s, _l, id, t: String| Ok(s.w.borrow().dom.get(id).unwrap().tags.contains(&t)));
    def!("GetTags", |s, _l, id| Ok(s.w.borrow().dom.get(id).unwrap().tags.clone()));

    def!("GetService", |s, l, _id, n: String| {
        let t: Table = l.named_registry_value("services")?;
        let v: L = t.raw_get(n.as_str())?;
        if v != L::Nil {
            return Ok(v);
        }
        let id = {
            let w = s.w.borrow();
            match n.as_str() {
                "Workspace" => w.active,
                "Lighting" => w.lighting(),
                "Players" => Some(w.dom.players),
                "ReplicatedStorage" | "ServerStorage" | "Storage" => Some(w.dom.storage),
                "ServerScriptService" | "Global" => Some(w.dom.global),
                "Scenes" => Some(w.dom.scenes),
                _ => return err(format!("there is no service called \"{n}\"")),
            }
        };
        s.opt_inst(l, id)
    });
    def!("Quit", |s, _l, _id| {
        s.w.borrow_mut().quit = true;
        Ok(())
    });
    def!("Load", |s, _l, _id, n: L| {
        let name = match &n {
            L::String(s) => s.to_string_lossy(),
            L::UserData(u) if u.is::<Inst>() => {
                let i = u.borrow::<Inst>()?.0;
                s.w.borrow().dom.get(i).map(|i| i.name.to_string()).unwrap_or_default()
            }
            _ => return err(format!("Scenes:Load expects a scene name, got {}", type_of(&n))),
        };
        let mut w = s.w.borrow_mut();
        if w.dom.find(w.dom.scenes, &name).is_none() {
            return err(format!("there is no scene called \"{name}\""));
        }
        w.pending_scene = Some(name);
        Ok(())
    });
    def!("Reload", |s, _l, _id| {
        let mut w = s.w.borrow_mut();
        let n = w.active.and_then(|a| w.dom.get(a)).map(|a| a.name.to_string());
        w.pending_scene = n;
        Ok(())
    });
    def!("GetActive", |s, l, _id| {
        let a = s.w.borrow().active;
        s.opt_inst(l, a)
    });
    def!("Raycast", |s, l, _id, o: V3, d: V3, params: Option<Table>| {
        let (mut ids, mut include, mut triggers) = (vec![], false, false);
        if let Some(t) = params {
            for i in t.raw_get::<Option<Table>>("FilterDescendantsInstances")?.iter().flat_map(|t| t.sequence_values::<Inst>()) {
                ids.push(i?.0);
            }
            include = match t.raw_get::<L>("FilterType")? {
                L::String(s) => s.to_string_lossy() == "Include",
                L::Table(t) => t.raw_get::<String>("Name")? == "Include",
                _ => false,
            };
            triggers = t.raw_get::<Option<bool>>("HitTriggers")?.unwrap_or(false);
        }
        let hit = {
            let w = s.w.borrow();
            let inside = |i: Id| ids.iter().any(|f| *f == i || w.dom.is_descendant(i, *f));
            let skip = |i: Id| inside(i) != include;
            let none = |_: Id| false;
            let f: &dyn Fn(Id) -> bool = if ids.is_empty() && !include { &none } else { &skip };
            w.physics.raycast(o.0, d.0, d.0.length(), f, triggers)
        };
        let Some(h) = hit else { return Ok(L::Nil) };
        let t = l.create_table()?;
        t.raw_set("Instance", s.inst(l, h.id)?)?;
        t.raw_set("Position", V3(h.pos))?;
        t.raw_set("Normal", V3(h.normal))?;
        t.raw_set("Distance", h.distance)?;
        let mat = s.w.borrow().dom.read(h.id, P::Material).unwrap_or(Value::Nil);
        t.raw_set("Material", s.to_lua(l, &mat)?)?;
        Ok(L::Table(t))
    });
    def!("GetPartsInBox", |s, l, _id, c: Cf, size: V3| {
        let v = s.w.borrow().physics.parts_in_box(&c.0, size.0);
        s.list(l, &v)
    });
    def!("GetPartsInRadius", |s, l, _id, p: V3, r: f32| {
        let v = {
            let w = s.w.borrow();
            let mut v = w.physics.parts_in_box(&CFrame::new(p.0, Quat::IDENTITY), Vec3::splat(r * 2.0));
            v.retain(|i| {
                // Distance to the part's box.
                let i = w.dom.get(*i).unwrap();
                let l = i.cframe().inverse().point(p.0);
                let h = i.vec3(P::Size) * 0.5;
                (l - l.clamp(-h, h)).length() <= r
            });
            v
        };
        s.list(l, &v)
    });
    def!("PivotTo", |s, _l, id, c: Cf| {
        s.w.borrow_mut().dom.pivot_to(id, c.0);
        Ok(())
    });
    def!("GetPivot", |s, _l, id| Ok(Cf(s.w.borrow().dom.world_cframe(id).unwrap_or(CFrame::IDENTITY))));
    def!("GetBoundingBox", |s, _l, id| {
        let (a, b) = s.w.borrow().dom.bounds(id).unwrap_or_default();
        Ok((Cf(CFrame::new((a + b) * 0.5, Quat::IDENTITY)), V3(b - a)))
    });
    def!("GetExtentsSize", |s, _l, id| {
        let (a, b) = s.w.borrow().dom.bounds(id).unwrap_or_default();
        Ok(V3(b - a))
    });
    def!("MoveTo", |s, _l, id, p: V3| {
        let mut w = s.w.borrow_mut();
        if w.dom.get(id).unwrap().is_a("Humanoid") {
            if let Some(c) = w.chars.get_mut(&id) {
                c.goal = Some((p.0, 8.0));
            }
        } else if let Some(c) = w.dom.world_cframe(id) {
            w.dom.pivot_to(id, CFrame::new(p.0, c.rot));
        }
        Ok(())
    });
    def!("Move", |s, _l, id, d: V3| {
        if let Some(c) = s.w.borrow_mut().chars.get_mut(&id) {
            c.wish = (d.0 != Vec3::ZERO).then_some(d.0);
            c.goal = None;
        }
        Ok(())
    });
    def!("Jump", |s, _l, id| {
        if let Some(c) = s.w.borrow_mut().chars.get_mut(&id) {
            c.jump = true;
        }
        Ok(())
    });
    def!("TakeDamage", |s, _l, id, n: f64| {
        let mut w = s.w.borrow_mut();
        let h = w.dom.get(id).unwrap().num(P::Health) as f64;
        w.dom.set(id, P::Health, Value::Num((h - n).max(0.0))).map_err(Error::RuntimeError)?;
        Ok(())
    });
    // Forces act on the physics body, which may still be waiting for this frame's changes.
    fn ready(w: &mut World, id: Id) {
        if !w.physics.has(id) && w.active.is_some_and(|a| w.dom.is_descendant(id, a)) {
            w.physics.add_part(&w.dom, id);
        }
    }
    def!("ApplyImpulse", |s, _l, id, v: V3| {
        let w = &mut *s.w.borrow_mut();
        ready(w, id);
        w.physics.impulse(id, v.0);
        Ok(())
    });
    def!("ApplyAngularImpulse", |s, _l, id, v: V3| {
        let w = &mut *s.w.borrow_mut();
        ready(w, id);
        w.physics.angular_impulse(id, v.0);
        Ok(())
    });
    def!("GetMass", |s, _l, id| {
        let w = &mut *s.w.borrow_mut();
        ready(w, id);
        Ok(w.physics.mass(id))
    });
    def!("GetTouchingParts", |s, l, id| {
        let v = {
            let w = s.w.borrow();
            let i = w.dom.get(id).unwrap();
            let mut v = w.physics.parts_in_box(&i.cframe(), i.vec3(P::Size) + 0.05);
            v.retain(|x| *x != id);
            v
        };
        s.list(l, &v)
    });
    def!("WorldToScreenPoint", |s, _l, id, p: V3| {
        let w = s.w.borrow();
        let Some(v) = crate::engine::view_of(&w.dom, id, w.viewport) else { return err("the camera is gone") };
        let c = v.view_proj * p.0.extend(1.0);
        let n = Vec2::new(c.x, c.y) / c.w.abs().max(1e-5);
        let px = Vec2::new(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5) * w.canvas();
        Ok((V3(px.extend((p.0 - v.pos).dot(v.look))), c.w > 0.0 && n.abs().max_element() <= 1.0))
    });
    def!("ScreenPointToRay", |s, l, _id, x: f32, y: f32| {
        let Some((o, d)) = s.w.borrow().screen_ray(Vec2::new(x, y)) else { return err("there is no active camera") };
        let t = l.create_table()?;
        t.raw_set("Origin", V3(o))?;
        t.raw_set("Direction", V3(d))?;
        Ok(t)
    });
    def!("Emit", |s, _l, id, n: Option<u32>| {
        s.w.borrow_mut().particles.emitters.entry(id).or_default().burst += n.unwrap_or(10).min(4000);
        Ok(())
    });
    def!("Clear", |s, _l, id| {
        s.w.borrow_mut().particles.emitters.remove(&id);
        Ok(())
    });
    for (n, c) in [("Play", SoundCmd::Play), ("Stop", SoundCmd::Stop), ("Pause", SoundCmd::Pause), ("Resume", SoundCmd::Resume)] {
        let s = sh.clone();
        m.raw_set(n, lua.create_function(move |_, (i, fade): (Inst, Option<f32>)| {
            let mut w = s.w.borrow_mut();
            if w.dom.get(i.0).is_some_and(|i| i.is_a("Animation")) {
                let c = match c {
                    SoundCmd::Play => Cmd::Play(fade.unwrap_or(0.0).max(0.0)),
                    SoundCmd::Resume => Cmd::Resume,
                    SoundCmd::Pause => Cmd::Pause,
                    SoundCmd::Stop => Cmd::Stop,
                };
                // Visible to the script right away, as with every other property.
                let _ = w.dom.set(i.0, P::Playing, Value::Bool(matches!(c, Cmd::Play(_) | Cmd::Resume)));
                w.anims.cmds.push((i.0, c));
                return Ok(());
            }
            w.sound_cmds.push((i.0, c));
            Ok(())
        })?)?;
    }
    def!("GetPlayers", |s, l, _id| {
        let p = s.w.borrow().local_player();
        s.list(l, p.as_slice())
    });
    def!("GetPlayerFromCharacter", |s, l, _id, c: Option<Inst>| {
        let p = {
            let w = s.w.borrow();
            w.local_player().filter(|_| c.is_some() && w.local_character() == c.map(|c| c.0))
        };
        s.opt_inst(l, p)
    });
    def!("LoadCharacter", |s, _l, _id| {
        s.w.borrow_mut().want_spawn = true;
        Ok(())
    });
    def!("CaptureFocus", |s, _l, id| {
        crate::engine::focus_box(&mut s.w.borrow_mut(), id);
        Ok(())
    });
    def!("ReleaseFocus", |s, _l, id| {
        let mut w = s.w.borrow_mut();
        if w.focus == Some(id) {
            w.focus = None;
        }
        Ok(())
    });
    def!("IsFocused", |s, _l, id| Ok(s.w.borrow().focus == Some(id)));
    Ok(())
}

fn natives(lua: &Lua, sh: &Shared, chunks: &Chunks) -> Result<Table> {
    let n = lua.create_table()?;
    n.raw_set("methods", &sh.methods)?;
    n.raw_set("studio", sh.w.borrow().studio)?;
    let enums = lua.create_table()?;
    for (i, (name, items)) in ENUMS.iter().enumerate() {
        let t = lua.create_sequence_from(items.iter().copied())?;
        t.raw_set("name", *name)?;
        enums.raw_set(i + 1, t)?;
    }
    n.raw_set("enums", enums)?;
    macro_rules! f {
        ($name:literal, |$s:ident, $lua:ident, $a:pat_param| -> $t:ty { $($b:tt)* }) => {{
            let $s = sh.clone();
            n.raw_set($name, lua.create_function(move |$lua: &Lua, $a: $t| { let _ = (&$s, &$lua); $($b)* })?)?;
        }};
    }
    f!("typeof", |_s, _l, v| -> L { Ok(type_of(&v)) });
    f!("id", |_s, _l, i| -> Inst { Ok(i.0.to_u64() as i64) });
    f!("watch", |s, _l, i| -> i64 {
        s.w.borrow_mut().watched.insert(Id::from_u64(i as u64));
        Ok(())
    });
    f!("unix", |_s, _l, ()| -> () {
        Ok(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
    });
    f!("noise", |_s, _l, (x, y, z)| -> (f64, Option<f64>, Option<f64>) { Ok(noise(x, y.unwrap_or(0.0), z.unwrap_or(0.0))) });
    f!("canon", |_s, _l, p| -> String { Ok(P::from_name(&p).map(|p| p.name()).unwrap_or("").to_string()) });
    f!("has_prop", |s, _l, (i, p)| -> (Inst, String) {
        let w = s.w.borrow();
        Ok(P::from_name(&p).is_some_and(|p| w.dom.read(i.0, p).is_some()))
    });
    let (s, ch) = (sh.clone(), chunks.clone());
    n.raw_set("log", lua.create_function(move |_, (lv, text, id): (String, String, Option<i64>)| {
        let (text, _) = resolve(&ch.borrow(), &text);
        let level = match lv.as_str() {
            "warn" => Level::Warn,
            "error" => Level::Error,
            _ => Level::Info,
        };
        let mut w = s.w.borrow_mut();
        let script = id.map(|i| Id::from_u64(i as u64)).filter(|i| w.dom.exists(*i)).map(|i| (w.dom.path(i), 0));
        w.push_log(LogLine { level, text, script });
        Ok(())
    })?)?;
    let (s, ch) = (sh.clone(), chunks.clone());
    n.raw_set("report", lua.create_function(move |_, (_, msg, tb): (Option<i64>, String, String)| {
        let ch = ch.borrow();
        let (mut text, mut loc) = resolve(&ch, &clean_error(&msg));
        if loc.is_none() {
            // Errors raised by the engine carry no position: take the innermost script line.
            loc = resolve(&ch, &tb).1;
            if let Some((p, l)) = &loc {
                text = format!("{p}:{l}: {text}");
            }
        }
        s.w.borrow_mut().push_log(LogLine { level: Level::Error, text, script: loc });
        Ok(())
    })?)?;
    let (s, ch) = (sh.clone(), chunks.clone());
    n.raw_set("load", lua.create_function(move |lua, i: Inst| {
        let (src, path) = {
            let w = s.w.borrow();
            let Some(inst) = w.dom.get(i.0) else { return Ok((None, Some("the script is gone".to_string()))) };
            (inst.str(P::Source), w.dom.path(i.0))
        };
        let env = lua.create_table()?;
        env.raw_set("script", s.inst(lua, i.0)?)?;
        let meta = lua.create_table()?;
        meta.raw_set("__index", lua.globals())?;
        env.set_metatable(Some(meta))?;
        Ok(match compile(lua, &ch, &src, i.0, &path, env) {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e)),
        })
    })?)?;
    n.raw_set("load_text", lua.create_function(|lua, (src, name, env): (String, String, Table)| {
        // Text only: bytecode could crash the interpreter.
        let r = syntax::translate(&src).and_then(|c| {
            lua.load(c).set_name(format!("={name}")).set_mode(mlua::ChunkMode::Text).set_environment(env).into_function().map_err(|e| clean_error(&e.to_string()))
        });
        Ok(match r {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e)),
        })
    })?)?;
    f!("input_query", |s, _l, (what, arg)| -> (String, L) {
        let w = s.w.borrow();
        let i = &w.input;
        let name = match &arg {
            L::String(s) => s.to_string_lossy(),
            L::Table(t) => t.raw_get::<Option<String>>("Name")?.unwrap_or_default(),
            L::Integer(n) => n.to_string(),
            L::Number(n) => (*n as i64).to_string(),
            _ => "1".into(),
        };
        if what.starts_with("Key") {
            let Some(k) = crate::input::key(&name) else { return err(format!("\"{name}\" is not a key. See Enum.KeyCode")) };
            return Ok(match what.as_str() {
                "KeyDown" => i.down.contains(k),
                "KeyPressed" => i.pressed.contains(k),
                _ => i.released.contains(k),
            });
        }
        let b = match name.as_str() {
            "1" | "Left" | "MouseButton1" => 1,
            "2" | "Right" | "MouseButton2" => 2,
            "3" | "Middle" | "MouseButton3" => 3,
            _ => return err(format!("\"{name}\" is not a mouse button. Use 1, 2 or 3")),
        };
        Ok(match what.as_str() {
            "MouseDown" => i.mouse_down[b],
            "MousePressed" => i.mouse_pressed[b],
            _ => i.mouse_released[b],
        })
    });
    f!("input_get", |s, l, k| -> String {
        let w = s.w.borrow();
        let i = &w.input;
        let v = match k.as_str() {
            "MousePosition" => Value::Vec2(i.mouse),
            "MouseDelta" => Value::Vec2(i.delta),
            "MouseWheel" => Value::Num(i.wheel as f64),
            "MoveVector" => Value::Vec2(i.move_vector(true)),
            "MouseIconEnabled" => Value::Bool(!i.icon_hidden),
            "MouseBehavior" => Value::Enum(EnumVal::of("MouseBehavior", if i.lock_center { "LockCenter" } else { "Default" })),
            "MouseTarget" => Value::Ref(w.mouse_hit().map(|h| h.id)),
            "MouseHit" => w.mouse_hit().map(|h| Value::Vec3(h.pos)).unwrap_or(Value::Nil),
            _ => return Ok((L::Nil, Some("missing"))),
        };
        drop(w);
        Ok((s.to_lua(l, &v)?, None))
    });
    f!("input_set", |s, _l, (k, v)| -> (String, L) {
        let mut w = s.w.borrow_mut();
        match k.as_str() {
            "MouseBehavior" => {
                let ty = enum_type("MouseBehavior").unwrap();
                let Some(Value::Enum(e)) = from_lua(&v).and_then(|v| v.coerce(PType::Enum(ty))) else {
                    return err("MouseBehavior expects Default or LockCenter");
                };
                w.input.lock_center = e.name() == "LockCenter";
            }
            "MouseIconEnabled" => w.input.icon_hidden = v == L::Boolean(false),
            _ => return Ok(false),
        }
        Ok(true)
    });
    f!("setting_get", |s, l, k| -> String {
        let w = s.w.borrow();
        let t = &w.settings;
        let v = match k.as_str() {
            "Volume" => Value::Num(t.volume as f64),
            "MouseSpeed" => Value::Num(t.mouse_speed as f64),
            "InvertY" => Value::Bool(t.invert_y),
            "MaxFps" => Value::Num(t.max_fps as f64),
            "ShowFps" => Value::Bool(t.show_fps),
            "Fullscreen" => Value::Bool(t.fullscreen),
            "VSync" => Value::Bool(t.vsync),
            "Quality" => Value::str(&t.quality),
            "RenderScale" => Value::Num(t.render_scale as f64),
            "Shadows" => Value::Bool(t.shadows),
            "AmbientOcclusion" => Value::Bool(t.ambient_occlusion),
            "Antialiasing" => Value::Bool(t.antialiasing),
            _ => return err(format!("{k} is not a valid member of GameSettings")),
        };
        drop(w);
        s.to_lua(l, &v)
    });
    f!("setting_set", |s, _l, (k, v)| -> (String, L) {
        let mut w = s.w.borrow_mut();
        let t = &mut w.settings;
        let num = |a: f32, b: f32| match &v {
            L::Number(n) if n.is_finite() => Ok((*n as f32).clamp(a, b)),
            L::Integer(n) => Ok((*n as f32).clamp(a, b)),
            _ => err(format!("GameSettings.{k} expects a number, got {}", type_of(&v))),
        };
        let yes = || v.as_boolean().ok_or_else(|| err::<()>(format!("GameSettings.{k} expects true or false, got {}", type_of(&v))).unwrap_err());
        match k.as_str() {
            "Volume" => t.volume = num(0.0, 1.0)?,
            "MouseSpeed" => t.mouse_speed = num(0.05, 10.0)?,
            "InvertY" => t.invert_y = yes()?,
            "MaxFps" => t.max_fps = num(0.0, 1000.0)? as u32,
            "ShowFps" => t.show_fps = yes()?,
            "Fullscreen" => t.fullscreen = yes()?,
            "VSync" => t.vsync = yes()?,
            "Quality" => match ["Low", "Medium", "High", "Ultra"].into_iter().find(|q| matches!(&v, L::String(s) if s.as_bytes() == q.as_bytes())) {
                Some(q) => t.quality = q.into(),
                None => return err("GameSettings.Quality expects \"Low\", \"Medium\", \"High\" or \"Ultra\""),
            },
            "RenderScale" => t.render_scale = num(0.25, 2.0)?,
            "Shadows" => t.shadows = yes()?,
            "AmbientOcclusion" => t.ambient_occlusion = yes()?,
            "Antialiasing" => t.antialiasing = yes()?,
            _ => return err(format!("{k} is not a valid member of GameSettings")),
        }
        Ok(())
    });
    let next = Rc::new(Cell::new(1u64));
    f!("tween_create", |s, _l, (i, goals, time, style, dir, rep, rev, delay)| -> (Inst, Table, f32, L, L, i32, bool, f32) {
        let en = |v: &L, t: &str| -> Result<&'static str> {
            match from_lua(v).unwrap_or(Value::Nil) {
                // Missing style and direction take the usual defaults.
                Value::Nil => Ok(if t == "EasingStyle" { "Quad" } else { "Out" }),
                v => match v.coerce(PType::Enum(enum_type(t).unwrap())) {
                    Some(Value::Enum(e)) => Ok(e.name()),
                    _ => err(format!("expected an Enum.{t}")),
                },
            }
        };
        let (style, dir) = (en(&style, "EasingStyle")?, en(&dir, "EasingDirection")?);
        let mut w = s.w.borrow_mut();
        let Some(inst) = w.dom.get(i.0) else { return Ok((None, Some("the object has been destroyed".to_string()))) };
        let class = inst.class;
        let mut props = vec![];
        for p in goals.pairs::<String, L>() {
            let (k, v) = p?;
            let Some(pid) = P::from_name(&k) else {
                return Ok((None, Some(format!("{k} is not a valid member of {}", class.name))));
            };
            let Some(cur) = w.dom.read(i.0, pid) else {
                return Ok((None, Some(format!("{k} is not a valid member of {}", class.name))));
            };
            let ty = if pid == P::CFrame { PType::CFrame } else { class.prop(pid).map(|d| d.ty).unwrap_or(PType::Str) };
            let to = from_lua(&v).and_then(|v| v.coerce(ty));
            match to {
                Some(to) if cur.lerp(&to, 0.5).is_some() => props.push((pid, None, to)),
                _ => return Ok((None, Some(format!("{}.{k} cannot be tweened to a {}", class.name, type_of(&v))))),
            }
        }
        let id = next.get();
        next.set(id + 1);
        w.tweens.push(Tween {
            id,
            target: i.0,
            props,
            time,
            style,
            dir,
            repeats: rep,
            reverses: rev,
            delay,
            elapsed: 0.0,
            state: State::Begin,
        });
        Ok((Some(id as i64), None))
    });
    f!("tween_set", |s, _l, (id, what)| -> (i64, String) {
        let mut w = s.w.borrow_mut();
        let w = &mut *w;
        let Some(k) = w.tweens.iter().position(|t| t.id == id as u64) else { return Ok(()) };
        match what.as_str() {
            "Play" => {
                let (target, props): (Id, Vec<P>) = (w.tweens[k].target, w.tweens[k].props.iter().map(|p| p.0).collect());
                // A new tween takes over from older ones animating the same property.
                for (j, t) in w.tweens.iter_mut().enumerate() {
                    if j != k && t.target == target && t.state == State::Playing {
                        t.props.retain(|p| !props.contains(&p.0));
                    }
                }
                let t = &mut w.tweens[k];
                if t.state != State::Paused {
                    t.elapsed = 0.0;
                    t.props.iter_mut().for_each(|p| p.1 = None);
                }
                t.state = State::Playing;
            }
            "Pause" if w.tweens[k].state == State::Playing => w.tweens[k].state = State::Paused,
            "Cancel" => w.tweens[k].state = State::Cancelled,
            _ => {}
        }
        Ok(())
    });
    f!("tween_state", |s, l, id| -> i64 {
        let st = s.w.borrow().tweens.iter().find(|t| t.id == id as u64).map(|t| t.state).unwrap_or(State::Completed);
        s.to_lua(l, &state_val(st))
    });
    f!("tween_drop", |s, _l, id| -> i64 {
        // Runs inside the garbage collector, possibly while the world is in use.
        if let Ok(mut w) = s.w.try_borrow_mut() {
            w.tweens.retain(|t| t.id != id as u64 || t.state == State::Playing);
        }
        Ok(())
    });
    f!("save_get", |s, l, k| -> String {
        let v = s.w.borrow().saves.get(&k).cloned();
        v.map(|v| json_to_lua(l, &v)).unwrap_or(Ok(L::Nil))
    });
    f!("save_set", |s, _l, (k, v)| -> (String, L) {
        let mut w = s.w.borrow_mut();
        if v == L::Nil {
            w.saves.remove(&k);
        } else {
            match lua_to_json(&v, 0) {
                Ok(j) => {
                    w.saves.insert(k, j);
                }
                Err(e) => return Ok(Some(format!("SaveService: {e}"))),
            }
        }
        w.saves_dirty = true;
        Ok(None)
    });
    f!("json_encode", |_s, _l, v| -> L {
        Ok(match lua_to_json(&v, 0) {
            Ok(j) => (Some(j.to_string()), None),
            Err(e) => (None, Some(e)),
        })
    });
    f!("json_decode", |_s, l, t| -> String {
        match serde_json::from_str::<serde_json::Value>(&t) {
            Ok(j) => Ok((true, json_to_lua(l, &j)?)),
            Err(e) => Ok((false, format!("invalid JSON: {e}").into_lua(l)?)),
        }
    });
    f!("sound_shot", |s, _l, (id, v, sp)| -> (String, f32, f32) {
        s.w.borrow_mut().audio.one_shot(&id, v.clamp(0.0, 10.0), sp);
        Ok(())
    });
    f!("tagged", |s, l, t| -> String {
        let v = {
            let w = s.w.borrow();
            let mut v = vec![];
            for r in [w.active, Some(w.dom.global)].into_iter().flatten() {
                w.dom.walk(r, &mut |id, i| {
                    if i.tags.contains(&t) {
                        v.push(id);
                    }
                });
            }
            v
        };
        s.list(l, &v)
    });
    Ok(n)
}
