//! Walking, jumping, animating and filming characters.
use crate::dom::{Dom, Id};
use crate::engine::World;
use crate::schema::P;
use crate::types::*;
use glam::{Quat, Vec2, Vec3};

pub struct Char {
    pub model: Id,
    pub root: Id,
    pub move_dir: Vec3,
    /// Set by `Humanoid:Move`.
    pub wish: Option<Vec3>,
    /// Target and time left, set by `Humanoid:MoveTo`.
    pub goal: Option<(Vec3, f32)>,
    pub jump: bool,
    pub state: &'static str,
    yaw: f32,
    phase: f32,
    swing: f32,
    air: f32,
    step_at: f32,
    /// Going up from a jump, so the ground below does not count yet.
    leaping: bool,
    /// Vertical speed given last frame. Anything much faster is an outside push.
    lift: f32,
    /// Time left in which an early press of jump still counts.
    buffer: f32,
    /// Parts that just follow the root: (part, offset).
    rigid: Vec<(Id, CFrame)>,
}

const LIMBS: &[(&str, Vec3, Vec3, Vec3)] = &[
    // name, size, joint position relative to the root, offset of the part from that joint
    ("Head", Vec3::new(1.35, 1.35, 1.35), Vec3::new(0.0, 1.3, 0.0), Vec3::new(0.0, 0.55, 0.0)),
    ("Torso", Vec3::new(1.9, 1.9, 1.05), Vec3::new(0.0, 0.35, 0.0), Vec3::ZERO),
    ("LeftArm", Vec3::new(0.74, 1.95, 0.74), Vec3::new(-1.26, 1.0, 0.0), Vec3::new(0.0, -0.7, 0.0)),
    ("RightArm", Vec3::new(0.74, 1.95, 0.74), Vec3::new(1.26, 1.0, 0.0), Vec3::new(0.0, -0.7, 0.0)),
    ("LeftLeg", Vec3::new(0.82, 2.0, 0.82), Vec3::new(-0.5, -0.55, 0.0), Vec3::new(0.0, -0.95, 0.0)),
    ("RightLeg", Vec3::new(0.82, 2.0, 0.82), Vec3::new(0.5, -0.55, 0.0), Vec3::new(0.0, -0.95, 0.0)),
];

/// Builds the default avatar with its root at the origin.
pub fn build_default(dom: &mut Dom, name: &str) -> Id {
    let model = dom.create("Model");
    let _ = dom.set(model, P::Name, Value::str(name));
    let root = dom.add("Part", "HumanoidRootPart", model);
    let mut set = |id: Id, p: P, v: Value| dom.set(id, p, v).expect("default character");
    set(root, P::Size, Value::Vec3(Vec3::new(2.0, 5.0, 2.0)));
    set(root, P::Transparency, Value::Num(1.0));
    set(root, P::CastShadow, Value::Bool(false));
    set(model, P::PrimaryPart, Value::Ref(Some(root)));
    for (n, size, joint, off) in LIMBS {
        let p = dom.add("Part", n, model);
        let (shape, color) = match *n {
            "Head" => ("Ball", rgb(238, 234, 222)),
            "Torso" => ("Block", rgb(232, 142, 52)),
            "LeftArm" | "RightArm" => ("Capsule", rgb(238, 234, 222)),
            _ => ("Capsule", rgb(52, 60, 72)),
        };
        for (k, v) in [
            (P::Size, Value::Vec3(*size)),
            (P::Shape, Value::str(shape)),
            (P::Color, Value::Color(color)),
            (P::Position, Value::Vec3(*joint + *off)),
            (P::PivotOffset, Value::Vec3(-*off)),
            (P::Anchored, Value::Bool(true)),
            (P::CanCollide, Value::Bool(false)),
            (P::CanTouch, Value::Bool(false)),
            (P::CanQuery, Value::Bool(false)),
        ] {
            dom.set(p, k, v).expect("default character");
        }
        if *n == "Head" {
            let f = dom.add("Decal", "Face", p);
            dom.set(f, P::Image, Value::str("threelua://face")).unwrap();
        }
    }
    dom.add("Humanoid", "Humanoid", model);
    model
}

