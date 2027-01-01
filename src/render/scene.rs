//! Collects what the active scene wants drawn and culls it for each view.
use super::gpu::{Assets, Gpu};
use crate::dom::{Dom, Id, Instance};
use crate::particles::{face_normal, Particles};
use crate::project::Files;
use crate::schema::{class, material_defaults, P};
use crate::types::*;
use glam::{Mat4, Quat, Vec3, Vec4};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Inst {
    pub rows: [Vec4; 3],
    pub color: Vec4,
    pub mat: Vec4,
    pub size: Vec4,
    pub extra: Vec4,
}
#[derive(Clone, Copy)]
pub struct Item {
    pub mesh: u32,
    pub sub: u32,
    pub set: u32,
    pub inst: u32,
    pub center: Vec3,
    pub radius: f32,
    pub cast: bool,
    /// Colour texture has holes.
    pub cut: bool,
    pub decal: bool,
    pub order: f32,
}
impl Item {
    fn key(&self) -> (bool, u32, u32, u32) {
        (self.cut, self.set, self.mesh, self.sub)
    }
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightGpu {
    pub pos: Vec4,
    pub color: Vec4,
    pub dir: Vec4,
    pub extra: Vec4,
}
pub struct Lamp {
    pub id: Id,
    pub gpu: LightGpu,
    pub shadows: bool,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sprite {
    pos: Vec4,
    color: Vec4,
    misc: Vec4,
}
#[derive(Default)]
pub struct Scene {
    pub insts: Vec<Inst>,
    pub opaque: Vec<Item>,
    pub decals: Vec<Item>,
    pub blend: Vec<Item>,
    pub lamps: Vec<Lamp>,
    pub sprites: Vec<Sprite>,
    /// Texture and count for consecutive sprites.
    pub sprite_runs: Vec<(u32, u32)>,
}

fn rows(cf: &CFrame, size: Vec3) -> [Vec4; 3] {
    let m = (cf.mat4() * Mat4::from_scale(size)).transpose();
    [m.x_axis, m.y_axis, m.z_axis]
}
pub const SHAPES: [&str; 7] = ["Block", "Ball", "Cylinder", "Wedge", "Cone", "Capsule", "Torus"];
/// Each shape exists in three levels of detail, picked by how large it looks.
pub const DETAIL: [f32; 3] = [1.0, 1.7, 0.35];

pub fn gather(g: &Gpu, a: &mut Assets, files: &Files, dom: &Dom, scene: Id, eye: Vec3, hide: Option<Id>, parts: Option<&Particles>) -> Scene {
    let mut s = Scene::default();
    let mut todo = vec![scene];
    while let Some(id) = todo.pop() {
        if Some(id) == hide {
            continue;
        }
        let Some(i) = dom.get(id) else { continue };
        todo.extend(i.children.iter().rev());
        match i.class.name {
            "Part" | "MeshPart" | "SpawnLocation" => part(g, a, files, dom, i, eye, &mut s),
            "PointLight" | "SpotLight" => lamp(dom, id, i, &mut s),
            "ParticleEmitter" => {
                if let Some(e) = parts.and_then(|p| p.emitters.get(&id)) {
                    sprites(g, a, files, i, e, eye, &mut s);
                }
            }
            _ => {}
        }
    }
    s.opaque.sort_by_key(|i| i.key());
    s.decals.sort_by(|a, b| a.order.total_cmp(&b.order));
    s.blend.sort_by(|a, b| b.order.total_cmp(&a.order));
    s
}

fn part(g: &Gpu, a: &mut Assets, files: &Files, dom: &Dom, i: &Instance, eye: Vec3, s: &mut Scene) {
    let alpha = (1.0 - i.num(P::Transparency)).clamp(0.0, 1.0);
    if alpha <= 0.0 && i.children.is_empty() {
        return;
    }
    let size = i.vec3(P::Size);
    let cf = i.cframe();
    let radius = size.length() * 0.5;
    let (mesh, block) = match i.class.name {
        "Part" => {
            let k = SHAPES.iter().position(|n| *n == i.en(P::Shape)).unwrap_or(0) as u32;
            let seen = radius / (cf.pos - eye).length().max(0.01);
            let lod = if seen > 0.3 { 1 } else if seen < 0.03 { 2 } else { 0 };
            (if k == 0 { 0 } else { k + lod * SHAPES.len() as u32 }, k == 0)
        }
        "MeshPart" => (a.mesh(g, files, &i.str(P::MeshId)), false),
        _ => (0, true),
    };
    let mat = i.en(P::Material);
    let layer = MATERIALS.iter().position(|m| *m == mat).unwrap_or(0) as f32;
    let (dr, dm) = material_defaults(mat);
    let color = to_linear(i.vec3(P::Color));
    let glow = i.num(P::Emissive) + if mat == "Neon" { 2.2 } else { 0.0 };
    let see_through = matches!(mat, "Glass" | "Water") || alpha < 0.999;
    let alpha = match mat {
        "Glass" => alpha * 0.28,
        "Water" => alpha * 0.82,
        _ => alpha,
    };
    let r = rows(&cf, size);
    let dist = (cf.pos - eye).length();
    // Large transparent things like water are judged by their nearest point, so objects in them sort right.
    let order = {
        let l = cf.inverse().point(eye);
        let near = cf.point(l.clamp(-size * 0.5, size * 0.5));
        ((near - eye).length() * 0.5 + dist * 0.5).max(0.01)
    };
    let sa = i.children.iter().filter_map(|c| dom.get(*c)).find(|c| c.class.name == "SurfaceAppearance");
    let (mut over, mut tile) = (None, glam::Vec2::ZERO);
    if let Some(sa) = sa {
        let m = [P::ColorMap, P::NormalMap, P::RoughnessMap, P::MetalnessMap, P::EmissiveMap].map(|p| sa.str(p));
        over = Some(a.surface_set(g, files, [&m[0], &m[1], &m[2], &m[3], &m[4]]));
        tile = sa.vec2(P::StudsPerTile);
    } else if let Some(t) = i.try_get(P::TextureId).and(Some(i.str(P::TextureId))).filter(|t| !t.is_empty()) {
        let t = a.image(g, files, &t, true);
        over = Some(a.color_set(g, t));
    }
    if alpha > 0.0 {
        for sub in 0..a.meshes[mesh as usize].subs.len() {
            let ms = &a.meshes[mesh as usize].subs[sub];
            let set = over.unwrap_or(ms.set);
            let textured = over.is_some() || ms.textured;
            let rough = i.opt_num(P::Roughness).or(ms.roughness).unwrap_or(if textured { 1.0f32.min(dr + 0.3) } else { dr });
            let metal = i.opt_num(P::Metallic).or(ms.metallic).unwrap_or(dm);
            let inst = s.insts.len() as u32;
            s.insts.push(Inst {
                rows: r,
                color: color.extend(alpha),
                mat: Vec4::new(rough, metal, glow, layer),
                size: size.extend(if block { 1.0 } else { 0.0 }),
                extra: Vec4::new(tile.x, tile.y, if textured { 1.0 } else { 0.0 }, 0.0),
            });
            let item = Item {
                mesh,
                sub: sub as u32,
                set,
                inst,
                center: cf.pos,
                radius,
                cast: i.bool(P::CastShadow) && mat != "Glass" && mat != "Water" && alpha > 0.5,
                cut: textured && a.sets[set as usize].alpha,
                decal: false,
                order,
            };
            if see_through { s.blend.push(item) } else { s.opaque.push(item) }
        }
    }
    for c in &i.children {
        let Some(d) = dom.get(*c).filter(|d| d.is_a("Decal")) else { continue };
        let da = 1.0 - d.num(P::Transparency);
        if da <= 0.0 {
            continue;
        }
        let t = a.image(g, files, &d.str(P::Image), true);
        let set = a.color_set(g, t);
        let face = ["Front", "Back", "Left", "Right", "Top", "Bottom"].iter().position(|f| *f == d.en(P::Face)).unwrap_or(0);
        let tile = if d.class.name == "Texture" { d.vec2(P::StudsPerTile).max(glam::Vec2::splat(0.01)) } else { glam::Vec2::ZERO };
        for sub in 0..a.meshes[mesh as usize].subs.len() {
            let inst = s.insts.len() as u32;
            s.insts.push(Inst {
                rows: r,
                color: to_linear(d.vec3(P::Color)).extend(da),
                mat: Vec4::new(i.opt_num(P::Roughness).unwrap_or(dr.max(0.35)), 0.0, d.num(P::Emissive), 0.0),
                size: size.extend(0.0),
                extra: Vec4::new(tile.x, tile.y, 2.0, face as f32),
            });
            let z = d.num(P::ZIndex);
            let item = Item {
                mesh,
                sub: sub as u32,
                set,
                inst,
                center: cf.pos,
                radius,
                cast: false,
                cut: false,
                decal: true,
                order: if see_through { order - 0.001 * (z + 1.0) } else { z },
            };
            if see_through { s.blend.push(item) } else { s.decals.push(item) }
        }
    }
}

fn lamp(dom: &Dom, id: Id, i: &Instance, s: &mut Scene) {
    if !i.bool(P::Enabled) || i.num(P::Brightness) <= 0.0 || i.num(P::Range) <= 0.01 {
        return;
    }
    let Some(p) = i.parent else { return };
    let Some(cf) = dom.world_cframe(p) else { return };
    let c = to_linear(i.vec3(P::Color)) * i.num(P::Brightness);
    let spot = i.class.name == "SpotLight";
    let (mut dir, mut cos) = (Vec3::NEG_Y, 0.0);
    if spot {
        dir = cf.rot * face_normal(i.en(P::Face));
        cos = (i.num(P::Angle).clamp(1.0, 170.0) * 0.5).to_radians().cos();
    }
    s.lamps.push(Lamp {
        id,
        gpu: LightGpu {
            pos: cf.pos.extend(i.num(P::Range)),
            color: c.extend(if spot { 1.0 } else { 0.0 }),
            dir: dir.extend(cos),
            extra: Vec4::new(cos + (1.0 - cos) * 0.35, -1.0, 0.0, 0.0),
        },
        shadows: i.bool(P::Shadows),
    });
}

fn sprites(g: &Gpu, a: &mut Assets, files: &Files, i: &Instance, e: &crate::particles::Emitter, eye: Vec3, s: &mut Scene) {
    if e.list.is_empty() {
        return;
    }
    let path = i.str(P::Image);
    let tex = a.image(g, files, if path.is_empty() { "threelua://dot" } else { &path }, true);
    let set = a.color_set(g, tex);
    let (Value::NumSeq(size), Value::NumSeq(tr), Value::ColorSeq(col)) =
        (i.get(P::ParticleSize), i.get(P::ParticleTransparency), i.get(P::ParticleColor))
    else {
        return;
    };
    let (bright, emit) = (i.num(P::Brightness), i.num(P::LightEmission).clamp(0.0, 1.0));
    let first = s.sprites.len();
    for p in &e.list {
        let t = (p.age / p.life).clamp(0.0, 1.0);
        let al = 1.0 - sample_num(tr, t);
        let sz = sample_num(size, t);
        if al > 0.003 && sz > 0.0 {
            s.sprites.push(Sprite {
                pos: p.pos.extend(sz),
                color: (to_linear(sample_color(col, t)) * bright).extend(al),
                misc: Vec4::new(p.rot.to_radians(), emit, 0.0, 0.0),
            });
        }
    }
    if emit < 0.99 {
        s.sprites[first..].sort_by(|a, b| {
            let d = |s: &Sprite| (s.pos.truncate() - eye).length_squared();
            d(b).total_cmp(&d(a))
        });
    }
    let n = (s.sprites.len() - first) as u32;
    if n > 0 {
        s.sprite_runs.push((set, n));
    }
}

/// Planes pointing inwards; spheres fully behind one are skipped.
pub struct Cull(Vec<Vec4>);
impl Cull {
    /// Works for both the reverse-Z camera and the shadow projections.
    pub fn new(m: &Mat4, near: bool) -> Self {
        let r = [m.row(0), m.row(1), m.row(2), m.row(3)];
        let mut p = vec![r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1]];
        if near {
            p.push(r[3] - r[2]);
        }
        Cull(p.into_iter().map(|p| p / p.truncate().length().max(1e-9)).collect())
    }
    pub fn sees(&self, c: Vec3, r: f32) -> bool {
        self.0.iter().all(|p| p.truncate().dot(c) + p.w > -r)
    }
}

/// Consecutive instances drawn with one call.
#[derive(Clone, Copy, Debug)]
pub struct Batch {
    pub mesh: u32,
    pub sub: u32,
    pub set: u32,
    pub cut: bool,
    pub decal: bool,
    pub first: u32,
    pub count: u32,
}
/// Appends visible items to the index list, merging neighbours that share everything.
pub fn batch(items: &[Item], list: &mut Vec<u32>, keep: impl Fn(&Item) -> bool) -> Vec<Batch> {
    let mut out: Vec<Batch> = vec![];
    for i in items.iter().filter(|i| keep(i)) {
        match out.last_mut() {
            Some(b) if (b.mesh, b.sub, b.set, b.cut, b.decal) == (i.mesh, i.sub, i.set, i.cut, i.decal) => b.count += 1,
            _ => out.push(Batch {
                mesh: i.mesh,
                sub: i.sub,
                set: i.set,
                cut: i.cut,
                decal: i.decal,
                first: list.len() as u32,
                count: 1,
            }),
        }
        list.push(i.inst);
    }
    out
}

/// Sun, moon and the light they give, from Lighting.
pub struct Sun {
    pub sun: Vec3,
    pub moon: Vec3,
    pub day: f32,
    pub light_dir: Vec3,
    pub light: Vec3,
}
pub fn sun(l: &Instance) -> Sun {
    let a = (l.num(P::ClockTime).rem_euclid(24.0) - 6.0) / 12.0 * std::f32::consts::PI;
    let tilt = 66f32.to_radians();
    let path = |a: f32| Quat::from_rotation_y(-l.num(P::SunAngle).to_radians()) * Vec3::new(a.cos(), a.sin() * tilt.sin(), a.sin() * tilt.cos());
    let sun = path(a).normalize();
    let moon = (path(a + std::f32::consts::PI) * Vec3::new(1.0, 0.72, 1.0)).normalize();
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let day = smooth(-0.10, 0.07, sun.y);
    let tint = to_linear(l.vec3(P::Color)) * l.num(P::Brightness) / 3.0;
    // Low sun travels through more air and turns orange.
    let e = sun.y.max(0.0);
    let air = 1.0 / (e + 0.15 * (e.asin().to_degrees() + 3.885).powf(-1.253));
    let trans = Vec3::new((-0.055 * air).exp(), (-0.115 * air).exp(), (-0.25 * air).exp());
    let (light_dir, light) = if sun.y > -0.01 {
        (Vec3::new(sun.x, sun.y.max(0.035), sun.z).normalize(), trans * 4.3 * smooth(-0.01, 0.06, sun.y))
    } else {
        (Vec3::new(moon.x, moon.y.max(0.035), moon.z).normalize(), Vec3::new(0.52, 0.68, 1.0) * 0.62 * smooth(0.01, 0.12, moon.y))
    };
    Sun { sun, moon, day, light_dir, light: light * tint }
}

/// A Lighting or Sky object with default values, for scenes without one.
pub fn default_of(dom: &mut Dom, name: &'static str) -> Id {
    debug_assert!(class(name).is_some());
    dom.create(name)
}
