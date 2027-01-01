//! The running game: owns the instance tree and advances everything once per frame.
use crate::animation;
use crate::audio::Audio;
use crate::character::{self, CamState, Char, CharEvent};
use crate::dom::{Change, Dom, Id};
use crate::input::{Input, InputEvent};
use crate::lua::LuaHost;
use crate::particles::Particles;
use crate::physics::Physics;
use crate::project::{tree_from_json, tree_to_json, Files, Project, Settings};
use crate::schema::P;
use crate::tween::{State, Tween};
use crate::types::*;
use crate::ui::{self, Node};
use anyhow::{anyhow, Result};
use glam::{Mat4, Vec2, Vec3};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}
#[derive(Clone, Debug)]
pub struct LogLine {
    pub level: Level,
    pub text: String,
    /// Script the message came from, as a tree path, and the line in it.
    pub script: Option<(String, u32)>,
}

pub struct Options {
    pub audio: bool,
    /// Running inside the editor.
    pub studio: bool,
    /// Folder for SaveService data. None keeps it in memory.
    pub save_dir: Option<std::path::PathBuf>,
    /// Scene to open instead of the project's start scene.
    pub scene: Option<String>,
}
impl Default for Options {
    fn default() -> Self {
        Options { audio: false, studio: false, save_dir: None, scene: None }
    }
}

struct SoundState {
    time: f32,
}

/// Everything scripts can reach.
pub struct World {
    pub dom: Dom,
    pub physics: Physics,
    pub input: Input,
    pub tweens: Vec<Tween>,
    pub anims: crate::animation::Animator,
    pub particles: Particles,
    pub audio: Audio,
    pub chars: HashMap<Id, Char>,
    pub cam: CamState,
    pub time: f64,
    pub frame: u64,
    pub active: Option<Id>,
    pub pending_scene: Option<String>,
    pub log: Vec<LogLine>,
    /// Instances some script listens to.
    pub watched: HashSet<Id>,
    /// Focused TextBox.
    pub focus: Option<Id>,
    pub hover: Option<Id>,
    pub gui_down: Option<Id>,
    hover_part: Option<Id>,
    pub over_ui_scroll: bool,
    /// Size of the output in physical pixels.
    pub viewport: Vec2,
    pub nodes: Vec<Node>,
    pub prompt: Option<(Id, f32)>,
    prompt_used: bool,
    pub quit: bool,
    pub studio: bool,
    pub settings: Settings,
    pub files: Files,
    pub saves: serde_json::Map<String, serde_json::Value>,
    save_path: Option<std::path::PathBuf>,
    pub saves_dirty: bool,
    sounds: HashMap<Id, SoundState>,
    /// Sounds told to restart or stop since the last frame.
    pub sound_cmds: Vec<(Id, SoundCmd)>,
    pub respawn: Option<f32>,
    pub want_spawn: bool,
    pub last_dt: f32,
    /// Frames per second, smoothed over the last half second or so.
    pub fps: f32,
    pub focused: bool,
}
#[derive(Clone, Copy, PartialEq)]
pub enum SoundCmd {
    Play,
    Stop,
    Pause,
    Resume,
}

impl World {
    /// Applies the volume setting, and silence in the background when the game asks for it.
    pub fn set_loudness(&mut self) {
        let quiet = !self.focused && (self.settings.mute_in_background || self.settings.pause_in_background);
        self.audio.master(if quiet { 0.0 } else { self.settings.volume });
    }
    pub fn log(&mut self, level: Level, text: impl Into<String>) {
        self.push_log(LogLine { level, text: text.into(), script: None });
    }
    pub fn push_log(&mut self, l: LogLine) {
        // A script printing every frame must not eat all memory when nobody reads the log.
        if self.log.len() < 20_000 {
            self.log.push(l);
        }
    }
    pub fn canvas(&self) -> Vec2 {
        ui::canvas_size(self.viewport)
    }
    pub fn local_player(&self) -> Option<Id> {
        self.dom.get(self.dom.players)?.rf(P::LocalPlayer)
    }
    pub fn local_character(&self) -> Option<Id> {
        let c = self.dom.get(self.local_player()?)?.rf(P::Character)?;
        self.dom.exists(c).then_some(c)
    }
    pub fn camera(&self) -> Option<Id> {
        let s = self.active?;
        self.dom.find_class(s, "Camera").or_else(|| self.dom.find_deep(s, "Camera"))
    }
    pub fn lighting(&self) -> Option<Id> {
        self.dom.find_class(self.active?, "Lighting")
    }
    pub fn cam_yaw(&self) -> f32 {
        if self.cam.active {
            return self.cam.yaw;
        }
        self.camera()
            .and_then(|c| self.dom.get(c))
            .map(|c| {
                let l = c.cframe().look();
                (-l.x).atan2(-l.z)
            })
            .unwrap_or(0.0)
    }
    pub fn view(&self) -> Option<ui::View> {
        view_of(&self.dom, self.camera()?, self.viewport)
    }
    pub fn refresh_ui(&mut self) {
        if let Some(s) = self.active {
            self.nodes = ui::layout(&self.dom, s, self.canvas(), self.view());
        }
    }
    /// World ray through a UI pixel.
    pub fn screen_ray(&self, p: Vec2) -> Option<(Vec3, Vec3)> {
        let v = self.view()?;
        let c = self.canvas();
        let ndc = Vec2::new(p.x / c.x * 2.0 - 1.0, 1.0 - p.y / c.y * 2.0);
        let inv = v.view_proj.inverse();
        let a = inv.project_point3(ndc.extend(1.0));
        let b = inv.project_point3(ndc.extend(0.5));
        Some((v.pos, (b - a).normalize_or(v.look)))
    }
    pub fn mouse_hit(&self) -> Option<crate::physics::Hit> {
        let p = if self.input.lock_center { self.canvas() * 0.5 } else { self.input.mouse };
        let (o, d) = self.screen_ray(p)?;
        let root = self.local_character().and_then(|c| self.dom.find(c, "HumanoidRootPart"));
        self.physics.raycast(o, d, 2000.0, &|i| Some(i) == root, true)
    }
    fn write_saves(&mut self) {
        self.saves_dirty = false;
        if let Some(p) = &self.save_path {
            let r = p.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| {
                let tmp = p.with_extension("tmp");
                std::fs::write(&tmp, serde_json::to_vec(&self.saves)?)?;
                std::fs::rename(tmp, p)
            });
            if let Err(e) = r {
                self.log(Level::Warn, format!("SaveService could not write to disk: {e}"));
            }
        }
    }
    /// Under the active scene or Global, where scripts run.
    fn is_live(&self, id: Id) -> bool {
        self.active.is_some_and(|a| self.dom.is_descendant(id, a)) || self.dom.is_descendant(id, self.dom.global)
    }
    fn in_scene(&self, id: Id) -> bool {
        self.active.is_some_and(|a| self.dom.is_descendant(id, a))
    }
}

