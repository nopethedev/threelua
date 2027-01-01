//! Bridges the instance tree and the Rapier physics engine.
use crate::dom::{Dom, Id, Instance};
use crate::mesh;
use crate::project::Files;
use crate::schema::P;
use crate::types::*;
use glam::{Quat, Vec3};
use rapier3d::na;
use rapier3d::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

fn iso(c: &CFrame) -> Isometry<Real> {
    let r = c.rot;
    Isometry::from_parts(
        na::Translation3::new(c.pos.x, c.pos.y, c.pos.z),
        na::UnitQuaternion::from_quaternion(na::Quaternion::new(r.w, r.x, r.y, r.z)),
    )
}
fn cf(i: &Isometry<Real>) -> CFrame {
    let r = i.rotation;
    CFrame::new(v(&i.translation.vector), Quat::from_xyzw(r.i, r.j, r.k, r.w))
}
fn v(a: &Vector<Real>) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}
fn nv(a: Vec3) -> Vector<Real> {
    vector![a.x, a.y, a.z]
}

#[derive(Default)]
struct Events(Mutex<Vec<CollisionEvent>>);
impl EventHandler for Events {
    fn handle_collision_event(&self, _: &RigidBodySet, _: &ColliderSet, e: CollisionEvent, _: Option<&ContactPair>) {
        self.0.lock().unwrap().push(e);
    }
    fn handle_contact_force_event(&self, _: Real, _: &RigidBodySet, _: &ColliderSet, _: &ContactPair, _: Real) {}
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub id: Id,
    pub pos: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

pub struct Physics {
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad: BroadPhaseBvh,
    narrow: NarrowPhase,
    pub bodies: RigidBodySet,
    pub colliders: ColliderSet,
    joints: ImpulseJointSet,
    multi: MultibodyJointSet,
    ccd: CCDSolver,
    map: HashMap<Id, (RigidBodyHandle, ColliderHandle)>,
    joint_map: HashMap<Id, ImpulseJointHandle>,
    files: Files,
    hulls: HashMap<String, Option<std::rc::Rc<mesh::MeshData>>>,
    /// Problems worth telling the user about, drained by the engine.
    pub warnings: Vec<String>,
}

/// Parts that nothing can bump, touch or hit do not need a body at all.
fn needs_body(i: &Instance) -> bool {
    !i.bool(P::Anchored) || i.bool(P::CanCollide) || i.bool(P::CanTouch) || i.bool(P::CanQuery)
}
pub fn is_character_root(dom: &Dom, id: Id) -> bool {
    dom.get(id).is_some_and(|i| &*i.name == "HumanoidRootPart")
        && dom.get(id).and_then(|i| i.parent).and_then(|p| dom.find_class(p, "Humanoid")).is_some()
}

impl Physics {
    pub fn new(files: Files) -> Self {
        Physics {
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad: BroadPhaseBvh::new(),
            narrow: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            joints: ImpulseJointSet::new(),
            multi: MultibodyJointSet::new(),
            ccd: CCDSolver::new(),
            map: HashMap::new(),
            joint_map: HashMap::new(),
            files,
            hulls: HashMap::new(),
            warnings: vec![],
        }
    }

    fn mesh(&mut self, path: &str) -> Option<std::rc::Rc<mesh::MeshData>> {
        if let Some(m) = self.hulls.get(path) {
            return m.clone();
        }
        let m = match mesh::load(&self.files, path) {
            Ok(m) => Some(std::rc::Rc::new(m)),
            Err(e) => {
                if !path.is_empty() {
                    self.warnings.push(format!("mesh {path}: {e:#}"));
                }
                None
            }
        };
        self.hulls.insert(path.into(), m.clone());
        m
    }