/// Starts driving a Humanoid if its model has a root part.
pub fn register(w: &mut World, humanoid: Id) {
    let Some(model) = w.dom.get(humanoid).and_then(|h| h.parent) else { return };
    let Some(root) = w.dom.find(model, "HumanoidRootPart") else { return };
    let rc = w.dom.get(root).unwrap().cframe();
    let inv = rc.inverse();
    let mut rigid = vec![];
    for d in w.dom.descendants(model) {
        let i = w.dom.get(d).unwrap();
        let animated = i.parent == Some(model) && LIMBS.iter().any(|l| l.0 == &*i.name);
        if i.is_a("BasePart") && d != root && !animated && i.bool(P::Anchored) {
            rigid.push((d, inv.mul(&i.cframe())));
        }
    }
    // The root gets its capsule only once the model is complete.
    w.physics.add_part(&w.dom, root);
    let yaw = quat_to_euler(rc.rot).y;
    w.chars.insert(
        humanoid,
        Char {
            model,
            root,
            move_dir: Vec3::ZERO,
            wish: None,
            goal: None,
            jump: false,
            state: "Idle",
            yaw,
            phase: 0.0,
            swing: 0.0,
            air: 0.0,
            step_at: 0.0,
            leaping: false,
            lift: 0.0,
            buffer: 0.0,
            rigid,
        },
    );
}

pub enum CharEvent {
    State(Id, &'static str, &'static str),
    MoveDone(Id, bool),
    Land(Id),
    Step(Id),
    Jump(Id),
}