/// Reverse-Z infinite projection: depth is 1 at the near plane and 0 at infinity.
pub fn view_of(dom: &Dom, cam: Id, viewport: Vec2) -> Option<ui::View> {
    let c = dom.get(cam)?;
    let cf = c.cframe();
    let fov = c.num(P::FieldOfView).clamp(1.0, 170.0).to_radians();
    Some(view_from(&cf, fov, viewport))
}
pub fn view_from(cf: &CFrame, fov: f32, viewport: Vec2) -> ui::View {
    let proj = Mat4::perspective_infinite_reverse_rh(fov, (viewport.x / viewport.y.max(1.0)).max(0.01), 0.1);
    ui::View { view_proj: proj * cf.mat4().inverse(), pos: cf.pos, fov_y: fov, look: cf.look() }
}

/// A signal to fire once the world is no longer borrowed.
type Fire = (Id, &'static str, Vec<Value>);

pub struct Engine {
    pub world: Rc<RefCell<World>>,
    pub lua: LuaHost,
    templates: HashMap<String, serde_json::Value>,
}

impl Engine {
    pub fn new(project: &Project, opts: Options) -> Result<Engine> {
        let mut dom = project.dom.clone();
        let templates = dom
            .children(dom.scenes)
            .iter()
            .map(|s| (dom.get(*s).unwrap().name.to_string(), tree_to_json(&dom, *s)))
            .collect();
        dom.log = false;
        let pl = dom.add("Player", "LocalPlayer", dom.players);
        dom.set(dom.players, P::LocalPlayer, Value::Ref(Some(pl))).map_err(|e| anyhow!(e))?;
        dom.changes.clear();
        dom.log = true;
        let save_path = opts.save_dir.map(|d| {
            let n: String = project.settings.name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
            d.join(format!("{n}{}.json", if opts.studio { "-studio" } else { "" }))
        });
        let saves = save_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let files = project.files.clone();
        let world = World {
            dom,
            physics: Physics::new(files.clone()),
            input: Input::default(),
            tweens: vec![],
            anims: Default::default(),
            particles: Particles::default(),
            audio: Audio::new(files.clone(), opts.audio),
            chars: HashMap::new(),
            cam: CamState::default(),
            time: 0.0,
            frame: 0,
            active: None,
            pending_scene: None,
            log: vec![],
            watched: HashSet::new(),
            focus: None,
            hover: None,
            gui_down: None,
            hover_part: None,
            over_ui_scroll: false,
            viewport: Vec2::new(project.settings.width as f32, project.settings.height as f32),
            nodes: vec![],
            prompt: None,
            prompt_used: false,
            quit: false,
            studio: opts.studio,
            settings: project.settings.clone(),
            files,
            saves,
            save_path,
            saves_dirty: false,
            sounds: HashMap::new(),
            sound_cmds: vec![],
            respawn: None,
            want_spawn: false,
            last_dt: 1.0 / 60.0,
            fps: 60.0,
            focused: true,
        };
        let world = Rc::new(RefCell::new(world));
        let lua = LuaHost::new(world.clone()).map_err(|e| anyhow!("Lua failed to start: {e}"))?;
        let mut e = Engine { world, lua, templates };
        let start = match opts.scene {
            Some(s) => Some(s),
            None => project.start_scene().map(|s| project.dom.get(s).unwrap().name.to_string()),
        };
        let start = start.ok_or_else(|| anyhow!("the project has no scenes"))?;
        e.switch_scene(&start, true);
        if e.world.borrow().active.is_none() {
            return Err(anyhow!("there is no scene called {start}"));
        }
        Ok(e)
    }

    pub fn push_input(&self, e: InputEvent) {
        self.world.borrow_mut().input.queue.push(e);
    }
    pub fn take_log(&self) -> Vec<LogLine> {
        std::mem::take(&mut self.world.borrow_mut().log)
    }
    pub fn quit_requested(&self) -> bool {
        self.world.borrow().quit
    }

    fn switch_scene(&mut self, name: &str, first: bool) {
        let target = {
            let w = self.world.borrow();
            w.dom.find(w.dom.scenes, name)
        };
        let Some(target) = target else {
            self.world.borrow_mut().log(Level::Error, format!("Scenes:Load: there is no scene called \"{name}\""));
            return;
        };
        let old = self.world.borrow().active;
        if let Some(old) = old {
            self.leave_scene(old);
        }
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            w.active = Some(target);
            let _ = w.dom.set(w.dom.scenes, P::ActiveScene, Value::Ref(Some(target)));
            if w.dom.find_class(target, "Camera").is_none() && w.dom.find_deep(target, "Camera").is_none() {
                w.dom.add("Camera", "Camera", target);
            }
            if w.dom.find_class(target, "Lighting").is_none() {
                w.dom.add("Lighting", "Lighting", target);
            }
            let all = w.dom.descendants(target);
            for id in &all {
                let i = w.dom.get(*id).unwrap();
                if i.is_a("BasePart") {
                    w.physics.add_part(&w.dom, *id);
                }
            }
            for id in &all {
                let i = w.dom.get(*id).unwrap();
                if i.is_a("Constraint") {
                    w.physics.add_joint(&w.dom, *id);
                } else if i.is_a("Humanoid") {
                    character::register(w, *id);
                }
            }
            animation::scene_started(w, target);
            w.physics.refresh_queries();
            w.dom.take_changes();
            w.want_spawn = w.dom.find_deep(target, "SpawnLocation").is_some()
                && w.dom.get(w.dom.players).unwrap().bool(P::CharacterAutoLoads);
            w.refresh_ui();
        }
        let scripts: Vec<Id> = {
            let w = self.world.borrow();
            let mut v = if first { w.dom.descendants(w.dom.global) } else { vec![] };
            v.extend(w.dom.descendants(target));
            v.into_iter().filter(|s| runnable(&w.dom, *s)).collect()
        };
        for s in scripts {
            self.lua.start_script(s);
        }
        self.flush();
        let scenes = self.world.borrow().dom.scenes;
        self.lua.fire(scenes, "SceneLoaded", &[Value::Ref(Some(target))]);
    }

    fn leave_scene(&mut self, old: Id) {
        self.despawn_character();
        let all = self.world.borrow().dom.descendants(old);
        for id in &all {
            self.lua.stop_script(*id);
        }
        self.lua.end_scene();
        for id in &all {
            self.lua.drop_signals(*id);
        }
        let mut g = self.world.borrow_mut();
        let w = &mut *g;
        w.audio.stop_all();
        w.sounds.clear();
        w.sound_cmds.clear();
        w.physics = Physics::new(w.files.clone());
        w.particles = Particles::default();
        w.chars.clear();
        w.cam = CamState::default();
        w.prompt = None;
        w.focus = None;
        w.hover = None;
        w.hover_part = None;
        w.gui_down = None;
        w.respawn = None;
        w.input.lock_center = false;
        w.input.icon_hidden = false;
        // Put the scene back to how it was designed.
        let name = w.dom.get(old).unwrap().name.to_string();
        if let Some(t) = self.templates.get(&name) {
            for c in w.dom.children(old).to_vec() {
                w.dom.destroy(c);
            }
            if let Ok(fresh) = tree_from_json(&mut w.dom, t, &mut vec![]) {
                for c in w.dom.children(fresh).to_vec() {
                    let _ = w.dom.set_parent(c, Some(old));
                }
                for p in [P::Gravity, P::FallHeight] {
                    let v = w.dom.get(fresh).unwrap().get(p).clone();
                    let _ = w.dom.set(old, p, v);
                }
                w.dom.destroy(fresh);
            }
        }
        for c in w.dom.take_changes() {
            if let Change::Destroyed(id) = c {
                w.watched.remove(&id);
            }
        }
    }

    /// Delivers property changes to physics and scripts until things settle.
    pub fn flush(&mut self) {
        for _ in 0..10 {
            let changes = self.world.borrow_mut().dom.take_changes();
            if changes.is_empty() {
                break;
            }
            for c in changes {
                self.apply_change(c);
            }
            self.lua.flush_deferred();
        }
    }

    fn apply_change(&mut self, c: Change) {
        match c {
            Change::Prop(id, p) => {
                let (watched, class, value) = {
                    let mut g = self.world.borrow_mut();
                    let w = &mut *g;
                    let Some(i) = w.dom.get(id) else { return };
                    let class = i.class;
                    if (class.is_a("BasePart") || class.is_a("Constraint")) && w.in_scene(id) {
                        w.physics.prop_changed(&w.dom, id, p, w.last_dt);
                    }
                    let watched = w.watched.contains(&id);
                    let needed = watched && class.slot(P::Value).is_some() && p == P::Value || p == P::Health;
                    (watched, class, needed.then(|| w.dom.read(id, p)).flatten())
                };
                if p == P::Enabled && class.is_a("Script") {
                    self.sync_script(id);
                }
                if p == P::Health && class.is_a("Humanoid") {
                    if let Some(Value::Num(h)) = value {
                        self.health_changed(id, h);
                    }
                }
                if watched {
                    let arg = value.filter(|_| p == P::Value).unwrap_or_else(|| Value::str(p.name()));
                    self.lua.fire(id, "Changed", &[arg]);
                    self.lua.fire_dyn(id, &format!("p:{}", p.name()), &[]);
                }
            }
            Change::Attr(id, name) => {
                if self.world.borrow().watched.contains(&id) {
                    self.lua.fire_dyn(id, &format!("a:{name}"), &[]);
                }
            }
            Change::Parented { id, old, new } => self.parented(id, old, new),
            Change::Destroyed(id) => {
                self.lua.stop_script(id);
                self.lua.drop_signals(id);
                let mut w = self.world.borrow_mut();
                w.physics.remove_joint(id);
                w.physics.remove_part(id);
                w.chars.remove(&id);
                w.watched.remove(&id);
                if w.sounds.remove(&id).is_some() {
                    w.audio.stop(id.to_u64());
                }
            }
        }
    }

    fn parented(&mut self, id: Id, old: Option<Id>, new: Option<Id>) {
        let mut scripts = vec![];
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            if w.dom.exists(id) {
                let in_scene = w.in_scene(id);
                let mut all = vec![id];
                all.extend(w.dom.descendants(id));
                let mut late = vec![];
                for d in all {
                    let i = w.dom.get(d).unwrap();
                    if i.is_a("BasePart") {
                        match (in_scene, w.physics.has(d)) {
                            (true, false) => w.physics.add_part(&w.dom, d),
                            (false, true) => w.physics.remove_part(d),
                            _ => {}
                        }
                    } else if i.is_a("Constraint") || i.is_a("Humanoid") {
                        late.push(d);
                    } else if i.is_a("Script") {
                        scripts.push(d);
                    }
                }
                for d in late {
                    if w.dom.get(d).unwrap().is_a("Humanoid") {
                        if in_scene && !w.chars.contains_key(&d) {
                            character::register(w, d);
                        } else if !in_scene {
                            w.chars.remove(&d);
                        }
                    } else if in_scene {
                        w.physics.add_joint(&w.dom, d);
                    } else {
                        w.physics.remove_joint(d);
                    }
                }
            }
        }
        for s in scripts {
            self.sync_script(s);
        }
        let me = Value::Ref(Some(id));
        let (watch_old, watch_new, chain, moved) = {
            let w = self.world.borrow();
            let on = |x: Option<Id>| x.filter(|x| w.watched.contains(x));
            let mut chain = vec![];
            let mut cur = new;
            while let Some(c) = cur {
                if w.watched.contains(&c) {
                    chain.push(c);
                }
                cur = w.dom.get(c).and_then(|i| i.parent);
            }
            let mut moved = vec![];
            if w.dom.exists(id) {
                moved.extend(on(Some(id)));
                moved.extend(w.dom.descendants(id).into_iter().filter(|d| w.watched.contains(d)));
            }
            (on(old), on(new), chain, moved)
        };
        if let Some(o) = watch_old {
            self.lua.fire(o, "ChildRemoved", &[me.clone()]);
        }
        if let Some(n) = watch_new {
            self.lua.fire(n, "ChildAdded", &[me.clone()]);
        }
        for c in chain {
            self.lua.fire(c, "DescendantAdded", &[me.clone()]);
        }
        for m in moved {
            self.lua.fire(m, "AncestryChanged", &[me.clone(), Value::Ref(new)]);
        }
    }

    fn sync_script(&mut self, id: Id) {
        let want = {
            let w = self.world.borrow();
            runnable(&w.dom, id) && w.is_live(id)
        };
        match (want, self.lua.is_running(id)) {
            (true, false) => self.lua.start_script(id),
            (false, true) => self.lua.stop_script(id),
            _ => {}
        }
    }

    fn health_changed(&mut self, h: Id, v: f64) {
        let dead = {
            let mut w = self.world.borrow_mut();
            let max = w.dom.get(h).map(|i| i.num(P::MaxHealth)).unwrap_or(100.0) as f64;
            if v > max {
                let _ = w.dom.set_silent(h, P::Health, Value::Num(max));
            }
            w.chars.get(&h).is_some_and(|c| c.state != "Dead") && v <= 0.0
        };
        self.lua.fire(h, "HealthChanged", &[Value::Num(v)]);
        if dead {
            let mut w = self.world.borrow_mut();
            let model = w.chars.get_mut(&h).map(|c| {
                c.state = "Dead";
                c.model
            });
            if model.is_some() && model == w.local_character() {
                w.respawn = Some(w.dom.get(w.dom.players).unwrap().num(P::RespawnTime));
            }
            drop(w);
            self.lua.fire(h, "Died", &[]);
        }
    }

    fn despawn_character(&mut self) {
        let (pl, ch) = {
            let w = self.world.borrow();
            (w.local_player(), w.local_character())
        };
        if let (Some(pl), Some(ch)) = (pl, ch) {
            self.lua.fire(pl, "CharacterRemoving", &[Value::Ref(Some(ch))]);
            let mut w = self.world.borrow_mut();
            let _ = w.dom.set(pl, P::Character, Value::Ref(None));
            w.dom.destroy(ch);
        }
    }

    fn spawn_character(&mut self) {
        self.despawn_character();
        let Some((pl, ch)) = ({
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            w.want_spawn = false;
            w.respawn = None;
            (|| {
                let scene = w.active?;
                let pl = w.local_player()?;
                let chosen = w.dom.get(pl).and_then(|p| p.attrs.get("SpawnName").cloned());
                let named = match chosen {
                    Some(Value::Str(n)) => w
                        .dom
                        .descendants(scene)
                        .into_iter()
                        .find(|d| w.dom.get(*d).is_some_and(|i| i.is_a("SpawnLocation") && i.name == n)),
                    _ => None,
                };
                let spawn = named.or_else(|| w.dom.find_deep(scene, "SpawnLocation"));
                let at = spawn
                    .and_then(|s| w.dom.get(s))
                    .map(|s| {
                        let c = s.cframe();
                        CFrame::new(c.pos + Vec3::Y * (s.vec3(P::Size).y * 0.5 + 2.6), c.rot)
                    })
                    .unwrap_or(CFrame::new(Vec3::Y * 10.0, glam::Quat::IDENTITY));
                let custom = w
                    .dom
                    .find(w.dom.storage, "StarterCharacter")
                    .filter(|m| w.dom.find(*m, "HumanoidRootPart").is_some() && w.dom.find_class(*m, "Humanoid").is_some());
                let name = w.dom.get(pl)?.str(P::DisplayName);
                let m = match custom {
                    Some(c) => w.dom.clone_tree(c)?,
                    None => character::build_default(&mut w.dom, &name),
                };
                if let Some(r) = w.dom.find(m, "HumanoidRootPart") {
                    let _ = w.dom.set(m, P::PrimaryPart, Value::Ref(Some(r)));
                    let _ = w.dom.set(r, P::Anchored, Value::Bool(false));
                }
                w.dom.pivot_to(m, at);
                w.cam.yaw = quat_to_euler(at.rot).y.to_radians();
                if let Some(c) = w.camera().and_then(|c| w.dom.get(c)) {
                    w.cam.dist = c.num(P::CameraDistance);
                }
                let _ = w.dom.set_parent(m, Some(scene));
                let _ = w.dom.set(pl, P::Character, Value::Ref(Some(m)));
                Some((pl, m))
            })()
        }) else {
            return;
        };
        self.flush();
        self.lua.fire(pl, "CharacterAdded", &[Value::Ref(Some(ch))]);
    }

    /// Advances the game by one frame.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let time = {
            let mut w = self.world.borrow_mut();
            w.time += dt as f64;
            w.frame += 1;
            w.last_dt = dt;
            if dt > 0.0 {
                let k = (dt * 3.0).min(1.0);
                w.fps = 1.0 / ((1.0 - k) / w.fps.max(1.0) + k * dt);
            }
            w.set_loudness();
            w.time
        };
        self.process_input();
        self.flush();
        self.lua.tick(time);
        self.flush();
        if self.world.borrow().want_spawn {
            self.spawn_character();
        }
        self.lua.run_service("Stepped", &[Value::Num(time), Value::Num(dt as f64)]);
        let done: Vec<(u64, State)> = {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            let mut out = vec![];
            for t in &mut w.tweens {
                if t.step(&mut w.dom, dt) {
                    out.push((t.id, t.state));
                }
            }
            out
        };
        for (id, s) in done {
            self.lua.tween_done(id, s);
        }
        let news = animation::step(&mut self.world.borrow_mut(), dt, false);
        self.tell_animations(news);
        self.flush();
        self.simulate(dt);
        self.flush();
        self.lua.run_service("Heartbeat", &[Value::Num(dt as f64)]);
        self.flush();
        self.prompts(dt);
        character::camera(&mut self.world.borrow_mut(), dt);
        self.lua.run_service("RenderStepped", &[Value::Num(dt as f64)]);
        self.flush();
        self.sounds(dt);
        let pending = {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            if let Some(s) = w.active {
                w.particles.step(&w.dom, s, dt);
            }
            w.input.end_frame();
            w.refresh_ui();
            if w.saves_dirty && w.frame % 60 == 0 {
                w.write_saves();
            }
            let msgs: Vec<String> = w.anims.problems.drain(..).chain(w.physics.warnings.drain(..)).chain(w.audio.warnings.drain(..)).collect();
            for m in msgs {
                w.log(Level::Warn, m);
            }
            w.pending_scene.take()
        };
        if let Some(s) = pending {
            self.switch_scene(&s, false);
        }
    }

    /// Runs the scripts that wait for an animation to end or to pass a marker.
    fn tell_animations(&mut self, (ended, marks): (Vec<Id>, Vec<(Id, String)>)) {
        for (id, m) in marks {
            if self.world.borrow().watched.contains(&id) {
                self.lua.fire(id, "MarkerReached", &[Value::str(&m)]);
            }
        }
        for id in ended {
            if self.world.borrow().watched.contains(&id) {
                self.lua.fire(id, "Ended", &[]);
            }
        }
    }
    fn simulate(&mut self, dt: f32) {
        let mut fires: Vec<Fire> = vec![];
        let st = |s: &str| Value::Enum(EnumVal::of("HumanoidState", s));
        let news;
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            let Some(scene) = w.active else { return };
            for e in character::control(w, dt) {
                let me = w.local_character();
                let mine = |w: &World, h: Id| w.chars.get(&h).is_some_and(|c| Some(c.model) == me);
                match e {
                    CharEvent::State(h, a, b) => fires.push((h, "StateChanged", vec![st(a), st(b)])),
                    CharEvent::MoveDone(h, ok) => fires.push((h, "MoveToFinished", vec![Value::Bool(ok)])),
                    CharEvent::Jump(h) if mine(w, h) => w.audio.one_shot("threelua://jump", 0.18, 1.0),
                    CharEvent::Land(h) if mine(w, h) => w.audio.one_shot("threelua://land", 0.25, 1.0),
                    CharEvent::Step(h) if mine(w, h) => {
                        let v = 0.9 + (w.frame % 7) as f32 * 0.03;
                        w.audio.one_shot("threelua://step", 0.12, v);
                    }
                    _ => {}
                }
            }
            if dt > 0.0 {
                let g = w.dom.get(scene).unwrap().num(P::Gravity);
                for (a, b, began) in w.physics.step(&mut w.dom, g, dt) {
                    let n = if began { "Touched" } else { "TouchEnded" };
                    fires.push((a, n, vec![Value::Ref(Some(b))]));
                    fires.push((b, n, vec![Value::Ref(Some(a))]));
                }
            }
            character::animate(w);
            news = animation::step(w, dt, true);
            // Clean up whatever fell out of the world.
            let limit = w.dom.get(scene).unwrap().num(P::FallHeight);
            let roots: Vec<(Id, Id)> = w.chars.iter().map(|(h, c)| (*h, c.root)).collect();
            for (h, r) in &roots {
                if w.dom.get(*r).is_some_and(|i| i.vec3(P::Position).y < limit) {
                    let _ = w.dom.set(*h, P::Health, Value::Num(0.0));
                }
            }
            if w.frame % 30 == 0 {
                let mut fallen = vec![];
                w.dom.walk(scene, &mut |id, i| {
                    if i.is_a("BasePart") && !i.bool(P::Anchored) && i.vec3(P::Position).y < limit {
                        fallen.push(id);
                    }
                });
                for f in fallen {
                    if !roots.iter().any(|r| r.1 == f) {
                        w.dom.destroy(f);
                    }
                }
            }
        }
        self.tell_animations(news);
        for (id, n, a) in fires {
            if self.world.borrow().watched.contains(&id) {
                self.lua.fire(id, n, &a);
            }
        }
        let respawn = {
            let mut w = self.world.borrow_mut();
            match &mut w.respawn {
                Some(t) => {
                    *t -= dt;
                    *t <= 0.0
                }
                None => false,
            }
        };
        if respawn {
            self.spawn_character();
        }
    }

    fn process_input(&mut self) {
        let events = std::mem::take(&mut self.world.borrow_mut().input.queue);
        self.world.borrow_mut().over_ui_scroll = false;
        let mut expanded = vec![];
        for e in events {
            if e == InputEvent::Blur {
                let w = self.world.borrow();
                expanded.extend(w.input.down.iter().map(|k| InputEvent::Key(k, false)));
                expanded.extend((1..4).filter(|b| w.input.mouse_down[*b as usize]).map(|b| InputEvent::Mouse(b, false)));
            } else {
                expanded.push(e);
            }
        }
        let mut moved = false;
        for e in expanded {
            let mut fires: Vec<Fire> = vec![];
            let mut notify = None;
            {
                let mut g = self.world.borrow_mut();
                let w = &mut *g;
                if !w.input.apply(&e) {
                    continue;
                }
                let pos = w.input.mouse;
                match &e {
                    InputEvent::Mouse(b, down) => {
                        let processed = mouse_button(w, *b, *down, &mut fires);
                        let t = ["MouseButton1", "MouseButton2", "MouseButton3"][(*b as usize).clamp(1, 3) - 1];
                        notify = Some((if *down { "InputBegan" } else { "InputEnded" }, t, "Unknown", pos.extend(0.0), processed));
                    }
                    InputEvent::Key(k, down) => {
                        let typing = w.focus.is_some();
                        if let (Some(f), true) = (w.focus, *down) {
                            type_key(w, f, k, &mut fires);
                        }
                        notify = Some((if *down { "InputBegan" } else { "InputEnded" }, "Keyboard", *k, pos.extend(0.0), typing));
                    }
                    InputEvent::Text(t) => {
                        if let Some(f) = w.focus {
                            let clean: String = t.chars().filter(|c| !c.is_control()).collect();
                            let s = w.dom.get(f).map(|i| i.str(P::Text)).unwrap_or_default();
                            if !clean.is_empty() && s.len() < 4000 {
                                let _ = w.dom.set(f, P::Text, Value::str(&format!("{s}{clean}")));
                            }
                        }
                    }
                    InputEvent::Move(_) => {
                        moved = true;
                        notify = Some(("InputChanged", "MouseMovement", "Unknown", pos.extend(0.0), false));
                    }
                    InputEvent::Wheel(d) => {
                        let over = scroll(w, *d);
                        w.over_ui_scroll |= over;
                        notify = Some(("InputChanged", "MouseWheel", "Unknown", pos.extend(*d), over));
                    }
                    _ => {}
                }
            }
            for (id, n, a) in fires {
                self.lua.fire(id, n, &a);
            }
            if let Some((ev, ty, key, pos, processed)) = notify {
                self.lua.input(ev, ty, key, pos, processed);
            }
        }
        let _ = moved;
        self.hover();
    }

    fn hover(&mut self) {
        let mut fires: Vec<Fire> = vec![];
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            let p = w.input.mouse;
            let over = if w.input.lock_center { None } else { top_node(w, p) };
            if over != w.hover {
                if let Some(o) = w.hover.filter(|o| w.dom.exists(*o)) {
                    fires.push((o, "MouseLeave", vec![]));
                }
                if let Some(n) = over {
                    fires.push((n, "MouseEnter", vec![]));
                }
                w.hover = over;
            }
            let any = w.active.is_some_and(|s| w.dom.find_deep(s, "ClickDetector").is_some());
            let part = if any && over.is_none() { detector_under_mouse(w) } else { None };
            if part != w.hover_part {
                let pl = Value::Ref(w.local_player());
                if let Some(o) = w.hover_part.filter(|o| w.dom.exists(*o)) {
                    fires.push((o, "MouseHoverLeave", vec![pl.clone()]));
                }
                if let Some(n) = part {
                    fires.push((n, "MouseHoverEnter", vec![pl]));
                }
                w.hover_part = part;
            }
        }
        for (id, n, a) in fires {
            self.lua.fire(id, n, &a);
        }
    }
    /// A ClickDetector is under the cursor (frontends show a hand).
    pub fn pointing(&self) -> bool {
        let w = self.world.borrow();
        w.hover_part.is_some() || w.hover.and_then(|h| w.dom.get(h)).is_some_and(|i| i.is_a("TextButton") || i.is_a("ImageButton"))
    }

    fn prompts(&mut self, dt: f32) {
        let mut fires: Vec<Fire> = vec![];
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            let root = w.local_character().and_then(|c| w.dom.find(c, "HumanoidRootPart"));
            let pos = root.and_then(|r| w.dom.get(r)).map(|r| r.vec3(P::Position));
            let mut best: Option<(f32, Id)> = None;
            if let (Some(pos), Some(s)) = (pos, w.active) {
                w.dom.walk(s, &mut |id, i| {
                    if i.is_a("ProximityPrompt") && i.bool(P::Enabled) {
                        if let Some(c) = i.parent.and_then(|p| w.dom.world_cframe(p)) {
                            let d = (c.pos - pos).length();
                            if d <= i.num(P::MaxActivationDistance) && best.is_none_or(|b| d < b.0) {
                                best = Some((d, id));
                            }
                        }
                    }
                });
            }
            let now = best.map(|b| b.1);
            let was = w.prompt.map(|p| p.0);
            if now != was {
                if let Some(o) = was.filter(|o| w.dom.exists(*o)) {
                    fires.push((o, "PromptHidden", vec![]));
                }
                if let Some(n) = now {
                    fires.push((n, "PromptShown", vec![]));
                }
                w.prompt = now.map(|n| (n, 0.0));
            }
            if let Some((id, held)) = w.prompt {
                let i = w.dom.get(id).unwrap();
                let key = i.en(P::KeyCode);
                let need = i.num(P::HoldDuration);
                if !w.input.down.contains(key) || w.focus.is_some() {
                    w.prompt_used = false;
                    w.prompt = Some((id, 0.0));
                } else if !w.prompt_used {
                    let held = held + dt;
                    w.prompt = Some((id, held));
                    if held >= need {
                        w.prompt_used = true;
                        w.prompt = Some((id, 0.0));
                        fires.push((id, "Triggered", vec![Value::Ref(w.local_player())]));
                    }
                }
            }
        }
        for (id, n, a) in fires {
            self.lua.fire(id, n, &a);
        }
        self.flush();
    }

    fn sounds(&mut self, dt: f32) {
        let mut ended = vec![];
        {
            let mut g = self.world.borrow_mut();
            let w = &mut *g;
            for (id, c) in std::mem::take(&mut w.sound_cmds) {
                match c {
                    SoundCmd::Play => {
                        w.sounds.remove(&id);
                        w.audio.stop(id.to_u64());
                        let _ = w.dom.set(id, P::Playing, Value::Bool(true));
                    }
                    SoundCmd::Resume => {
                        let _ = w.dom.set(id, P::Playing, Value::Bool(true));
                    }
                    SoundCmd::Stop | SoundCmd::Pause => {
                        if c == SoundCmd::Stop {
                            w.sounds.remove(&id);
                        }
                        w.audio.stop(id.to_u64());
                        let _ = w.dom.set(id, P::Playing, Value::Bool(false));
                    }
                }
            }
            let mut list = vec![];
            let mut visit = |id: Id, i: &crate::dom::Instance| {
                if i.is_a("Sound") {
                    list.push(id);
                }
            };
            if let Some(s) = w.active {
                w.dom.walk(s, &mut visit);
            }
            w.dom.walk(w.dom.global, &mut visit);
            let ear = w.camera().and_then(|c| w.dom.get(c)).map(|c| c.cframe()).unwrap_or(CFrame::IDENTITY);
            for id in list {
                let i = w.dom.get(id).unwrap();
                let key = id.to_u64();
                if !i.bool(P::Playing) {
                    if w.sounds.contains_key(&id) {
                        w.audio.stop(key);
                    }
                    continue;
                }
                let (speed, looped, vol) = (i.num(P::PlaybackSpeed).max(0.05), i.bool(P::Looped), i.num(P::Volume).max(0.0));
                let (near, far) = (i.num(P::RollOffMinDistance), i.num(P::RollOffMaxDistance));
                let sid = i.str(P::SoundId);
                let at = i.parent.filter(|p| w.dom.get(*p).is_some_and(|p| p.is_a("BasePart") || p.is_a("Attachment")));
                let at = at.and_then(|p| w.dom.world_cframe(p));
                let Some(clip) = w.audio.clip(&sid) else {
                    let _ = w.dom.set(id, P::Playing, Value::Bool(false));
                    continue;
                };
                // Also replays after Pause, but not in the last moments of a sound that just ended.
                let t = w.sounds.get(&id).map(|s| s.time);
                let fresh = t.is_none_or(|t| !w.audio.has(key) && (looped || t < clip.seconds() - 0.15));
                let st = w.sounds.entry(id).or_insert(SoundState { time: 0.0 });
                if fresh {
                    w.audio.play(key, clip.clone(), st.time, looped);
                }
                let mut gain = [vol; 2];
                if let Some(c) = at {
                    let rel = c.pos - ear.pos;
                    let d = rel.length();
                    let fade = (1.0 - (d - near) / (far - near).max(0.1)).clamp(0.0, 1.0).powi(2);
                    let pan = rel.normalize_or_zero().dot(ear.right()) * (d / 4.0).min(1.0) * 0.7;
                    gain = [vol * fade * (1.0 - pan.max(0.0)), vol * fade * (1.0 + pan.min(0.0))];
                }
                w.audio.update(key, gain, speed, looped);
                st.time += dt * speed;
                let len = clip.seconds();
                if st.time >= len {
                    if looped {
                        st.time %= len.max(0.01);
                    } else {
                        w.sounds.remove(&id);
                        let _ = w.dom.set(id, P::Playing, Value::Bool(false));
                        ended.push(id);
                    }
                }
            }
        }
        for id in ended {
            self.lua.fire(id, "Ended", &[]);
        }
        self.flush();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Ok(mut w) = self.world.try_borrow_mut() {
            w.audio.stop_all();
            if w.saves_dirty {
                w.write_saves();
            }
        }
    }
}

