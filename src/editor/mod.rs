//! The editor: scene tree, properties, viewport, scripts and play testing.
pub mod bottom;
mod dialogs;
mod explorer;
pub mod home;
pub mod prefs;
mod props;
mod script;
pub mod agent;
pub mod theme;
pub mod timeline;
mod viewport;
pub mod window;
pub use dialogs::{file_name, game_path, runtime};

use crate::dom::{Dom, Id};
use crate::engine::{Engine, Level, LogLine, Options};
use crate::particles::Particles;
use crate::project::{tree_from_json, tree_to_json, Project};
use crate::render::{gpu::Gpu, Frame, Quality, Renderer};
use crate::schema::{class, P};
use crate::types::*;
use anyhow::Result;
use egui::{Key, Modifiers, TextureId};
use glam::{Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Everything an undo step restores.
#[derive(Clone)]
struct Snap {
    dom: Dom,
    settings: crate::project::Settings,
    scene: Id,
    sel: Vec<Id>,
}
pub struct Play {
    pub engine: Engine,
    pub paused: bool,
    /// The game receives keyboard and mouse.
    pub focused: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Scene,
    Script(Id),
}
#[derive(Clone, Copy)]
pub struct FlyCam {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}
impl FlyCam {
    pub fn cframe(&self) -> CFrame {
        CFrame::new(self.pos, euler_to_quat(Vec3::new(self.pitch, self.yaw, 0.0)))
    }
}
/// A file dragged out of the asset list.
#[derive(Clone)]
pub struct DragAsset(pub String);
#[derive(Clone)]
pub struct DragNodes(pub Vec<Id>);

pub struct Editor {
    /// While playing, `project.dom` keeps the design; otherwise it is stale and `cur` is the truth.
    pub project: Project,
    pub folder: PathBuf,
    /// The tree every panel shows: the design, or the running game's while playing.
    pub cur: Dom,
    pub scene: Id,
    pub sel: Vec<Id>,
    pub play: Option<Play>,
    pub tab: Tab,
    pub scripts: Vec<Id>,
    pub tool: Tool,
    pub local_axes: bool,
    pub snap: bool,
    pub snap_move: f32,
    pub snap_turn: f32,
    pub show_ui: bool,
    pub show_grid: bool,
    pub cam: FlyCam,
    pub prefs: prefs::Prefs,
    pub log: Vec<LogLine>,
    pub dirty: bool,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// What the last undo step was for, so one long drag is one step.
    last_edit: (String, f64),
    now: f64,
    clip: Vec<serde_json::Value>,
    saved_cams: HashMap<String, FlyCam>,
    particles: Particles,
    time: f64,
    ex: explorer::State,
    vp: viewport::State,
    sc: script::State,
    pub bot: bottom::State,
    pub tl: timeline::State,
    dlg: dialogs::State,
    /// Things only the window can do.
    pub quit: bool,
    pub open_other: Option<PathBuf>,
    /// A save went through since the window last looked.
    pub just_saved: bool,
    last_save: f64,
    /// The interface size that is in effect, to tell a changed setting from Ctrl and plus.
    zoom: f32,
    status: Option<(String, f64)>,
}

impl Editor {
    pub fn open(folder: PathBuf) -> Result<Editor> {
        let (project, warn) = Project::open(&folder)?;
        let folder = project.files.dir().map(|d| d.to_path_buf()).unwrap_or(folder);
        let scene = project.start_scene().unwrap_or(project.dom.scenes);
        let mut e = Editor {
            cur: project.dom.clone(),
            project,
            folder,
            scene,
            sel: vec![],
            play: None,
            tab: Tab::Scene,
            scripts: vec![],
            tool: Tool::Select,
            local_axes: false,
            snap: true,
            snap_move: 1.0,
            snap_turn: 15.0,
            show_ui: true,
            show_grid: true,
            cam: FlyCam { pos: Vec3::new(0.0, 14.0, 32.0), yaw: 0.0, pitch: -18.0 },
            prefs: Default::default(),
            log: vec![],
            dirty: false,
            undo: vec![],
            redo: vec![],
            last_edit: (String::new(), 0.0),
            now: 0.0,
            clip: vec![],
            saved_cams: HashMap::new(),
            particles: Particles::default(),
            time: 0.0,
            ex: Default::default(),
            vp: Default::default(),
            sc: Default::default(),
            bot: Default::default(),
            tl: Default::default(),
            dlg: Default::default(),
            quit: false,
            open_other: None,
            just_saved: false,
            last_save: 0.0,
            zoom: 1.0,
            status: None,
        };
        for w in warn {
            e.say(Level::Warn, w);
        }
        e.look_from_camera();
        Ok(e)
    }
    fn say(&mut self, level: Level, text: impl Into<String>) {
        self.log.push(LogLine { level, text: text.into(), script: None });
    }
    /// Takes over the user's preferences when a project opens.
    pub fn use_prefs(&mut self, p: prefs::Prefs) {
        (self.snap, self.snap_move, self.snap_turn, self.show_grid) = (p.snap, p.snap_move, p.snap_turn, p.grid);
        self.zoom = p.ui_scale;
        self.prefs = p;
    }
    /// Applies preferences that changed and remembers what the toolbar and keyboard changed.
    fn sync_prefs(&mut self, ctx: &egui::Context) {
        if ctx.style().visuals.dark_mode == self.prefs.light {
            theme::apply(ctx, !self.prefs.light);
        }
        if self.prefs.ui_scale != self.zoom {
            ctx.set_zoom_factor(self.prefs.ui_scale);
        } else if ctx.zoom_factor() != self.zoom && ctx.cumulative_pass_nr() > 1 {
            self.prefs.ui_scale = ctx.zoom_factor();
        }
        self.zoom = self.prefs.ui_scale;
        let p = &mut self.prefs;
        (p.snap, p.snap_move, p.snap_turn, p.grid) = (self.snap, self.snap_move, self.snap_turn, self.show_grid);
        let due = p.autosave > 0 && self.now - self.last_save > p.autosave as f64 * 60.0;
        if due && !self.playing() {
            self.last_save = self.now;
            if self.dirty {
                self.save();
            }
        }
    }
    fn toast(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), self.now + 4.0));
    }
    /// Starts the view where the scene's own camera is.
    fn look_from_camera(&mut self) {
        let name = self.name(self.scene);
        if let Some(c) = self.saved_cams.get(&name) {
            self.cam = *c;
        } else if let Some(c) = self.cur.find_class(self.scene, "Camera").and_then(|c| self.cur.get(c)) {
            let r = c.vec3(P::Rotation);
            self.cam = FlyCam { pos: c.vec3(P::Position), yaw: r.y, pitch: r.x.clamp(-89.0, 89.0) };
        }
    }
    pub fn name(&self, id: Id) -> String {
        self.cur.get(id).map(|i| i.name.to_string()).unwrap_or_default()
    }
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    // ---- undo ----
    fn snap_now(&self) -> Snap {
        Snap { dom: self.clean(), settings: self.project.settings.clone(), scene: self.scene, sel: self.sel.clone() }
    }
    /// Call before changing anything. Edits with the same key in quick succession share one step.
    pub fn mark(&mut self, key: &str) {
        if self.playing() {
            return;
        }
        self.dirty = true;
        let same = !key.is_empty() && self.last_edit.0 == key && self.now - self.last_edit.1 < 1.0;
        self.last_edit = (key.to_string(), self.now);
        if !same {
            let s = self.snap_now();
            self.undo.push(s);
            if self.undo.len() > 150 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }
    fn restore(&mut self, s: Snap) {
        self.cur = s.dom;
        self.forget_pose();
        self.project.settings = s.settings;
        self.sel = s.sel;
        self.scene = if self.cur.exists(s.scene) { s.scene } else { self.cur.children(self.cur.scenes).first().copied().unwrap_or(s.scene) };
        self.last_edit = (String::new(), 0.0);
        self.dirty = true;
        self.tidy();
    }
    pub fn undo(&mut self) {
        if self.playing() {
            return;
        }
        if let Some(s) = self.undo.pop() {
            let now = self.snap_now();
            self.redo.push(now);
            self.restore(s);
        }
    }
    pub fn redo(&mut self) {
        if self.playing() {
            return;
        }
        if let Some(s) = self.redo.pop() {
            let now = self.snap_now();
            self.undo.push(now);
            self.restore(s);
        }
    }
    /// Drops references to objects that no longer exist.
    fn tidy(&mut self) {
        let d = &self.cur;
        self.sel.retain(|s| d.exists(*s));
        if !self.playing() {
            self.scripts.retain(|s| d.exists(*s));
        } else {
            self.scripts.retain(|s| self.project.dom.exists(*s));
        }
        if let Tab::Script(s) = self.tab {
            if !self.scripts.contains(&s) {
                self.tab = Tab::Scene;
            }
        }
        if !d.exists(self.scene) {
            self.scene = d.children(d.scenes).first().copied().unwrap_or(d.scenes);
        }
    }

    // ---- structure ----
    pub fn is_fixed(&self, id: Id) -> bool {
        let d = &self.cur;
        [d.root, d.scenes, d.storage, d.global, d.players].contains(&id) || d.get(id).is_none_or(|i| i.parent == Some(d.players))
    }
    pub fn set(&mut self, id: Id, p: P, v: Value) {
        if let Err(e) = self.cur.set(id, p, v) {
            self.say(Level::Error, e);
        }
    }
    fn free_name(&self, parent: Id, base: &str) -> String {
        if self.cur.find(parent, base).is_none() {
            return base.to_string();
        }
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
        let stem = if stem.is_empty() { base } else { stem };
        (2..).map(|n| format!("{stem}{n}")).find(|n| self.cur.find(parent, n).is_none()).unwrap()
    }
    /// Where a new object goes: inside the selection when that makes sense, else the scene.
    fn insert_parent(&self, cls: &str) -> Id {
        let c = class(cls).unwrap();
        if c.is_a("Scene") {
            return self.cur.scenes;
        }
        let Some(s) = self.sel.last().copied().filter(|s| self.cur.exists(*s)) else { return self.scene };
        let i = self.cur.get(s).unwrap();
        let up = |ok: &dyn Fn(&crate::dom::Instance) -> bool| {
            let mut at = Some(s);
            while let Some(a) = at {
                let i = self.cur.get(a).unwrap();
                if ok(i) {
                    return a;
                }
                at = i.parent.filter(|p| *p != self.cur.scenes && *p != self.cur.root);
            }
            self.scene
        };
        let holder = |i: &crate::dom::Instance| matches!(i.class.name, "Folder" | "Model" | "Scene" | "Storage" | "Global");
        if c.is_a("BasePart") || matches!(cls, "Model" | "Folder" | "Camera" | "ScreenGui" | "Lighting") {
            up(&holder)
        } else if c.is_a("GuiObject") {
            if i.is_a("BasePart") {
                return s;
            }
            up(&|i| i.is_a("GuiObject") || i.is_a("LayerCollector") || holder(i))
        } else if cls.starts_with("UI") {
            up(&|i| i.is_a("GuiObject") || i.is_a("LayerCollector") || holder(i))
        } else if i.is_a("LuaSourceContainer") {
            i.parent.unwrap_or(self.scene)
        } else if self.is_fixed(s) && s != self.cur.storage && s != self.cur.global {
            self.scene
        } else {
            s
        }
    }
    pub fn insert(&mut self, cls: &str, parent: Option<Id>) -> Id {
        self.mark("");
        if cls == "Character" {
            return self.insert_character(parent);
        }
        let parent = parent.unwrap_or_else(|| self.insert_parent(cls));
        let name = self.free_name(parent, cls);
        let id = self.cur.add(cls, &name, parent);
        let c = class(cls).unwrap();
        if c.is_a("BasePart") {
            let size = if cls == "Part" { Vec3::splat(4.0) } else { self.cur.get(id).unwrap().vec3(P::Size) };
            let at = self.drop_point(size);
            self.set(id, P::Size, Value::Vec3(size));
            self.set(id, P::Position, Value::Vec3(at));
            self.set(id, P::Anchored, Value::Bool(true));
        }
        if c.is_a("LuaSourceContainer") {
            let src = match cls {
                "ModuleScript" => "local module = {}\n\nfunction module.hello()\n    print(\"Hello from the module\")\nend\n\nreturn module\n".to_string(),
                _ => {
                    let what = self.cur.get(parent).map(|p| p.class.name.to_lowercase()).unwrap_or_default();
                    format!("-- Runs when the scene starts. script.Parent is the {what} this script lives in.\nlocal {what} = script.Parent\n\n")
                }
            };
            self.set(id, P::Source, Value::str(&src));
            self.open_script(id, None);
        }
        if c.is_a("GuiObject") {
            self.show_ui = true;
            let on_part = self.cur.get(parent).is_some_and(|p| p.is_a("BasePart"));
            if !on_part && self.cur.get(parent).is_some_and(|p| matches!(p.class.name, "Scene" | "ScreenGui")) {
                self.set(id, P::AnchorPoint, Value::Vec2(Vec2::splat(0.5)));
                self.set(id, P::Position, Value::UDim2(UDim2::new(0.5, 0.0, 0.5, 0.0)));
            }
        }
        self.sel = vec![id];
        self.ex.reveal = Some(id);
        id
    }
    /// A character like the player's, to animate or to control with a script.
    fn insert_character(&mut self, parent: Option<Id>) -> Id {
        let parent = parent.unwrap_or_else(|| self.insert_parent("Model"));
        let at = self.drop_point(Vec3::new(2.0, 5.1, 2.0));
        let n = self.free_name(parent, "Character");
        let id = crate::character::build_default(&mut self.cur, &n);
        self.cur.pivot_to(id, CFrame::new(at, glam::Quat::IDENTITY));
        let _ = self.cur.set_parent(id, Some(parent));
        self.sel = vec![id];
        self.ex.reveal = Some(id);
        id
    }
    /// Selected objects without those inside another selected object, and without the fixed services.
    fn roots(&self) -> Vec<Id> {
        let s: Vec<Id> = self.sel.iter().copied().filter(|s| self.cur.exists(*s) && !self.is_fixed(*s)).collect();
        s.iter().copied().filter(|a| !s.iter().any(|b| a != b && self.cur.is_descendant(*a, *b))).collect()
    }
    pub fn delete(&mut self) {
        let r = self.roots();
        if r.is_empty() {
            return;
        }
        let scenes = self.cur.children(self.cur.scenes).len();
        if r.iter().filter(|i| self.cur.get(**i).unwrap().is_a("Scene")).count() >= scenes {
            self.toast("A project needs at least one scene");
            return;
        }
        self.mark("");
        for i in r {
            self.cur.destroy(i);
        }
        self.tidy();
    }
    pub fn duplicate(&mut self) {
        self.unpose();
        let r = self.roots();
        if r.is_empty() {
            return;
        }
        self.mark("");
        self.sel = r
            .into_iter()
            .filter_map(|i| {
                let parent = self.cur.get(i)?.parent?;
                let n = self.free_name(parent, &self.name(i));
                let at = self.cur.children(parent).iter().position(|c| *c == i).unwrap_or(0) + 1;
                let c = self.cur.clone_tree(i)?;
                self.set(c, P::Name, Value::str(&n));
                let _ = self.cur.set_parent_at(c, Some(parent), at);
                Some(c)
            })
            .collect();
        self.ex.reveal = self.sel.last().copied();
    }
    pub fn copy(&mut self) {
        self.unpose();
        self.clip = self.roots().iter().map(|i| tree_to_json(&self.cur, *i)).collect();
    }
    pub fn paste(&mut self, into: Option<Id>) {
        if self.clip.is_empty() {
            return;
        }
        self.mark("");
        let mut out = vec![];
        for j in self.clip.clone() {
            let cls = j["Class"].as_str().unwrap_or("Folder").to_string();
            let mut w = vec![];
            if let Ok(id) = tree_from_json(&mut self.cur, &j, &mut w) {
                let parent = into.unwrap_or_else(|| {
                    // Pasting with the original still selected means "next to it", not "inside it".
                    let s = self.sel.last().copied().filter(|s| self.cur.exists(*s) && !self.is_fixed(*s));
                    let same = s.filter(|s| self.cur.get(*s).unwrap().class.name == cls);
                    same.and_then(|s| self.cur.get(s).unwrap().parent).unwrap_or_else(|| self.insert_parent(&cls))
                });
                let n = self.free_name(parent, &self.name(id));
                self.set(id, P::Name, Value::str(&n));
                let _ = self.cur.set_parent(id, Some(parent));
                out.push(id);
            }
        }
        self.sel = out;
        self.ex.reveal = self.sel.last().copied();
    }
    pub fn group(&mut self) {
        let r = self.roots();
        let Some(parent) = r.first().and_then(|f| self.cur.get(*f)).and_then(|i| i.parent).filter(|p| *p != self.cur.scenes) else { return };
        self.mark("");
        let gui = r.iter().all(|i| self.cur.get(*i).unwrap().is_a("GuiObject"));
        let n = self.free_name(parent, if gui { "Frame" } else { "Model" });
        let m = self.cur.add(if gui { "Frame" } else { "Model" }, &n, parent);
        if gui {
            // The new frame covers the same area, so nothing moves.
            self.set(m, P::Size, Value::UDim2(UDim2::new(1.0, 0.0, 1.0, 0.0)));
            self.set(m, P::BackgroundTransparency, Value::Num(1.0));
        }
        for i in r {
            let _ = self.cur.set_parent(i, Some(m));
        }
        self.sel = vec![m];
        self.ex.reveal = Some(m);
    }
    pub fn ungroup(&mut self) {
        let r = self.roots();
        let Some(m) = r.first().copied().filter(|m| matches!(self.cur.get(*m).unwrap().class.name, "Model" | "Folder")) else { return };
        self.mark("");
        let parent = self.cur.get(m).unwrap().parent;
        let kids = self.cur.children(m).to_vec();
        for k in &kids {
            let _ = self.cur.set_parent(*k, parent);
        }
        self.cur.destroy(m);
        self.sel = kids;
    }
    pub fn move_into(&mut self, ids: &[Id], parent: Id, at: Option<usize>) {
        let ids: Vec<Id> = ids.iter().copied().filter(|i| *i != parent && self.cur.exists(*i) && !self.is_fixed(*i) && !self.cur.is_descendant(parent, *i)).collect();
        if ids.is_empty() {
            return;
        }
        let scene = |i: Id| self.cur.get(i).unwrap().is_a("Scene");
        if ids.iter().any(|i| scene(*i) != (parent == self.cur.scenes)) {
            self.toast("Scenes live directly under Scenes, and everything else inside a scene");
            return;
        }
        self.mark("");
        for (k, i) in ids.iter().enumerate() {
            let r = match at {
                Some(a) => self.cur.set_parent_at(*i, Some(parent), a + k),
                None => self.cur.set_parent(*i, Some(parent)),
            };
            if let Err(e) = r {
                self.say(Level::Error, e);
            }
        }
    }
    pub fn open_scene(&mut self, s: Id) {
        if s == self.scene || self.playing() {
            return;
        }
        self.unpose();
        let n = self.name(self.scene);
        self.saved_cams.insert(n, self.cam);
        self.scene = s;
        self.sel.clear();
        self.tab = Tab::Scene;
        self.look_from_camera();
    }
    pub fn open_script(&mut self, id: Id, line: Option<u32>) {
        // Tabs always show the saved script, not the running copy of it.
        let mut id = id;
        if self.playing() {
            let p = self.cur.path(id);
            match find_script(&self.project.dom, &p) {
                Some(i) => id = i,
                None => return self.toast("This script was made by the running game"),
            }
        }
        if !self.scripts.contains(&id) {
            self.scripts.push(id);
        }
        self.tab = Tab::Script(id);
        self.sc.jump = line.map(|l| (id, l));
        self.sc.want_focus = true;
    }
    /// Finds a script from a path such as `Scenes.Scene1.Lamp.Script`.
    pub fn by_path(&self, path: &str) -> Option<Id> {
        find_script(&self.cur, path)
    }

    // ---- saving, playing ----
    pub fn save(&mut self) -> bool {
        self.unpose();
        let live = self.playing();
        if !live {
            std::mem::swap(&mut self.project.dom, &mut self.cur);
        }
        let r = self.project.save();
        if !live {
            std::mem::swap(&mut self.project.dom, &mut self.cur);
        }
        match r {
            Ok(()) => {
                self.dirty = false;
                self.just_saved = true;
                self.last_save = self.now;
                self.toast("Saved");
                true
            }
            Err(e) => {
                self.say(Level::Error, format!("Saving failed: {e:#}"));
                self.toast("Saving failed, see Output");
                false
            }
        }
    }
    pub fn start(&mut self, from_menu: bool) {
        if self.playing() {
            return;
        }
        if self.prefs.save_on_play && self.dirty && !self.save() {
            return;
        }
        if self.prefs.clear_output {
            self.log.clear();
        }
        self.unpose();
        let scene = self.name(self.scene);
        self.project.dom = std::mem::take(&mut self.cur);
        let o = Options { audio: true, studio: true, save_dir: crate::app::player::save_dir(), scene: (!from_menu).then_some(scene) };
        match Engine::new(&self.project, o) {
            Ok(engine) => {
                self.play = Some(Play { engine, paused: false, focused: true });
                self.tab = Tab::Scene;
                self.vp.grab_focus = true;
            }
            Err(e) => {
                self.cur = std::mem::take(&mut self.project.dom);
                self.say(Level::Error, format!("Could not start: {e:#}"));
            }
        }
    }
    pub fn stop(&mut self) {
        if self.play.take().is_some() {
            self.cur = std::mem::take(&mut self.project.dom);
            self.tidy();
        }
    }
    /// The live tree belongs to the running game; panels borrow it for the length of one UI pass.
    fn swap_live(&mut self) {
        if let Some(p) = &self.play {
            std::mem::swap(&mut p.engine.world.borrow_mut().dom, &mut self.cur);
        }
    }

    // ---- frame ----
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.wants_keyboard_input();
        let game = self.play.as_ref().is_some_and(|p| p.focused && !p.paused);
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let (none, cmd, cmd_shift) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT);
        if hit(Modifiers::SHIFT, Key::F5) {
            self.stop();
        }
        if hit(none, Key::F5) {
            if self.playing() { self.stop() } else { self.start(false) }
        }
        if hit(none, Key::F6) {
            if let Some(p) = &mut self.play {
                p.paused = !p.paused;
            }
        }
        if hit(cmd, Key::S) {
            self.save();
        }
        if typing || game {
            return;
        }
        if hit(cmd_shift, Key::Z) || hit(cmd, Key::Y) {
            self.redo();
        }
        if hit(cmd, Key::Z) {
            self.undo();
        }
        if matches!(self.tab, Tab::Script(_)) {
            return;
        }
        if self.tl.hot {
            self.timeline_keys(ctx);
        }
        if hit(cmd_shift, Key::G) {
            self.ungroup();
        }
        if hit(cmd, Key::G) {
            self.group();
        }
        if hit(cmd, Key::D) {
            self.duplicate();
        }
        // Copy and paste arrive as events of their own.
        let (c, x, v) = ctx.input(|i| {
            let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
            (has(|e| matches!(e, egui::Event::Copy)), has(|e| matches!(e, egui::Event::Cut)), has(|e| matches!(e, egui::Event::Paste(_))))
        });
        if c || x {
            self.copy();
            // Keeps the system clipboard non-empty, otherwise no paste event arrives.
            ctx.copy_text(self.clip.iter().map(|j| j["Name"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(", "));
        }
        if x {
            self.delete();
        }
        if v || hit(cmd, Key::V) {
            self.paste(None);
        }
        if hit(none, Key::Delete) || hit(none, Key::Backspace) {
            self.delete();
        }
        if hit(none, Key::F2) {
            self.ex.rename = self.sel.last().copied().filter(|s| !self.is_fixed(*s)).map(|s| (s, self.name(s), true));
        }
        if hit(none, Key::Escape) {
            self.sel.clear();
        }
        let flying = ctx.input(|i| i.pointer.secondary_down());
        if !flying {
            for (k, t) in [(Key::Num1, Tool::Select), (Key::Num2, Tool::Move), (Key::Num3, Tool::Rotate), (Key::Num4, Tool::Scale)] {
                if hit(none, k) {
                    self.tool = t;
                }
            }
            if hit(none, Key::F) {
                self.frame_selection();
            }
        }
    }

    /// Runs the game and builds the whole window.
    pub fn ui(&mut self, ctx: &egui::Context, dt: f32) {
        self.now = ctx.input(|i| i.time);
        self.time += dt as f64;
        self.sync_prefs(ctx);
        let mut ended = false;
        let cmd = self.bot.run.take();
        if let Some(p) = &mut self.play {
            if let Some(c) = cmd {
                p.engine.lua.eval(&c);
                p.engine.flush();
            }
            if !p.paused {
                p.engine.step(dt);
            }
            self.log.extend(p.engine.take_log());
            ended = p.engine.quit_requested();
            if let Some(a) = p.engine.world.borrow().active {
                self.scene = a;
            }
        } else if matches!(self.tab, Tab::Scene) {
            self.particles.step(&self.cur, self.scene, dt.min(0.1));
        }
        if ended {
            self.stop();
        }
        if self.log.len() > 5000 {
            self.log.drain(..1000);
        }
        self.shortcuts(ctx);
        self.swap_live();
        self.tidy();
        self.top(ctx);
        self.status_bar(ctx);
        let fill = Shades::of(!self.prefs.light);
        let plain = egui::Frame::new().fill(fill.panel);
        egui::SidePanel::left("explorer").resizable(true).default_width(262.0).width_range(180.0..=520.0).frame(plain).show(ctx, |ui| fixed(ui, |ui| self.explorer(ui)));
        egui::SidePanel::right("properties").resizable(true).default_width(344.0).width_range(240.0..=560.0).frame(plain).show(ctx, |ui| fixed(ui, |ui| self.properties(ui)));
        // The timeline keeps a height of its own.
        let (key, tall) = if self.bot.tab == bottom::Tab::Animation { ("timeline", 250.0) } else { ("bottom", 176.0) };
        egui::TopBottomPanel::bottom(key).resizable(true).default_height(tall).height_range(60.0..=600.0).frame(plain).show(ctx, |ui| fixed(ui, |ui| self.bottom(ui)));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(fill.line)).show(ctx, |ui| self.center(ui));
        self.dialogs(ctx);
        self.animate(dt);
        self.swap_live();
        // Buttons that end or start the game act once the trees are back in place.
        if let Some(c) = self.dlg.deferred.take() {
            match c {
                dialogs::Act::Start(menu) => self.start(menu),
                dialogs::Act::Stop => self.stop(),
                dialogs::Act::Save => {
                    self.save();
                }
                dialogs::Act::Undo => self.undo(),
                dialogs::Act::Redo => self.redo(),
            }
        }
    }

    fn center(&mut self, ui: &mut egui::Ui) {
        self.tabs(ui);
        match self.tab {
            Tab::Scene => self.viewport(ui),
            Tab::Script(id) => self.script(ui, id),
        }
    }
    fn tabs(&mut self, ui: &mut egui::Ui) {
        let s = theme::Shades::from(ui);
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 0.0, s.header);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Min)));
        ui.spacing_mut().item_spacing.x = 1.0;
        let mut tabs = vec![(Tab::Scene, self.name(self.scene), self.scene)];
        tabs.extend(self.scripts.iter().filter_map(|i| {
            let d = self.design();
            let p = d.get(*i)?;
            let parent = p.parent.and_then(|p| d.get(p)).map(|p| p.name.to_string()).unwrap_or_default();
            Some((Tab::Script(*i), format!("{parent}.{}", p.name), *i))
        }));
        let mut close = None;
        for (t, label, id) in tabs {
            let on = t == self.tab;
            let g = ui.painter().layout_no_wrap(label, if on { theme::bold(12.5) } else { egui::FontId::proportional(12.5) }, if on { s.text } else { s.dim });
            let closable = t != Tab::Scene;
            let w = g.size().x + 40.0 + if closable { 18.0 } else { 0.0 };
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::click());
            if on {
                ui.painter().rect_filled(r, 0.0, s.panel);
                ui.painter().hline(r.x_range(), r.top() + 1.0, egui::Stroke::new(2.0_f32, theme::ACCENT));
            } else if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, ui.visuals().widgets.hovered.bg_fill);
            }
            if let Some(i) = (if closable { self.design() } else { &self.cur }).get(id) {
                let ic = egui::Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), egui::vec2(14.0, 14.0));
                theme::class_icon(ui.painter(), ic, i.class, &s);
            }
            ui.painter().galley(egui::pos2(r.left() + 30.0, r.center().y - g.size().y * 0.5), g, s.text);
            if closable {
                let x = egui::Rect::from_center_size(egui::pos2(r.right() - 13.0, r.center().y), egui::vec2(15.0, 15.0));
                let c = ui.interact(x, ui.id().with(("close", id.to_u64())), egui::Sense::click());
                theme::glyph(ui.painter(), x.shrink(2.5), theme::Glyph::Close, if c.hovered() { s.text } else { s.dim });
                if c.clicked() || resp.middle_clicked() {
                    close = Some(id);
                    continue;
                }
            }
            if resp.clicked() {
                self.tab = t;
            }
        }
        if let Some(c) = close {
            self.scripts.retain(|s| *s != c);
            if self.tab == Tab::Script(c) {
                self.tab = Tab::Scene;
            }
        }
    }
    /// Files in the assets folder, as project paths.
    fn asset_list(&self) -> Vec<String> {
        fn scan(d: &std::path::Path, rel: &str, out: &mut Vec<String>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let n = format!("{rel}/{}", e.file_name().to_string_lossy());
                match e.file_type() {
                    Ok(t) if t.is_dir() => scan(&e.path(), &n, out),
                    Ok(t) if t.is_file() && !n.contains("/.") => out.push(n),
                    _ => {}
                }
            }
        }
        let mut v = vec![];
        scan(&self.folder.join("assets"), "assets", &mut v);
        v.sort();
        v
    }
}
use theme::Shades;
fn find_script(d: &Dom, path: &str) -> Option<Id> {
    let mut found = None;
    d.walk(d.root, &mut |id, i| {
        if found.is_none() && i.is_a("LuaSourceContainer") && d.path(id) == path {
            found = Some(id);
        }
    });
    found
}