/// Applies player and NPC input to velocities. Runs before the physics step.
pub fn control(w: &mut World, dt: f32) -> Vec<CharEvent> {
    let mut ev = vec![];
    let player = w.local_character();
    let typing = w.focus.is_some();
    let ids: Vec<Id> = w.chars.keys().copied().collect();
    for h in ids {
        let Some(hi) = w.dom.get(h) else {
            w.chars.remove(&h);
            continue;
        };
        let (speed, jump_power, health, auto) =
            (hi.num(P::WalkSpeed), hi.num(P::JumpPower), hi.num(P::Health), hi.bool(P::AutoRotate));
        let mut c = w.chars.remove(&h).unwrap();
        let Some(ri) = w.dom.get(c.root) else { continue };
        let pos = ri.vec3(P::Position);
        let half = ri.vec3(P::Size).y * 0.5;
        let radius = ri.vec3(P::Size).x.min(ri.vec3(P::Size).z) * 0.5;
        let frozen = ri.bool(P::Anchored);
        let is_player = Some(c.model) == player;

        let mut dir = c.wish.unwrap_or(Vec3::ZERO);
        let mut jump = std::mem::take(&mut c.jump);
        if is_player && !typing {
            let m = w.input.move_vector(true);
            if m != Vec2::ZERO {
                c.goal = None;
                let yaw = Quat::from_rotation_y(w.cam_yaw());
                dir = yaw * Vec3::new(m.x, 0.0, -m.y);
            }
            if w.input.pressed.contains("Space") {
                c.buffer = 0.1;
            }
            jump |= w.input.down.contains("Space") || c.buffer > 0.0;
        }
        if let Some((g, left)) = &mut c.goal {
            let to = (*g - pos) * Vec3::new(1.0, 0.0, 1.0);
            *left -= dt;
            if to.length() < 1.0 || *left <= 0.0 {
                ev.push(CharEvent::MoveDone(h, to.length() < 1.0));
                c.goal = None;
            } else {
                dir = to.normalize();
            }
        }
        c.buffer -= dt;
        dir = (dir * Vec3::new(1.0, 0.0, 1.0)).clamp_length_max(1.0);
        if health <= 0.0 {
            dir = Vec3::ZERO;
            jump = false;
        }
        c.move_dir = dir;

        // Ground check: a few short rays so ledges and gaps behave. `clear` is the distance between
        // the round foot of the capsule and the surface, which also holds on slopes.
        let chars_root = c.root;
        let vel = w.physics.linvel(c.root);
        let foot = pos - Vec3::Y * (half - radius);
        let mut ground: Option<(crate::physics::Hit, f32)> = None;
        for o in [Vec3::ZERO, Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let from = pos + o * radius * 0.7;
            let hit = w.physics.raycast(from, Vec3::NEG_Y, half + 1.6, &|i| i == chars_root, false);
            if let Some(hit) = hit.filter(|h| h.normal.y > 0.5) {
                let clear = (foot - hit.pos).dot(hit.normal) - radius;
                if ground.as_ref().is_none_or(|g| clear < g.1) {
                    ground = Some((hit, clear));
                }
            }
        }
        if c.leaping && (vel.y < 0.5 || c.air > 1.3 && ground.as_ref().is_some_and(|g| g.1 < 0.05)) {
            c.leaping = false;
        }
        let rising = c.leaping || vel.y > c.lift.max(0.0) + 8.0;
        // Someone already walking follows the ground down a step; someone falling has to reach it.
        let reach = if matches!(c.state, "Running" | "Idle") { 1.1 } else { 0.3 };
        let ground = ground.filter(|g| !rising && g.1 < reach);
        let was = c.state;
        let state = if health <= 0.0 {
            "Dead"
        } else if ground.is_some() {
            if dir.length() > 0.05 { "Running" } else { "Idle" }
        } else if vel.y > 0.0 {
            "Jumping"
        } else {
            "Falling"
        };
        c.air = if ground.is_some() { 0.0 } else { c.air + dt };
        if matches!(was, "Falling" | "Jumping") && matches!(state, "Idle" | "Running") {
            ev.push(CharEvent::Land(h));
        }
        if !frozen && w.physics.has(c.root) {
            let base = ground.as_ref().map(|(g, _)| w.physics.velocity_at(g.id, g.pos)).unwrap_or(Vec3::ZERO);
            let target = dir * speed + base * Vec3::new(1.0, 0.0, 1.0);
            let accel = if ground.is_some() { 18.0 } else { 7.0 };
            let k = 1.0 - (-accel * dt).exp();
            let mut nv = vel;
            let mut steady = false;
            nv.x += (target.x - vel.x) * k;
            nv.z += (target.z - vel.z) * k;
            // A little grace after walking off an edge.
            if jump && c.air < 0.1 && !rising {
                nv.y = jump_power + base.y.max(0.0);
                c.air = 1.0;
                c.leaping = true;
                c.buffer = 0.0;
                ev.push(CharEvent::Jump(h));
            } else if let Some((g, clear)) = &ground {
                // Follow the surface: along slopes, up and down steps, and with lifts.
                let along = -(g.normal.x * (nv.x - base.x) + g.normal.z * (nv.z - base.z)) / g.normal.y;
                nv.y = base.y + along + (-clear * 12.0).clamp(-16.0, 14.0);
                if dir.length() > 0.05 && w.physics.step_ahead(c.root, pos - Vec3::Y * half, dir.normalize(), radius) {
                    nv.y = nv.y.max(base.y + speed.clamp(8.0, 20.0));
                }
                // Weight would pull a standing character down a slope.
                steady = g.normal.y < 0.999;
            }
            c.lift = nv.y;
            w.physics.set_weightless(c.root, steady);
            w.physics.set_linvel(c.root, nv);
        }
        let aiming = is_player && (w.cam.first_person || w.input.lock_center) && health > 0.0;
        if auto && dir.length() > 0.05 && !aiming {
            let want = (-dir.x).atan2(-dir.z).to_degrees();
            let d = (want - c.yaw + 540.0).rem_euclid(360.0) - 180.0;
            c.yaw += d * (1.0 - (-14.0 * dt).exp());
        } else if aiming {
            c.yaw = w.cam_yaw().to_degrees();
        }
        let hspeed = Vec2::new(vel.x, vel.z).length();
        let moving = state == "Running";
        c.swing += ((if moving { (hspeed / 16.0).clamp(0.3, 1.2) } else { 0.0 }) - c.swing) * (1.0 - (-12.0 * dt).exp());
        c.phase += dt * (4.0 + hspeed * 0.5) * if moving { 1.0 } else { 0.0 };
        if moving && c.phase - c.step_at > std::f32::consts::PI {
            c.step_at = c.phase;
            ev.push(CharEvent::Step(h));
        }
        c.state = state;
        if was != state {
            ev.push(CharEvent::State(h, was, state));
        }
        w.chars.insert(h, c);
    }
    ev
}

