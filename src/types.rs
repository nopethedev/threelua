//! Value types shared by the instance tree, Lua, the editor and save files.
use crate::dom::Id;
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CFrame {
    pub pos: Vec3,
    pub rot: Quat,
}

impl CFrame {
    pub const IDENTITY: CFrame = CFrame { pos: Vec3::ZERO, rot: Quat::IDENTITY };
    pub fn new(pos: Vec3, rot: Quat) -> Self {
        CFrame { pos, rot }
    }
    /// Looks from `eye` towards `target`; -Z is forward.
    pub fn look_at(eye: Vec3, target: Vec3) -> Self {
        let f = (target - eye).normalize_or(Vec3::NEG_Z);
        let up = if f.y.abs() > 0.9999 { Vec3::Z } else { Vec3::Y };
        let r = f.cross(up).normalize_or(Vec3::X);
        let u = r.cross(f);
        CFrame { pos: eye, rot: Quat::from_mat3(&glam::Mat3::from_cols(r, u, -f)).normalize() }
    }
    pub fn mul(&self, o: &CFrame) -> CFrame {
        CFrame { pos: self.pos + self.rot * o.pos, rot: (self.rot * o.rot).normalize() }
    }
    pub fn inverse(&self) -> CFrame {
        let r = self.rot.inverse();
        CFrame { pos: r * -self.pos, rot: r }
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.pos + self.rot * p
    }
    pub fn lerp(&self, o: &CFrame, t: f32) -> CFrame {
        CFrame { pos: self.pos.lerp(o.pos, t), rot: self.rot.slerp(o.rot, t) }
    }
    pub fn look(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }
    pub fn right(&self) -> Vec3 {
        self.rot * Vec3::X
    }
    pub fn up(&self) -> Vec3 {
        self.rot * Vec3::Y
    }
    pub fn mat4(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rot, self.pos)
    }
}