fn runnable(dom: &Dom, id: Id) -> bool {
    dom.get(id).is_some_and(|i| i.is_a("Script") && i.bool(P::Enabled))
}

fn is_button(w: &World, id: Id) -> bool {
    w.dom.get(id).is_some_and(|i| i.is_a("TextButton") || i.is_a("ImageButton"))
}
/// Topmost UI element that takes mouse input at a point.
fn top_node(w: &World, p: Vec2) -> Option<Id> {
    w.nodes
        .iter()
        .rev()
        .find(|n| {
            n.hit(p) && w.dom.get(n.id).is_some_and(|i| i.is_a("TextButton") || i.is_a("ImageButton") || i.is_a("TextBox") || i.bool(P::Active))
        })
        .map(|n| n.id)
}
fn detector_under_mouse(w: &World) -> Option<Id> {
    let h = w.mouse_hit()?;
    let from = w
        .local_character()
        .and_then(|c| w.dom.find(c, "HumanoidRootPart"))
        .or(w.camera())
        .and_then(|c| w.dom.get(c))
        .map(|i| i.vec3(P::Position))?;
    // A detector in the part, or in the model around it.
    let mut cur = Some(h.id);
    while let Some(c) = cur {
        let i = w.dom.get(c)?;
        if i.is_a("Scene") {
            return None;
        }
        if let Some(d) = w.dom.find_class(c, "ClickDetector") {
            let di = w.dom.get(d)?;
            return (di.bool(P::Enabled) && (h.pos - from).length() <= di.num(P::MaxActivationDistance)).then_some(d);
        }
        cur = i.parent;
    }
    None
}