/// Poses the visible body parts. Runs after the physics step.
pub fn animate(w: &mut World) {
    let time = w.time as f32;
    for c in w.chars.values() {
        let Some(ri) = w.dom.get(c.root) else { continue };
        let rot = if c.state == "Dead" {
            Quat::from_rotation_y(c.yaw.to_radians()) * Quat::from_rotation_x(-1.45)
        } else {
            Quat::from_rotation_y(c.yaw.to_radians())
        };
        let mut base = CFrame::new(ri.vec3(P::Position), rot);
        let _ = w.dom.set_silent(c.root, P::Rotation, Value::Vec3(Vec3::new(0.0, c.yaw, 0.0)));
        if c.state == "Dead" {
            base.pos.y -= 1.6;
        }
        let s = c.phase.sin() * c.swing;
        let bob = (c.phase * 2.0).cos().abs() * 0.1 * c.swing;
        let breathe = (time * 1.8).sin() * 0.02;
        let air = matches!(c.state, "Jumping" | "Falling");
        for (n, _, joint, off) in LIMBS {
            let Some(p) = w.dom.find(c.model, n) else { continue };
            let (ax, az) = match (*n, air) {
                ("LeftArm", true) => (2.4, -0.35),
                ("RightArm", true) => (2.4, 0.35),
                ("LeftLeg", true) => (0.45, 0.0),
                ("RightLeg", true) => (-0.35, 0.0),
                ("LeftArm", _) => (-s * 0.95, -0.06 - breathe),
                ("RightArm", _) => (s * 0.95, 0.06 + breathe),
                ("LeftLeg", _) => (s * 0.85, 0.0),
                ("RightLeg", _) => (-s * 0.85, 0.0),
                ("Torso", _) => (-0.07 * c.swing, 0.0),
                _ => (0.0, 0.0),
            };
            let lift = if n.ends_with("Leg") { 0.0 } else { bob + breathe };
            let j = CFrame::new(*joint + Vec3::Y * lift, Quat::from_rotation_x(ax) * Quat::from_rotation_z(az));
            let cf = base.mul(&j).mul(&CFrame::new(*off, Quat::IDENTITY));
            let _ = w.dom.set_silent(p, P::Position, Value::Vec3(cf.pos));
            let _ = w.dom.set_silent(p, P::Rotation, Value::Vec3(quat_to_euler(cf.rot)));
        }
        for (p, off) in &c.rigid {
            let cf = base.mul(off);
            let _ = w.dom.set_silent(*p, P::Position, Value::Vec3(cf.pos));
            let _ = w.dom.set_silent(*p, P::Rotation, Value::Vec3(quat_to_euler(cf.rot)));
        }
    }
}

/// State of the built-in camera controller.
pub struct CamState {
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    cur_dist: f32,
    focus: Option<Vec3>,
    pub first_person: bool,
    /// Controller is in charge this frame.
    pub active: bool,
}
impl Default for CamState {
    fn default() -> Self {
        CamState { yaw: 0.0, pitch: -0.3, dist: 16.0, cur_dist: 16.0, focus: None, first_person: false, active: false }
    }
}