    fn shape(&mut self, i: &Instance) -> SharedShape {
        let s = i.vec3(P::Size).max(Vec3::splat(0.02));
        let h = s * 0.5;
        let pts = |m: &mesh::MeshData| -> Vec<Point<Real>> {
            m.verts.iter().map(|v| point![v.pos[0] * s.x, v.pos[1] * s.y, v.pos[2] * s.z]).collect()
        };
        let boxed = || SharedShape::cuboid(h.x, h.y, h.z);
        let hull = |m: &mesh::MeshData| SharedShape::convex_hull(&pts(m)).unwrap_or_else(boxed);
        let tri = |m: &mesh::MeshData| {
            SharedShape::trimesh(pts(m), m.indices.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
                .unwrap_or_else(|_| hull(m))
        };
        if i.is_a("MeshPart") {
            let Some(m) = self.mesh(&i.str(P::MeshId)) else { return boxed() };
            return match i.en(P::CollisionFidelity) {
                "Box" => boxed(),
                "Precise" if i.bool(P::Anchored) => tri(&m),
                _ => hull(&m),
            };
        }
        let round = (s.x - s.z).abs() < 1e-3;
        match i.en(P::Shape) {
            "Ball" if round && (s.x - s.y).abs() < 1e-3 => SharedShape::ball(h.x),
            "Cylinder" if round => SharedShape::cylinder(h.y, h.x),
            "Cone" if round => SharedShape::cone(h.y, h.x),
            "Capsule" if s.y > s.x.min(s.z) => {
                let r = h.x.min(h.z);
                SharedShape::capsule_y(h.y - r, r)
            }
            "Torus" if i.bool(P::Anchored) => tri(&mesh::primitive("Torus")),
            "Block" | "" => boxed(),
            o => hull(&mesh::primitive(o)),
        }
    }

    pub fn add_part(&mut self, dom: &Dom, id: Id) {
        self.remove_part(id);
        let Some(i) = dom.get(id) else { return };
        if !needs_body(i) {
            return;
        }
        let anchored = i.bool(P::Anchored);
        let character = is_character_root(dom, id);
        let mut b = if anchored { RigidBodyBuilder::fixed() } else { RigidBodyBuilder::dynamic() }.pose(iso(&i.cframe()));
        if !anchored {
            b = b.linvel(nv(i.vec3(P::Velocity))).angvel(nv(i.vec3(P::AngularVelocity)));
            // Small quick things would otherwise tunnel through thin walls.
            b = b.ccd_enabled(i.vec3(P::Size).min_element() < 2.0);
        }
        if character {
            b = b.lock_rotations().can_sleep(false);
        }
        let body = self.bodies.insert(b);
        let c = self.collider(i, id, character);
        let c = self.colliders.insert_with_parent(c, body, &mut self.bodies);
        self.map.insert(id, (body, c));
    }

    fn collider(&mut self, i: &Instance, id: Id, character: bool) -> ColliderBuilder {
        let shape = if character {
            // Narrower than the visual body so doors and gaps feel fair.
            let s = i.vec3(P::Size);
            let r = s.x.min(s.z) * 0.5;
            SharedShape::capsule_y((s.y * 0.5 - r).max(0.01), r)
        } else {
            self.shape(i)
        };
        let mut c = ColliderBuilder::new(shape)
            .density(i.num(P::Density).max(0.001))
            .friction(i.num(P::Friction).max(0.0))
            .restitution(i.num(P::Elasticity).clamp(0.0, 1.0))
            .sensor(!i.bool(P::CanCollide))
            .active_collision_types(ActiveCollisionTypes::default() | ActiveCollisionTypes::KINEMATIC_FIXED)
            .active_events(if i.bool(P::CanTouch) { ActiveEvents::COLLISION_EVENTS } else { ActiveEvents::empty() })
            .user_data(id.to_u64() as u128 | ((i.bool(P::CanQuery) as u128) << 64) | ((i.bool(P::CanTouch) as u128) << 65));
        if character {
            c = c.friction(0.0).friction_combine_rule(CoefficientCombineRule::Min).restitution(0.0);
        }
        c
    }

    pub fn remove_part(&mut self, id: Id) {
        if let Some((b, _)) = self.map.remove(&id) {
            self.bodies.remove(b, &mut self.islands, &mut self.colliders, &mut self.joints, &mut self.multi, true);
        }
    }
    pub fn has(&self, id: Id) -> bool {
        self.map.contains_key(&id)
    }

    /// Reacts to a property written by a script, tween or the editor.
    pub fn prop_changed(&mut self, dom: &Dom, id: Id, p: P, dt: f32) {
        let Some(i) = dom.get(id) else { return };
        if i.is_a("Constraint") {
            self.add_joint(dom, id);
            return;
        }
        if !i.is_a("BasePart") {
            return;
        }
        let handles = self.map.get(&id).copied();
        match p {
            P::Anchored | P::CanCollide | P::CanTouch | P::CanQuery | P::Size | P::Shape | P::MeshId
            | P::CollisionFidelity | P::Density | P::Friction | P::Elasticity => {
                let joints: Vec<Id> = self
                    .joint_map
                    .keys()
                    .copied()
                    .filter(|j| dom.get(*j).is_some_and(|j| j.rf(P::Part0) == Some(id) || j.rf(P::Part1) == Some(id)))
                    .collect();
                if let (Some((b, c)), true) = (handles, p != P::Anchored && needs_body(i)) {
                    // Keep the body (and its momentum); swap only the collider.
                    let character = is_character_root(dom, id);
                    let new = self.collider(i, id, character);
                    self.colliders.remove(c, &mut self.islands, &mut self.bodies, true);
                    let c = self.colliders.insert_with_parent(new, b, &mut self.bodies);
                    self.map.insert(id, (b, c));
                } else {
                    self.add_part(dom, id);
                    for j in joints {
                        self.add_joint(dom, j);
                    }
                }
            }
            P::Position | P::Rotation => {
                let Some(b) = handles.and_then(|h| self.bodies.get_mut(h.0)) else { return };
                let target = i.cframe();
                let cur = cf(b.position());
                if i.bool(P::Anchored) {
                    let step = (target.pos - cur.pos).length();
                    if step > 6.0 || dt <= 0.0 {
                        b.set_position(iso(&target), true);
                    } else {
                        // Moving anchored parts push and carry things.
                        b.set_body_type(RigidBodyType::KinematicPositionBased, true);
                        b.set_next_kinematic_position(iso(&target));
                    }
                } else {
                    b.set_position(iso(&target), true);
                }
            }
            P::Velocity => {
                if let Some(b) = handles.and_then(|h| self.bodies.get_mut(h.0)) {
                    b.set_linvel(nv(i.vec3(p)), true);
                }
            }
            P::AngularVelocity => {
                if let Some(b) = handles.and_then(|h| self.bodies.get_mut(h.0)) {
                    b.set_angvel(nv(i.vec3(p)), true);
                }
            }
            _ => {}
        }
    }

    pub fn remove_joint(&mut self, id: Id) {
        if let Some(h) = self.joint_map.remove(&id) {
            self.joints.remove(h, true);
        }
    }
    pub fn add_joint(&mut self, dom: &Dom, id: Id) {
        self.remove_joint(id);
        let Some(i) = dom.get(id) else { return };
        if !i.bool(P::Enabled) {
            return;
        }
        // A missing Part0 means the part the constraint lives in.
        let p0 = i.rf(P::Part0).or(i.parent.filter(|p| dom.get(*p).is_some_and(|p| p.is_a("BasePart"))));
        let (Some(a), Some(b)) = (p0, i.rf(P::Part1)) else { return };
        let (Some(ha), Some(hb)) = (self.map.get(&a), self.map.get(&b)) else { return };
        if a == b {
            return;
        }
        let (ha, hb) = (ha.0, hb.0);
        let rel = self.bodies[ha].position().inverse() * self.bodies[hb].position();
        let joint: GenericJoint = match i.class.name {
            "WeldConstraint" => {
                FixedJointBuilder::new().local_frame1(rel).local_frame2(Isometry::identity()).contacts_enabled(false).build().into()
            }
            "HingeConstraint" => {
                let axis = na::Unit::try_new(nv(i.vec3(P::Axis)), 1e-4).unwrap_or(Vector::y_axis());
                let pivot = i.vec3(P::Position);
                let p1 = point![pivot.x, pivot.y, pivot.z];
                let axis2 = rel.rotation.inverse() * axis;
                let mut j = GenericJointBuilder::new(JointAxesMask::LOCKED_REVOLUTE_AXES)
                    .local_axis1(axis)
                    .local_axis2(axis2)
                    .local_anchor1(p1)
                    .local_anchor2(rel.inverse() * p1)
                    .contacts_enabled(false);
                if i.bool(P::LimitsEnabled) {
                    let (lo, hi) = (i.num(P::LowerAngle).to_radians(), i.num(P::UpperAngle).to_radians());
                    j = j.limits(JointAxis::AngX, [lo.min(hi), hi.max(lo)]);
                }
                if i.bool(P::MotorEnabled) {
                    j = j
                        .motor_velocity(JointAxis::AngX, i.num(P::MotorSpeed), 1.0e4)
                        .motor_max_force(JointAxis::AngX, i.num(P::MotorMaxTorque).max(0.0));
                }
                j.build()
            }
            "RopeConstraint" => RopeJointBuilder::new(i.num(P::Length).max(0.01)).build().into(),
            "SpringConstraint" => {
                SpringJointBuilder::new(i.num(P::Length), i.num(P::Stiffness), i.num(P::Damping)).build().into()
            }
            _ => return,
        };
        let h = self.joints.insert(ha, hb, joint, true);
        self.joint_map.insert(id, h);
    }

    /// Advances the world and writes results back. Returns (a, b, began) touch events.
    pub fn step(&mut self, dom: &mut Dom, gravity: f32, dt: f32) -> Vec<(Id, Id, bool)> {
        let n = (dt / (1.0 / 60.0)).ceil().clamp(1.0, 8.0) as u32;
        let params = IntegrationParameters {
            dt: dt / n as f32,
            // Studs are roughly 0.3 m, and a character is five of them tall.
            length_unit: 3.0,
            num_solver_iterations: 6,
            ..Default::default()
        };
        let events = Events::default();
        for _ in 0..n {
            self.pipeline.step(
                &vector![0.0, -gravity, 0.0],
                &params,
                &mut self.islands,
                &mut self.broad,
                &mut self.narrow,
                &mut self.bodies,
                &mut self.colliders,
                &mut self.joints,
                &mut self.multi,
                &mut self.ccd,
                &(),
                &events,
            );
        }
        for h in self.islands.active_bodies() {
            let Some(b) = self.bodies.get(*h) else { continue };
            if !b.is_dynamic() {
                continue;
            }
            let Some(id) = b.colliders().first().and_then(|c| self.colliders.get(*c)).map(|c| Id::from_u64(c.user_data as u64))
            else {
                continue;
            };
            let c = cf(b.position());
            if !c.pos.is_finite() {
                continue;
            }
            let _ = dom.set_silent(id, P::Position, Value::Vec3(c.pos));
            if !b.is_rotation_locked()[0] {
                let _ = dom.set_silent(id, P::Rotation, Value::Vec3(quat_to_euler(c.rot)));
            }
            let _ = dom.set_silent(id, P::Velocity, Value::Vec3(v(b.linvel())));
            let _ = dom.set_silent(id, P::AngularVelocity, Value::Vec3(v(b.angvel())));
        }
        let mut out = vec![];
        for e in events.0.into_inner().unwrap() {
            let (Some(a), Some(b)) = (self.colliders.get(e.collider1()), self.colliders.get(e.collider2())) else { continue };
            // Both sides must allow touching.
            if (a.user_data >> 65) & 1 == 1 && (b.user_data >> 65) & 1 == 1 {
                out.push((Id::from_u64(a.user_data as u64), Id::from_u64(b.user_data as u64), e.started()));
            }
        }
        out
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32, skip: &dyn Fn(Id) -> bool, sensors: bool) -> Option<Hit> {
        let d = dir.try_normalize()?;
        let pred = |_: ColliderHandle, c: &Collider| (c.user_data >> 64) & 1 == 1 && !skip(Id::from_u64(c.user_data as u64));
        let mut f = QueryFilter::default().predicate(&pred);
        if !sensors {
            f = f.exclude_sensors();
        }
        let q = self.broad.as_query_pipeline(self.narrow.query_dispatcher(), &self.bodies, &self.colliders, f);
        let ray = Ray::new(point![origin.x, origin.y, origin.z], nv(d));
        let (h, r) = q.cast_ray_and_get_normal(&ray, max, true)?;
        Some(Hit {
            id: Id::from_u64(self.colliders[h].user_data as u64),
            pos: origin + d * r.time_of_impact,
            normal: v(&r.normal),
            distance: r.time_of_impact,
        })
    }
    /// Parts whose colliders overlap a box.
    pub fn parts_in_box(&self, c: &CFrame, size: Vec3) -> Vec<Id> {
        let pred = |_: ColliderHandle, c: &Collider| (c.user_data >> 64) & 1 == 1;
        let f = QueryFilter::default().predicate(&pred);
        let q = self.broad.as_query_pipeline(self.narrow.query_dispatcher(), &self.bodies, &self.colliders, f);
        let h = size.abs().max(Vec3::splat(0.01)) * 0.5;
        let s = SharedShape::cuboid(h.x, h.y, h.z);
        let set: HashSet<Id> =
            q.intersect_shape(iso(c), &*s.0).map(|(_, c)| Id::from_u64(c.user_data as u64)).collect();
        let mut v: Vec<Id> = set.into_iter().collect();
        v.sort();
        v
    }
    /// Lets raycasts see parts that were added or moved since the last step.
    pub fn refresh_queries(&mut self) {
        let params = IntegrationParameters { dt: 0.0, ..Default::default() };
        self.pipeline.step(
            &vector![0.0, 0.0, 0.0],
            &params,
            &mut self.islands,
            &mut self.broad,
            &mut self.narrow,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.joints,
            &mut self.multi,
            &mut self.ccd,
            &(),
            &(),
        );
    }
    pub fn body(&mut self, id: Id) -> Option<&mut RigidBody> {
        let h = self.map.get(&id)?.0;
        self.bodies.get_mut(h)
    }
    pub fn mass(&self, id: Id) -> f32 {
        self.map.get(&id).and_then(|h| self.colliders.get(h.1)).map(|c| c.mass()).unwrap_or(0.0)
    }
    pub fn impulse(&mut self, id: Id, i: Vec3) {
        if let Some(b) = self.body(id) {
            b.apply_impulse(nv(i), true);
        }
    }
    pub fn angular_impulse(&mut self, id: Id, i: Vec3) {
        if let Some(b) = self.body(id) {
            b.apply_torque_impulse(nv(i), true);
        }
    }
    /// Velocity of whatever body a part has, at a world point. Zero for static parts.
    pub fn velocity_at(&self, id: Id, p: Vec3) -> Vec3 {
        self.map
            .get(&id)
            .and_then(|h| self.bodies.get(h.0))
            .map(|b| v(&b.velocity_at_point(&point![p.x, p.y, p.z])))
            .unwrap_or(Vec3::ZERO)
    }
    pub fn linvel(&self, id: Id) -> Vec3 {
        self.map.get(&id).and_then(|h| self.bodies.get(h.0)).map(|b| v(b.linvel())).unwrap_or(Vec3::ZERO)
    }
    /// Turns gravity off for one body, for characters standing on slopes.
    pub fn set_weightless(&mut self, id: Id, on: bool) {
        if let Some(b) = self.body(id) {
            let g = if on { 0.0 } else { 1.0 };
            if b.gravity_scale() != g {
                b.set_gravity_scale(g, true);
            }
        }
    }
    /// Is there a step right in front of a walking character that is low enough to climb?
    pub fn step_ahead(&self, me: Id, feet: Vec3, dir: Vec3, radius: f32) -> bool {
        const HIGHEST: f32 = 1.6;
        let skip = |i: Id| i == me;
        let over = feet + Vec3::Y * (HIGHEST + 0.1);
        let reach = radius + 0.3;
        let free = self.raycast(over, dir, reach, &skip, false).is_none();
        free && self.raycast(over + dir * reach, Vec3::NEG_Y, HIGHEST, &skip, false).is_some_and(|h| h.normal.y > 0.95 && h.pos.y > feet.y + 0.12)
    }
    pub fn set_linvel(&mut self, id: Id, vel: Vec3) {
        if let Some(b) = self.body(id) {
            b.set_linvel(nv(vel), true);
        }
    }
}