/// The editor plus everything needed to put it on a texture.
/// Draws a panel's content without letting it push the panel wider: egui would otherwise
/// keep the overflow of every frame and the panel would creep outwards.
fn fixed(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let r = ui.available_rect_before_wrap();
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
    inner.set_clip_rect(r.intersect(ui.clip_rect()));
    add(&mut inner);
    ui.allocate_rect(r, egui::Sense::hover());
}

pub struct Studio {
    pub ctx: egui::Context,
    pub ed: Editor,
    pub r: Renderer,
    vp: Option<(wgpu::Texture, TextureId)>,
    shown_problems: HashSet<String>,
}
/// Draws egui output onto a texture.
pub struct Paint {
    er: egui_wgpu::Renderer,
}
impl Paint {
    pub fn new(g: &Gpu, format: wgpu::TextureFormat) -> Paint {
        let o = egui_wgpu::RendererOptions { dithering: false, ..Default::default() };
        Paint { er: egui_wgpu::Renderer::new(&g.device, format, o) }
    }
    pub fn draw(&mut self, g: &Gpu, ctx: &egui::Context, full: &egui::FullOutput, out: &wgpu::TextureView, px: (u32, u32)) {
        for (id, d) in &full.textures_delta.set {
            self.er.update_texture(&g.device, &g.queue, *id, d);
        }
        let ppp = full.pixels_per_point;
        let jobs = ctx.tessellate(full.shapes.clone(), ppp);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [px.0, px.1], pixels_per_point: ppp };
        let mut enc = g.device.create_command_encoder(&Default::default());
        let extra = self.er.update_buffers(&g.device, &g.queue, &mut enc, &jobs, &sd);
        {
            let p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("editor"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            self.er.render(&mut p.forget_lifetime(), &jobs, &sd);
        }
        g.queue.submit(extra.into_iter().chain([enc.finish()]));
        for id in &full.textures_delta.free {
            self.er.free_texture(id);
        }
    }
}
impl Studio {
    /// Answers a call from an AI program.
    pub fn serve(&mut self, c: &crate::mcp::Call) {
        use crate::mcp::{same_folder, Reply};
        if c.folder.as_ref().is_some_and(|f| !same_folder(f, &self.ed.folder)) {
            return c.reply(Reply::Elsewhere(Some(self.ed.folder.clone())));
        }
        match c.tool.as_str() {
            "show" => c.answer(Ok(vec![])),
            "test_game" => c.reply(Reply::Test(Box::new(self.ed.snapshot()))),
            t => {
                let r = &mut self.r;
                let a = self.ed.call_tool(t, &c.args, &mut |e, s| agent::shoot(e, r, s));
                if !t.starts_with("get_") && !t.starts_with("read_") {
                    self.ed.toast(format!("AI: {}{}", t.replace('_', " "), if a.is_err() { " (did not work)" } else { "" }));
                }
                c.answer(a);
            }
        }
        self.ctx.request_repaint();
    }
    pub fn new(ctx: egui::Context, ed: Editor, gpu: &Gpu) -> Studio {
        theme::fonts(&ctx);
        theme::apply(&ctx, !ed.prefs.light);
        let q = Quality::of(&ed.project.settings);
        Studio {
            r: Renderer::new(gpu, q, wgpu::TextureFormat::Rgba8Unorm),
            ctx,
            ed,
            vp: None,
            shown_problems: HashSet::new(),
        }
    }
    /// One full frame: logic, interface, 3D view, painting.
    pub fn frame(&mut self, paint: &mut Paint, input: egui::RawInput, dt: f32, out: &wgpu::TextureView, px: (u32, u32)) -> egui::FullOutput {
        let ctx = self.ctx.clone();
        let full = ctx.run(input, |c| {
            // egui may run this twice to settle sizes; time must pass only once.
            let first = c.current_pass_index() == 0;
            self.ed.ui(c, if first { dt } else { 0.0 });
        });
        let g = self.r.gpu.clone();
        if let (Tab::Scene, Some((w, h))) = (self.ed.tab, self.ed.vp.pixels) {
            self.view(paint, w, h);
        }
        for p in self.r.assets.problems.drain(..) {
            if self.shown_problems.insert(p.clone()) {
                self.ed.log.push(LogLine { level: Level::Warn, text: p, script: None });
            }
        }
        paint.draw(&g, &ctx, &full, out, px);
        full
    }
    /// The 3D view as it is now, cropped and shrunk.
    pub fn picture(&self, w: u32, h: u32) -> Option<image::RgbaImage> {
        let i = self.r.gpu.read(&self.vp.as_ref()?.0).ok()?;
        Some(image::DynamicImage::ImageRgba8(i).resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8())
    }
    fn view(&mut self, paint: &mut Paint, w: u32, h: u32) {
        let g = self.r.gpu.clone();
        if self.vp.as_ref().is_none_or(|(t, _)| (t.width(), t.height()) != (w, h)) {
            let t = g.target(w, h, wgpu::TextureFormat::Rgba8Unorm);
            let v = t.create_view(&Default::default());
            let id = match self.vp.take() {
                Some((_, id)) => {
                    paint.er.update_egui_texture_from_wgpu_texture(&g.device, &v, wgpu::FilterMode::Linear, id);
                    id
                }
                None => paint.er.register_native_texture(&g.device, &v, wgpu::FilterMode::Linear),
            };
            self.vp = Some((t, id));
            self.ed.vp.texture = Some(id);
        }
        let q = match &self.ed.play {
            Some(p) => Quality::of(&p.engine.world.borrow().settings),
            None => Quality::of(&self.ed.project.settings),
        };
        if q != self.r.quality {
            self.r = Renderer::new(&g, q, wgpu::TextureFormat::Rgba8Unorm);
        }
        if std::mem::take(&mut self.ed.bot.assets_changed) {
            self.r.assets.forget();
            self.shown_problems.clear();
        }
        let out = self.vp.as_ref().unwrap().0.create_view(&Default::default());
        let e = &self.ed;
        if let Some(p) = &e.play {
            crate::play::draw(&mut self.r, &p.engine.world.borrow(), &out, w, h);
            return;
        }
        let size = Vec2::new(w as f32, h as f32);
        let view = crate::engine::view_from(&e.cam.cframe(), viewport::FOV, size);
        let f = Frame {
            dom: &e.cur,
            scene: e.scene,
            files: &e.project.files,
            view,
            time: e.time,
            particles: Some(&e.particles),
            nodes: &e.vp.nodes,
            ui: Default::default(),
            hide: None,
            grid: e.show_grid,
            render_scale: 1.0,
        };
        self.r.draw(&f, &out, w, h);
    }
}