/// Degrees (X, Y, Z) to a quaternion, applied Y then X then Z like Roblox's `Orientation`.
pub fn euler_to_quat(deg: Vec3) -> Quat {
    if deg == Vec3::ZERO {
        return Quat::IDENTITY;
    }
    Quat::from_euler(EulerRot::YXZ, deg.y.to_radians(), deg.x.to_radians(), deg.z.to_radians())
}
pub fn quat_to_euler(q: Quat) -> Vec3 {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    let v = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    if v.is_finite() {
        v
    } else {
        Vec3::ZERO
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct UDim {
    pub scale: f32,
    pub offset: f32,
}
impl UDim {
    pub const fn new(scale: f32, offset: f32) -> Self {
        UDim { scale, offset }
    }
    pub fn px(&self, parent: f32) -> f32 {
        self.scale * parent + self.offset
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct UDim2 {
    pub x: UDim,
    pub y: UDim,
}
impl UDim2 {
    pub const fn new(xs: f32, xo: f32, ys: f32, yo: f32) -> Self {
        UDim2 { x: UDim::new(xs, xo), y: UDim::new(ys, yo) }
    }
    pub fn px(&self, parent: Vec2) -> Vec2 {
        Vec2::new(self.x.px(parent.x), self.y.px(parent.y))
    }
}

/// Index into [`ENUMS`] plus the index of the item inside that enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EnumVal {
    pub ty: u8,
    pub item: u8,
}
impl EnumVal {
    pub fn name(&self) -> &'static str {
        ENUMS[self.ty as usize].1[self.item as usize]
    }
    pub fn type_name(&self) -> &'static str {
        ENUMS[self.ty as usize].0
    }
    pub fn parse(ty: u8, s: &str) -> Option<EnumVal> {
        let item = ENUMS[ty as usize].1.iter().position(|i| *i == s)?;
        Some(EnumVal { ty, item: item as u8 })
    }
    pub fn of(ty: &str, s: &str) -> EnumVal {
        let t = enum_type(ty).unwrap_or_else(|| panic!("unknown enum {ty}"));
        EnumVal::parse(t, s).unwrap_or_else(|| panic!("unknown enum item {ty}.{s}"))
    }
}
pub fn enum_type(name: &str) -> Option<u8> {
    ENUMS.iter().position(|e| e.0 == name).map(|i| i as u8)
}

pub const MATERIALS: &[&str] = &[
    "Plastic", "SmoothPlastic", "Metal", "DiamondPlate", "CorrodedMetal", "Wood", "WoodPlanks", "Concrete", "Brick",
    "Cobblestone", "Slate", "Marble", "Granite", "Grass", "Ground", "Sand", "Snow", "Ice", "Fabric", "Glass", "Neon",
    "Water",
];

pub const KEYS: &[&str] = &[
    "Unknown", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U",
    "V", "W", "X", "Y", "Z", "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Space",
    "Return", "Escape", "Backspace", "Tab", "LeftShift", "RightShift", "LeftControl", "RightControl", "LeftAlt",
    "RightAlt", "Up", "Down", "Left", "Right", "Delete", "Insert", "Home", "End", "PageUp", "PageDown", "Minus",
    "Equals", "Comma", "Period", "Slash", "Semicolon", "Quote", "LeftBracket", "RightBracket", "BackSlash",
    "Backquote", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

pub const ENUMS: &[(&str, &[&str])] = &[
    ("Material", MATERIALS),
    ("PartType", &["Block", "Ball", "Cylinder", "Wedge", "Cone", "Capsule", "Torus"]),
    ("NormalId", &["Front", "Back", "Left", "Right", "Top", "Bottom"]),
    ("KeyCode", KEYS),
    ("UserInputType", &["Keyboard", "MouseButton1", "MouseButton2", "MouseButton3", "MouseMovement", "MouseWheel", "Text"]),
    ("EasingStyle", &["Linear", "Sine", "Quad", "Cubic", "Quart", "Quint", "Exponential", "Circular", "Back", "Bounce", "Elastic"]),
    ("EasingDirection", &["In", "Out", "InOut"]),
    ("PlaybackState", &["Begin", "Playing", "Paused", "Completed", "Cancelled"]),
    ("CameraType", &["Custom", "Scriptable", "Fixed", "Follow"]),
    ("Font", &["Montserrat", "MontserratBold", "MontserratBlack", "Inter", "InterSemiBold", "Fredoka", "Code"]),
    ("TextXAlignment", &["Left", "Center", "Right"]),
    ("TextYAlignment", &["Top", "Center", "Bottom"]),
    ("ScaleType", &["Stretch", "Fit", "Crop", "Tile"]),
    ("FillDirection", &["Vertical", "Horizontal"]),
    ("HorizontalAlignment", &["Left", "Center", "Right"]),
    ("VerticalAlignment", &["Top", "Center", "Bottom"]),
    ("SortOrder", &["LayoutOrder", "Name"]),
    ("DominantAxis", &["Width", "Height"]),
    ("Tonemap", &["ACES", "AgX", "Reinhard", "None"]),
    ("CollisionFidelity", &["Hull", "Box", "Precise"]),
    ("RaycastFilterType", &["Exclude", "Include"]),
    ("MouseBehavior", &["Default", "LockCenter"]),
    ("HumanoidState", &["Idle", "Running", "Jumping", "Falling", "Dead"]),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Str(Arc<str>),
    Vec3(Vec3),
    Vec2(Vec2),
    /// sRGB colour, each channel 0..1.
    Color(Vec3),
    UDim(UDim),
    UDim2(UDim2),
    Range(f32, f32),
    Enum(EnumVal),
    Ref(Option<Id>),
    CFrame(Box<CFrame>),
    NumSeq(Arc<Vec<(f32, f32)>>),
    ColorSeq(Arc<Vec<(f32, Vec3)>>),
}

/// The declared type of a property.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PType {
    Bool,
    Num,
    /// A number, or nil meaning "automatic".
    OptNum,
    Str,
    Vec3,
    Vec2,
    Color,
    UDim,
    UDim2,
    Range,
    Enum(u8),
    Ref,
    CFrame,
    NumSeq,
    ColorSeq,
}
impl PType {
    pub fn label(&self) -> String {
        match self {
            PType::Bool => "boolean".into(),
            PType::Num => "number".into(),
            PType::OptNum => "number or nil".into(),
            PType::Str => "string".into(),
            PType::Vec3 => "Vector3".into(),
            PType::Vec2 => "Vector2".into(),
            PType::Color => "Color3".into(),
            PType::UDim => "UDim".into(),
            PType::UDim2 => "UDim2".into(),
            PType::Range => "NumberRange".into(),
            PType::Enum(e) => format!("Enum.{}", ENUMS[*e as usize].0),
            PType::Ref => "Instance or nil".into(),
            PType::CFrame => "CFrame".into(),
            PType::NumSeq => "NumberSequence".into(),
            PType::ColorSeq => "ColorSequence".into(),
        }
    }
}

impl Value {
    pub fn as_vec3(&self) -> Option<Vec3> {
        match self {
            Value::Vec3(v) => Some(*v),
            _ => None,
        }
    }
    pub fn str(s: &str) -> Value {
        Value::Str(Arc::from(s))
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Nil => "nil",
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::Vec3(_) => "Vector3",
            Value::Vec2(_) => "Vector2",
            Value::Color(_) => "Color3",
            Value::UDim(_) => "UDim",
            Value::UDim2(_) => "UDim2",
            Value::Range(..) => "NumberRange",
            Value::Enum(_) => "EnumItem",
            Value::Ref(_) => "Instance",
            Value::CFrame(_) => "CFrame",
            Value::NumSeq(_) => "NumberSequence",
            Value::ColorSeq(_) => "ColorSequence",
        }
    }
    /// Converts to a property type, accepting the friendly shorthands (strings for enums,
    /// plain numbers for sequences and so on). Returns None when it cannot fit.
    pub fn coerce(self, ty: PType) -> Option<Value> {
        Some(match (ty, self) {
            (PType::Bool, v @ Value::Bool(_)) => v,
            (PType::Num, v @ Value::Num(_)) => v,
            (PType::OptNum, v @ (Value::Num(_) | Value::Nil)) => v,
            (PType::Str, v @ Value::Str(_)) => v,
            (PType::Str, Value::Num(n)) => Value::str(&fmt_num(n)),
            (PType::Vec3, v @ Value::Vec3(_)) => v,
            (PType::Vec2, v @ Value::Vec2(_)) => v,
            (PType::Color, v @ Value::Color(_)) => v,
            (PType::UDim, v @ Value::UDim(_)) => v,
            (PType::UDim, Value::Num(n)) => Value::UDim(UDim::new(0.0, n as f32)),
            (PType::UDim2, v @ Value::UDim2(_)) => v,
            (PType::Range, v @ Value::Range(..)) => v,
            (PType::Range, Value::Num(n)) => Value::Range(n as f32, n as f32),
            (PType::Enum(t), Value::Enum(e)) if e.ty == t => Value::Enum(e),
            (PType::Enum(t), Value::Str(s)) => Value::Enum(EnumVal::parse(t, &s)?),
            (PType::Ref, v @ Value::Ref(_)) => v,
            (PType::Ref, Value::Nil) => Value::Ref(None),
            (PType::CFrame, v @ Value::CFrame(_)) => v,
            (PType::NumSeq, v @ Value::NumSeq(_)) => v,
            (PType::NumSeq, Value::Num(n)) => Value::NumSeq(Arc::new(vec![(0.0, n as f32), (1.0, n as f32)])),
            (PType::ColorSeq, v @ Value::ColorSeq(_)) => v,
            (PType::ColorSeq, Value::Color(c)) => Value::ColorSeq(Arc::new(vec![(0.0, c), (1.0, c)])),
            _ => return None,
        })
    }
    pub fn lerp(&self, o: &Value, t: f32) -> Option<Value> {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Some(match (self, o) {
            (Value::Num(a), Value::Num(b)) => Value::Num(a + (b - a) * t as f64),
            (Value::Vec3(a), Value::Vec3(b)) => Value::Vec3(*a + (*b - *a) * t),
            (Value::Vec2(a), Value::Vec2(b)) => Value::Vec2(*a + (*b - *a) * t),
            (Value::Color(a), Value::Color(b)) => Value::Color(*a + (*b - *a) * t),
            (Value::UDim(a), Value::UDim(b)) => Value::UDim(UDim::new(l(a.scale, b.scale), l(a.offset, b.offset))),
            (Value::UDim2(a), Value::UDim2(b)) => Value::UDim2(UDim2::new(
                l(a.x.scale, b.x.scale),
                l(a.x.offset, b.x.offset),
                l(a.y.scale, b.y.scale),
                l(a.y.offset, b.y.offset),
            )),
            (Value::CFrame(a), Value::CFrame(b)) => Value::CFrame(Box::new(a.lerp(b, t))),
            (Value::Bool(_), Value::Bool(b)) => {
                if t >= 1.0 {
                    Value::Bool(*b)
                } else {
                    self.clone()
                }
            }
            _ => return None,
        })
    }
}

pub fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> Vec3 {
    Vec3::new(r as f32, g as f32, b as f32) / 255.0
}
pub fn hex(c: Vec3) -> String {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", u(c.x), u(c.y), u(c.z))
}
pub fn parse_hex(s: &str) -> Option<Vec3> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}
/// sRGB to linear, per channel.
pub fn to_linear(c: Vec3) -> Vec3 {
    let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    Vec3::new(f(c.x), f(c.y), f(c.z))
}
pub fn sample_num(s: &[(f32, f32)], t: f32) -> f32 {
    sample(s, t, |a, b, k| a + (b - a) * k).unwrap_or(0.0)
}
pub fn sample_color(s: &[(f32, Vec3)], t: f32) -> Vec3 {
    sample(s, t, |a, b, k| a.lerp(b, k)).unwrap_or(Vec3::ONE)
}
fn sample<T: Copy>(s: &[(f32, T)], t: f32, l: impl Fn(T, T, f32) -> T) -> Option<T> {
    let first = s.first()?;
    if t <= first.0 {
        return Some(first.1);
    }
    for w in s.windows(2) {
        if t <= w[1].0 {
            return Some(l(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0).max(1e-6)));
        }
    }
    s.last().map(|x| x.1)
}