fn mouse_button(w: &mut World, b: u8, down: bool, fires: &mut Vec<Fire>) -> bool {
    let p = w.input.mouse;
    w.refresh_ui();
    let over = if w.input.lock_center { None } else { top_node(w, p) };
    if down && b == 1 {
        let boxed = over.filter(|o| w.dom.get(*o).unwrap().is_a("TextBox"));
        if w.focus != boxed {
            if let Some(f) = w.focus.take().filter(|f| w.dom.exists(*f)) {
                fires.push((f, "FocusLost", vec![Value::Bool(false)]));
            }
            if let Some(n) = boxed {
                focus_box(w, n);
                fires.push((n, "Focused", vec![]));
            }
        }
    }
    if let Some(o) = over {
        if b == 1 && is_button(w, o) {
            if down {
                w.gui_down = Some(o);
                fires.push((o, "MouseButton1Down", vec![]));
            } else {
                fires.push((o, "MouseButton1Up", vec![]));
                if w.gui_down == Some(o) {
                    fires.push((o, "Activated", vec![]));
                    fires.push((o, "MouseButton1Click", vec![]));
                }
            }
        } else if b == 2 && !down && is_button(w, o) {
            fires.push((o, "MouseButton2Click", vec![]));
        }
    } else if down && b < 3 {
        if let Some(d) = detector_under_mouse(w) {
            let pl = Value::Ref(w.local_player());
            fires.push((d, if b == 1 { "MouseClick" } else { "RightMouseClick" }, vec![pl]));
        }
    }
    if b == 1 && !down {
        w.gui_down = None;
    }
    over.is_some()
}
pub fn focus_box(w: &mut World, id: Id) {
    w.focus = Some(id);
    if w.dom.get(id).is_some_and(|i| i.bool(P::ClearTextOnFocus)) {
        let _ = w.dom.set(id, P::Text, Value::str(""));
    }
}
fn type_key(w: &mut World, f: Id, key: &str, fires: &mut Vec<Fire>) {
    let Some(i) = w.dom.get(f) else {
        w.focus = None;
        return;
    };
    match key {
        "Backspace" => {
            let mut s = i.str(P::Text).to_string();
            s.pop();
            let _ = w.dom.set(f, P::Text, Value::str(&s));
        }
        "Return" | "Escape" => {
            w.focus = None;
            fires.push((f, "FocusLost", vec![Value::Bool(key == "Return")]));
        }
        _ => {}
    }
}
fn scroll(w: &mut World, d: f32) -> bool {
    let p = w.input.mouse;
    let Some(n) = w.nodes.iter().rev().find(|n| n.hit(p) && w.dom.get(n.id).is_some_and(|i| i.is_a("ScrollingFrame"))).cloned()
    else {
        return top_node(w, p).is_some();
    };
    let i = w.dom.get(n.id).unwrap();
    let max = ui::canvas_of(i, n.rect.size, n.scale) - n.rect.size;
    let cur = i.vec2(P::CanvasPosition);
    let to = (cur - Vec2::Y * d * 60.0).clamp(Vec2::ZERO, max.max(Vec2::ZERO));
    let _ = w.dom.set(n.id, P::CanvasPosition, Value::Vec2(to));
    w.refresh_ui();
    true
}

/// Tags present in the tree, for editor completion.
pub fn all_tags(dom: &Dom) -> BTreeSet<String> {
    let mut t = BTreeSet::new();
    dom.walk(dom.root, &mut |_, i| t.extend(i.tags.iter().cloned()));
    t
}
