//! CPU particle simulation.
use crate::dom::{Dom, Id};
use crate::schema::P;
use glam::{Quat, Vec3};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub struct Particle {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub life: f32,
    pub rot: f32,
    pub spin: f32,
}
#[derive(Default)]
pub struct Emitter {
    pub list: Vec<Particle>,
    debt: f32,
    pub burst: u32,
    last: Option<Vec3>,
}
pub struct Particles {
    pub emitters: HashMap<Id, Emitter>,
    seed: u32,
}
const MAX_PER_EMITTER: usize = 4000;

impl Default for Particles {
    fn default() -> Self {
        Particles { emitters: HashMap::new(), seed: 0x9E3779B9 }
    }
}
pub fn face_normal(f: &str) -> Vec3 {
    match f {
        "Front" => Vec3::NEG_Z,
        "Back" => Vec3::Z,
        "Left" => Vec3::NEG_X,
        "Right" => Vec3::X,
        "Bottom" => Vec3::NEG_Y,
        _ => Vec3::Y,
    }
}
impl Particles {
    fn rnd(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }
    /// Simulates every emitter found in the scene.
    pub fn step(&mut self, dom: &Dom, scene: Id, dt: f32) {
        let mut found: Vec<Id> = vec![];
        dom.walk(scene, &mut |id, i| {
            if i.is_a("ParticleEmitter") {
                found.push(id);
            }
        });
        self.emitters.retain(|k, _| found.contains(k));
        for id in found {
            let i = dom.get(id).unwrap();
            let mut em = self.emitters.remove(&id).unwrap_or_default();
            let parent = i.parent.and_then(|p| dom.get(p).map(|pi| (p, pi)));
            let Some((pid, pi)) = parent else { continue };
            let Some(cf) = dom.world_cframe(pid) else { continue };
            let size = if pi.is_a("BasePart") { pi.vec3(P::Size) } else { Vec3::ZERO };
            let acc = i.vec3(P::Acceleration);
            let drag = (-i.num(P::Drag).max(0.0) * dt).exp();
            let shift = if i.bool(P::LockedToPart) { em.last.map(|l| cf.pos - l).unwrap_or(Vec3::ZERO) } else { Vec3::ZERO };
            em.last = Some(cf.pos);
            em.list.retain_mut(|p| {
                p.age += dt;
                p.vel = (p.vel + acc * dt) * drag;
                p.pos += p.vel * dt + shift;
                p.rot += p.spin * dt;
                p.age < p.life
            });
            if i.bool(P::Enabled) {
                em.debt += i.num(P::Rate).clamp(0.0, 20000.0) * dt;
            }
            let n = em.debt.floor();
            em.debt -= n;
            let n = (n as usize + em.burst as usize).min(MAX_PER_EMITTER - em.list.len().min(MAX_PER_EMITTER));
            em.burst = 0;
            let (l0, l1) = i.range(P::Lifetime);
            let (s0, s1) = i.range(P::Speed);
            let (r0, r1) = i.range(P::RotSpeed);
            let dir = face_normal(i.en(P::EmissionDirection));
            let spread = i.num(P::SpreadAngle).to_radians();
            for _ in 0..n {
                let life = l0 + (l1 - l0) * self.rnd();
                if life <= 0.0 {
                    continue;
                }
                // Uniform over the cone, not bunched at its centre.
                let cos = 1.0 - self.rnd() * (1.0 - spread.min(std::f32::consts::PI).cos());
                let phi = self.rnd() * std::f32::consts::TAU;
                let sin = (1.0 - cos * cos).max(0.0).sqrt();
                let d = Quat::from_rotation_arc(Vec3::Y, dir) * Vec3::new(sin * phi.cos(), cos, sin * phi.sin());
                let j = Vec3::new(self.rnd(), self.rnd(), self.rnd()) - 0.5;
                // Start on the emitting face, spread across it.
                let start = j * size * (Vec3::ONE - dir.abs()) + dir * size * 0.5;
                let speed = s0 + (s1 - s0) * self.rnd();
                em.list.push(Particle {
                    pos: cf.point(start),
                    vel: cf.rot * d * speed,
                    age: self.rnd() * dt,
                    life,
                    rot: self.rnd() * if r0 == 0.0 && r1 == 0.0 { 0.0 } else { 360.0 },
                    spin: r0 + (r1 - r0) * self.rnd(),
                });
            }
            self.emitters.insert(id, em);
        }
    }
}