pub fn camera(w: &mut World, dt: f32) {
    w.cam.active = false;
    w.cam.first_person = false;
    let Some(cam) = w.camera() else { return };
    let ci = w.dom.get(cam).unwrap();
    let kind = ci.en(P::CameraType);
    if !matches!(kind, "Custom" | "Follow") {
        return;
    }
    let subject = ci.rf(P::CameraSubject).or(w.local_character());
    let Some(subject) = subject else { return };
    let si = w.dom.get(subject);
    // A Humanoid stands for its character.
    let subject = if si.is_some_and(|i| i.is_a("Humanoid")) { si.unwrap().parent.unwrap_or(subject) } else { subject };
    let Some(c) = w.dom.world_cframe(subject) else { return };
    let is_model = w.dom.get(subject).is_some_and(|i| i.is_a("Model"));
    let target = c.pos + Vec3::Y * if is_model { 1.9 } else { 0.5 };
    let (min, max) = w
        .local_player()
        .and_then(|p| w.dom.get(p))
        .map(|p| (p.num(P::CameraMinZoom).max(0.1), p.num(P::CameraMaxZoom)))
        .unwrap_or((0.5, 60.0));
    w.cam.active = true;
    if !w.over_ui_scroll && w.input.wheel != 0.0 {
        w.cam.dist = (w.cam.dist * (1.0 - w.input.wheel * 0.12)).clamp(min, max.max(min));
        if w.cam.dist < 1.5 && w.input.wheel < 0.0 {
            w.cam.dist = 3.0f32.min(max);
        }
    }
    w.cam.first_person = w.cam.dist < 1.5 && Some(subject) == w.local_character();
    if w.input.mouse_down[2] || w.input.lock_center || w.cam.first_person {
        let k = 0.005 * w.settings.mouse_speed;
        let ky = if w.settings.invert_y { -k } else { k };
        w.cam.yaw -= w.input.delta.x * k;
        w.cam.pitch = (w.cam.pitch - w.input.delta.y * ky).clamp(-1.45, 1.35);
    }
    if kind == "Follow" {
        let moving = w.chars.values().find(|c| c.model == subject).map(|c| (c.move_dir, c.yaw));
        if let Some((d, yaw)) = moving.filter(|m| m.0.length() > 0.1) {
            let _ = d;
            let diff = (yaw.to_radians() - w.cam.yaw + 3.0 * std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            w.cam.yaw += diff * (1.0 - (-1.5 * dt).exp());
        }
    }
    let rot = Quat::from_rotation_y(w.cam.yaw) * Quat::from_rotation_x(w.cam.pitch);
    // Ease vertical movement so steps and landings feel soft.
    let f = match w.cam.focus {
        Some(f) if (f - target).length() < 20.0 => {
            Vec3::new(target.x, f.y + (target.y - f.y) * (1.0 - (-16.0 * dt).exp()), target.z)
        }
        _ => target,
    };
    w.cam.focus = Some(f);
    let want = if w.cam.first_person { 0.0 } else { w.cam.dist };
    let back = rot * Vec3::Z;
    let mut dist = want;
    if want > 0.0 {
        let chars: Vec<Id> = w.chars.values().map(|c| c.root).collect();
        if let Some(h) = w.physics.raycast(f, back, want + 0.6, &|i| chars.contains(&i), false) {
            let see_through = w.dom.get(h.id).is_some_and(|i| i.num(P::Transparency) > 0.3);
            if !see_through {
                dist = (h.distance - 0.6).max(0.5);
            }
        }
    }
    w.cam.cur_dist =
        if dist < w.cam.cur_dist { dist } else { w.cam.cur_dist + (dist - w.cam.cur_dist) * (1.0 - (-10.0 * dt).exp()) };
    let pos = f + back * w.cam.cur_dist;
    let _ = w.dom.set_silent(cam, P::Position, Value::Vec3(pos));
    let _ = w.dom.set_silent(cam, P::Rotation, Value::Vec3(quat_to_euler(rot)));
}
