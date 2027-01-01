//! Drives the whole editor without a window: real input events in, real pixels out.
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use threelua::editor::{theme, Editor, Paint, Studio, Tab, Tool};
use threelua::project::Project;
use threelua::render::gpu::Gpu;
use threelua::schema::P;

static ONE: Mutex<()> = Mutex::new(());
struct Rig {
    s: Studio,
    paint: Paint,
    gpu: Gpu,
    tex: wgpu::Texture,
    size: (u32, u32),
    time: f64,
    mods: Modifiers,
    ctx: egui::Context,
    _turn: MutexGuard<'static, ()>,
}
fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("threelua-editor-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}
impl Rig {
    fn open(folder: &Path, size: (u32, u32)) -> Rig {
        let turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let gpu = Gpu::headless().unwrap();
        let ctx = egui::Context::default();
        let f = wgpu::TextureFormat::Rgba8Unorm;
        let s = Studio::new(ctx.clone(), Editor::open(folder.into()).unwrap(), &gpu);
        let mut r = Rig { s, paint: Paint::new(&gpu, f), tex: gpu.target(size.0, size.1, f), gpu, size, time: 0.0, mods: Modifiers::NONE, ctx, _turn: turn };
        r.step(vec![]);
        r.step(vec![]);
        r
    }
    fn step(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 30.0;
        let i = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.size.0 as f32, self.size.1 as f32))),
            time: Some(self.time),
            modifiers: self.mods,
            events,
            focused: true,
            ..Default::default()
        };
        let v = self.tex.create_view(&Default::default());
        self.s.frame(&mut self.paint, i, 1.0 / 30.0, &v, self.size);
    }
    /// Runs the interface alone, without drawing anything.
    fn layout(&mut self, n: usize) {
        for _ in 0..n {
            self.time += 1.0 / 30.0;
            let size = vec2(self.size.0 as f32, self.size.1 as f32) / self.ctx.zoom_factor();
            let i = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(self.time), focused: true, ..Default::default() };
            let ed = &mut self.s.ed;
            let _ = self.ctx.run(i, |c| ed.ui(c, 1.0 / 30.0));
        }
    }
    fn wait(&mut self, n: usize) {
        (0..n).for_each(|_| self.step(vec![]));
    }
    fn at(&mut self, p: Pos2) {
        self.step(vec![Event::PointerMoved(p)]);
    }
    fn button(&mut self, p: Pos2, button: PointerButton, pressed: bool) {
        let modifiers = self.mods;
        self.step(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button, pressed, modifiers }]);
    }
    fn click(&mut self, p: Pos2) {
        self.at(p);
        self.button(p, PointerButton::Primary, true);
        self.button(p, PointerButton::Primary, false);
        self.step(vec![]);
    }
    fn drag(&mut self, a: Pos2, b: Pos2) {
        self.at(a);
        self.button(a, PointerButton::Primary, true);
        for i in 1..=6 {
            self.at(a + (b - a) * (i as f32 / 6.0));
        }
        self.button(b, PointerButton::Primary, false);
        self.step(vec![]);
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.mods = modifiers;
        for pressed in [true, false] {
            self.step(vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }]);
        }
        self.mods = Modifiers::NONE;
        self.step(vec![]);
    }
    fn type_text(&mut self, t: &str) {
        for c in t.chars() {
            self.step(vec![Event::Text(c.to_string())]);
        }
    }
    /// Screen position of a world point, using the same camera the viewport uses.
    fn world(&self, p: glam::Vec3) -> Pos2 {
        let r = self.s.ed.view_rect();
        let v = threelua::engine::view_from(&self.s.ed.cam.cframe(), 70f32.to_radians(), glam::Vec2::new(r.width(), r.height()));
        let n = v.view_proj.project_point3(p);
        pos2(r.left() + (n.x * 0.5 + 0.5) * r.width(), r.top() + (0.5 - n.y * 0.5) * r.height())
    }
    fn find(&self, path: &str) -> threelua::dom::Id {
        let d = &self.s.ed.cur;
        let mut at = d.root;
        for n in path.split('.') {
            at = d.find(at, n).unwrap_or_else(|| panic!("no {n} in {path}"));
        }
        at
    }
    fn shot(&mut self, name: &str) {
        self.wait(2);
        let img = self.gpu.read(&self.tex).unwrap();
        let docs = std::env::var_os("THREELUA_DOCS").is_some();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(if docs { "docs/images" } else { "target/shots" });
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join(format!("{name}.png"))).unwrap();
        // A broken frame is flat; a working one has many colours.
        let colours: std::collections::HashSet<_> = img.pixels().step_by(97).map(|p| p.0).collect();
        assert!(colours.len() > 60, "{name} looks empty: {} colours", colours.len());
    }
}
fn project(name: &str) -> PathBuf {
    let d = temp(name);
    threelua::template::create_at(&d, "Test Game").unwrap();
    d
}

#[test]
fn select_move_undo_and_save() {
    let dir = project("move");
    let mut r = Rig::open(&dir, (1440, 860));
    let b = r.find("Scenes.Scene1.Object1");
    let p0 = r.s.ed.cur.get(b).unwrap().vec3(P::Position);
    let c = r.world(p0);
    r.click(c);
    assert_eq!(r.s.ed.sel, [b], "a click in the view selects the block");

    r.key(Key::Num2, Modifiers::NONE);
    assert_eq!(r.s.ed.tool, Tool::Move);
    let l = r.world(p0 + glam::Vec3::X * 4.0);
    let far = r.world(p0 + glam::Vec3::X * 10.0);
    // Grab the arrow at the point of the axis 60 px from the centre.
    let dir2 = (l - c).normalized();
    r.drag(c + dir2 * 60.0, c + dir2 * 60.0 + (far - l));
    let p1 = r.s.ed.cur.get(b).unwrap().vec3(P::Position);
    assert!(p1.x > p0.x + 3.0 && (p1.y - p0.y).abs() < 1e-3 && (p1.z - p0.z).abs() < 1e-3, "moved along x only: {p0} to {p1}");
    assert!((p1.x - p0.x).fract().abs() < 1e-3, "snapped to whole studs: {p1}");

    r.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(r.s.ed.cur.get(b).unwrap().vec3(P::Position), p0, "undo");
    r.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(r.s.ed.cur.get(b).unwrap().vec3(P::Position), p1, "redo");
    r.key(Key::S, Modifiers::COMMAND);
    assert!(!r.s.ed.dirty);
    let (q, _) = Project::open(&dir).unwrap();
    let id = q.dom.find(q.dom.find(q.dom.scenes, "Scene1").unwrap(), "Object1").unwrap();
    assert_eq!(q.dom.get(id).unwrap().vec3(P::Position), p1, "written to disk");

    r.key(Key::D, Modifiers::COMMAND);
    assert!(r.s.ed.cur.find(r.s.ed.scene, "Object2").is_some(), "duplicate gets a free name");
    r.key(Key::Delete, Modifiers::NONE);
    assert!(r.s.ed.cur.find(r.s.ed.scene, "Object2").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rotate_and_scale_handles() {
    let dir = project("scale");
    let mut r = Rig::open(&dir, (1440, 860));
    let b = r.find("Scenes.Scene1.Object1");
    r.s.ed.sel = vec![b];
    r.key(Key::Num4, Modifiers::NONE);
    let i = r.s.ed.cur.get(b).unwrap().clone();
    let (p, z) = (i.vec3(P::Position), i.vec3(P::Size));
    // The handle floats 16 px outside the top face.
    let top = r.world(p + glam::Vec3::Y * 2.0);
    let h = r.world(p + glam::Vec3::Y * 3.0);
    let grab = top + (h - top).normalized() * 16.0;
    r.drag(grab, grab + (h - top) * 3.0);
    let j = r.s.ed.cur.get(b).unwrap();
    let (q, w) = (j.vec3(P::Position), j.vec3(P::Size));
    assert!(w.y > z.y + 1.0 && w.x == z.x && w.z == z.z, "{z} to {w}");
    assert!(((q.y - w.y * 0.5) - (p.y - z.y * 0.5)).abs() < 1e-3, "the bottom face stays put");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn write_a_script_and_play() {
    let dir = project("script");
    let mut r = Rig::open(&dir, (1440, 860));
    let b = r.find("Scenes.Scene1.Object1");
    r.s.ed.sel = vec![b];
    let s = r.s.ed.insert("Script", None);
    assert_eq!(r.s.ed.cur.get(s).unwrap().parent, Some(b), "scripts go inside the selected object");
    assert_eq!(r.s.ed.tab, Tab::Script(s));
    r.wait(3);
    r.key(Key::End, Modifiers::COMMAND);
    r.type_text("script.Parent.Trans");
    r.wait(1);
    r.key(Key::Tab, Modifiers::NONE);
    r.type_text(" = 0.5");
    r.key(Key::Enter, Modifiers::NONE);
    r.type_text("if true then");
    r.key(Key::Enter, Modifiers::NONE);
    r.type_text("print(\"hello from the editor\")");
    let src = r.s.ed.cur.get(s).unwrap().str(P::Source).to_string();
    assert!(src.ends_with("script.Parent.Transparency = 0.5\nif true then\n    print(\"hello from the editor\")\nend"), "{src}");

    r.key(Key::F5, Modifiers::NONE);
    assert!(r.s.ed.playing());
    r.wait(10);
    assert!(r.s.ed.log.iter().any(|l| l.text == "hello from the editor"), "the script ran");
    let live = r.s.ed.play.as_ref().unwrap().engine.world.borrow().dom.get(b).unwrap().num(P::Transparency);
    assert_eq!(live, 0.5);
    r.key(Key::F5, Modifiers::NONE);
    assert!(!r.s.ed.playing());
    assert_eq!(r.s.ed.cur.get(b).unwrap().num(P::Transparency), 0.0, "playing never changes the saved scene");
    assert_eq!(r.s.ed.cur.get(s).unwrap().str(P::Source).to_string(), src);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resize_interface_in_scale_units() {
    let dir = project("ui");
    let mut r = Rig::open(&dir, (1440, 860));
    let t = r.find("Scenes.Scene1.Hud.Clock");
    r.s.ed.sel = vec![t];
    r.wait(2);
    let v = r.s.ed.view_rect();
    let (w, h) = (v.width(), v.height());
    let u0 = r.s.ed.cur.get(t).unwrap().udim2(P::Size);
    // Right edge: anchored at 0.5 with a width of 0.14 of the parent.
    let edge = pos2(v.left() + w * 0.57, v.top() + h * (0.03 + 0.025));
    r.drag(edge, edge + vec2(w * 0.1, 0.0));
    let i = r.s.ed.cur.get(t).unwrap();
    let u1 = i.udim2(P::Size);
    assert!((u1.x.scale - u0.x.scale - 0.1).abs() < 0.01 && u1.x.offset == 0.0, "{u0:?} to {u1:?}");
    assert!((i.udim2(P::Position).x.scale - 0.55).abs() < 0.01, "the left edge stays put");
    r.s.ed.convert(false);
    let u2 = r.s.ed.cur.get(t).unwrap().udim2(P::Size);
    assert!(u2.x.scale == 0.0 && (u2.x.offset - u1.x.scale * 1080.0 * w / h).abs() < 3.0, "{u1:?} to {u2:?} in {w}x{h}");
    r.s.ed.convert(true);
    let u3 = r.s.ed.cur.get(t).unwrap().udim2(P::Size);
    assert!((u3.x.scale - u1.x.scale).abs() < 0.002 && u3.x.offset == 0.0, "{u3:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn completion_knows_the_tree() {
    let dir = project("complete");
    let r = Rig::open(&dir, (900, 600));
    let s = r.find("Scenes.Scene1.Object1.Spin");
    let has = |before: &str, want: &str| {
        let v = r.s.ed.complete(s, before).0;
        assert!(v.iter().any(|i| i.label == want), "{before:?} should offer {want}, got {:?}", v.iter().map(|i| &i.label).take(12).collect::<Vec<_>>());
    };
    has("script.Parent.", "Transparency");
    has("script.Parent:", "Destroy");
    has("Scenes.Scene1.Lamp.Bulb.Li", "Light");
    has("Scenes.Scene1.Lamp.Bulb.Light.Br", "Brightness");
    has("local p = Instance.new(\"PointLight\")\np.Ra", "Range");
    has("local b = script.Parent\nlocal c = b:Clone()\nc.An", "Anchored");
    has("local x = Instance.new(\"Par", "Part");
    has("part.Material = Enum.Material.Me", "Metal");
    has("task.", "wait");
    has("game:GetService(\"TweenService\"):", "Create");
    has("local speed = 3\nprint(spe", "speed");
    assert!(r.s.ed.complete(s, "-- script.").0.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pictures() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/Moonfall");
    let mut r = Rig::open(&sample, (1600, 940));
    let s1 = r.find("Scenes.Scene1");
    r.s.ed.open_scene(s1);
    r.s.ed.sel = vec![r.find("Scenes.Scene1.Object1")];
    r.s.ed.tool = Tool::Move;
    r.shot("editor");
    let menu = r.find("Scenes.Menu");
    r.s.ed.open_scene(menu);
    let mut button = None;
    r.s.ed.cur.walk(menu, &mut |id, i| {
        if button.is_none() && i.class.name == "TextButton" {
            button = Some(id);
        }
    });
    r.s.ed.sel = button.into_iter().collect();
    r.shot("editor-ui");
    r.s.ed.open_scene(s1);
    let mut script = None;
    r.s.ed.cur.walk(s1, &mut |id, i| {
        if script.is_none() && i.class.name == "Script" && i.str(P::Source).lines().count() > 14 {
            script = Some(id);
        }
    });
    r.s.ed.sel = script.into_iter().collect();
    r.s.ed.open_script(script.unwrap(), None);
    r.shot("editor-script");
    r.s.ed.tab = Tab::Scene;
    r.s.ed.start(false);
    r.wait(40);
    r.shot("editor-play");
    r.s.ed.stop();
    r.s.ed.prefs.light = true;
    theme::apply(&r.s.ctx, false);
    r.s.ed.sel.clear();
    r.shot("editor-light");
}

/// Every kind of object, at the display scales Windows offers.
#[test]
fn panels_keep_their_width() {
    let mut r = Rig::open(&project("width"), (1440, 860));
    let scene = r.find("Scenes.Scene1");
    let all: Vec<_> = threelua::schema::schema().classes.iter().filter(|c| c.creatable).map(|c| c.name).collect();
    let ids: Vec<_> = all.iter().map(|c| (*c, r.s.ed.cur.add(c, c, scene))).collect();
    let mut grew = vec![];
    for zoom in [1.0, 1.25, 1.5] {
        r.ctx.set_zoom_factor(zoom);
        for (class, id) in &ids {
            r.s.ed.sel = vec![*id];
            r.layout(2);
            let a = r.s.ed.view_rect();
            r.layout(6);
            let b = r.s.ed.view_rect();
            if (a.width() - b.width()).abs() > 0.01 || (a.height() - b.height()).abs() > 0.01 {
                grew.push(format!("{class} at {zoom}: {:.1} px", a.width() - b.width()));
            }
        }
    }
    assert!(grew.is_empty(), "the panels changed size: {grew:?}");
}

#[test]
fn keys_released_while_paused_do_not_stick() {
    let mut r = Rig::open(&project("stick"), (1000, 700));
    let script = r.find("Scenes.Scene1.Object1.Spin");
    r.s.ed.start(false);
    r.wait(20);
    let down = |r: &Rig| r.s.ed.play.as_ref().unwrap().engine.world.borrow().input.down.contains("W");
    for how in ["pause", "focus", "tab"] {
        r.s.ed.play.as_mut().unwrap().focused = true;
        r.s.ed.game_key(Some("W"), true, None);
        r.wait(2);
        assert!(down(&r), "{how}");
        match how {
            "pause" => r.s.ed.play.as_mut().unwrap().paused = true,
            "focus" => r.s.ed.play.as_mut().unwrap().focused = false,
            _ => r.s.ed.open_script(script, None),
        }
        r.s.ed.game_key(Some("W"), false, None);
        r.s.ed.play.as_mut().unwrap().paused = false;
        r.wait(3);
        assert!(!down(&r), "W is still held after letting go: {how}");
        r.s.ed.tab = Tab::Scene;
    }
}

// ---------------------------------------------------------------- start screen

/// Small pictures for the start screen, one per template. Written only with THREELUA_DOCS.
#[test]
fn template_pictures() {
    use threelua::template::{create_as, Template};
    let _turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = threelua::play::offscreen(threelua::render::Quality::named("High")).unwrap();
    for t in Template::ALL {
        let dir = temp("pictures");
        create_as(&dir, "Picture", t).unwrap();
        let (p, _) = Project::open(&dir).unwrap();
        // The demo starts in a menu; its first level says more.
        let scene = (t == Template::Demo).then(|| "Scene1".to_string());
        let mut h = threelua::play::Headless::new(&p, scene, (960, 600)).unwrap();
        h.run(1.5);
        let img = image::imageops::resize(&h.picture(&mut r).unwrap(), 480, 300, image::imageops::FilterType::Triangle);
        let colours: std::collections::HashSet<_> = img.pixels().map(|p| p.0).collect();
        assert!(colours.len() > 200, "{t:?} is flat");
        if std::env::var_os("THREELUA_DOCS").is_some() {
            let n = ["blank", "base", "player", "demo"][t as usize];
            let to = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/templates/{n}.png"));
            image::DynamicImage::ImageRgba8(img).to_rgb8().save(to).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn start_screen_makes_projects() {
    use threelua::editor::{home::Home, prefs::Prefs};
    let _turn = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let place = temp("home");
    let old = place.join("Old Game");
    threelua::template::create_at(&old, "Old Game").unwrap();
    let mut prefs = Prefs { place: Some(place.clone()), recent: vec![old.clone()], ..Default::default() };
    let gpu = Gpu::headless().unwrap();
    let ctx = egui::Context::default();
    theme::fonts(&ctx);
    theme::apply(&ctx, true);
    let f = wgpu::TextureFormat::Rgba8Unorm;
    let size = (1440u32, 860u32);
    let (mut paint, tex) = (Paint::new(&gpu, f), gpu.target(size.0, size.1, f));
    let mut home = Home::new(&prefs);
    let mut time = 0.0;
    let mut frame = |home: &mut Home, prefs: &mut Prefs, events: Vec<Event>| {
        time += 0.05;
        let i = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 860.0))), time: Some(time), events, focused: true, ..Default::default() };
        let full = ctx.run(i, |c| home.ui(c, prefs));
        paint.draw(&gpu, &ctx, &full, &tex.create_view(&Default::default()), size);
        // Where a text was drawn, to click it like a person would.
        let mut at = std::collections::HashMap::new();
        for s in &full.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                at.insert(t.galley.text().to_string(), t.pos + t.galley.size() * 0.5);
            }
        }
        at
    };
    fn click(p: Pos2) -> [Vec<Event>; 3] {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        [vec![Event::PointerMoved(p)], vec![b(true)], vec![b(false)]]
    }
    frame(&mut home, &mut prefs, vec![]);
    let at = frame(&mut home, &mut prefs, vec![]);
    for t in ["Blank", "Base", "Base with Player", "Demo", "Old Game", "Create project"] {
        assert!(at.contains_key(t), "{t} is on the screen: {:?}", at.keys());
    }
    for e in click(at["Base"]) {
        frame(&mut home, &mut prefs, e);
    }
    for e in click(at["Create project"]) {
        frame(&mut home, &mut prefs, e);
    }
    let made = home.chosen.take().expect("a project was made");
    assert_eq!(made, place.join("My Game"));
    let (p, _) = Project::open(&made).unwrap();
    assert!(p.dom.find_deep(p.dom.scenes, "SpawnLocation").is_none(), "Base has no player");
    assert!(p.dom.find_deep(p.dom.scenes, "Part").is_some());
    // The demo suggests its own name, and opening a recent project works.
    for e in click(at["Demo"]) {
        frame(&mut home, &mut prefs, e);
    }
    for e in click(at["Create project"]) {
        frame(&mut home, &mut prefs, e);
    }
    assert_eq!(home.chosen.take().unwrap(), place.join("Moonfall"));
    for e in click(at["Old Game"]) {
        frame(&mut home, &mut prefs, e);
    }
    assert_eq!(home.chosen.take().unwrap(), old);
    let img = gpu.read(&tex).unwrap();
    let docs = std::env::var_os("THREELUA_DOCS").is_some();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(if docs { "docs/images" } else { "target/shots" });
    std::fs::create_dir_all(&dir).unwrap();
    img.save(dir.join("home.png")).unwrap();
    std::fs::remove_dir_all(place).unwrap();
}

// ---------------------------------------------------------------- animation tab

#[test]
fn record_an_animation_by_dragging() {
    use threelua::editor::{bottom::Tab as Low, timeline::Pick};
    let dir = project("timeline");
    let mut r = Rig::open(&dir, (1440, 860));
    let b = r.find("Scenes.Scene1.Object1");
    let p0 = r.s.ed.cur.get(b).unwrap().vec3(P::Position);
    r.s.ed.sel = vec![b];
    r.s.ed.new_animation();
    r.wait(2);
    assert_eq!(r.s.ed.bot.tab, Low::Animation);
    assert!(r.s.ed.recording());
    let anim = r.s.ed.tl.open.unwrap();
    assert_eq!(r.s.ed.cur.get(anim).unwrap().parent, Some(b));

    // Playhead to 1 second, then drag the block along x.
    let (a, z) = (r.s.ed.ruler_at(0.0), r.s.ed.ruler_at(1.0));
    r.drag(a, z);
    assert_eq!(r.s.ed.tl.time, 1.0, "scrubbed");
    r.key(Key::Num2, Modifiers::NONE);
    let pull = |r: &mut Rig, from: glam::Vec3| {
        let c = r.world(from);
        let far = r.world(from + glam::Vec3::X * 6.0);
        let d = (far - c).normalized();
        r.drag(c + d * 60.0, c + d * 60.0 + (far - c));
    };
    pull(&mut r, p0);
    let (_, _, k) = r.s.ed.animation().unwrap();
    assert_eq!(k.tracks.len(), 1, "one property changed: {k:?}");
    assert_eq!(k.tracks[0].prop, P::Position);
    let times: Vec<f32> = k.tracks[0].keys.iter().map(|k| k.time).collect();
    assert_eq!(times, [0.0, 1.0], "a key at the start holds the old place");
    let end = k.tracks[0].keys[1].value.as_vec3().unwrap();
    assert!(end.x > p0.x + 4.0, "{p0} to {end}");

    // Scrubbing shows other moments, and saving keeps the design as it was.
    let (half, start) = (r.s.ed.ruler_at(0.5), r.s.ed.ruler_at(0.0));
    r.click(half);
    let mid = r.s.ed.cur.get(b).unwrap().vec3(P::Position);
    assert!(mid.x > p0.x + 1.0 && mid.x < end.x - 1.0, "halfway: {mid}");
    r.key(Key::S, Modifiers::COMMAND);
    let (q, _) = Project::open(&dir).unwrap();
    let id = q.dom.find(q.dom.find(q.dom.scenes, "Scene1").unwrap(), "Object1").unwrap();
    assert_eq!(q.dom.get(id).unwrap().vec3(P::Position), p0, "the saved block has not moved");
    assert!(q.dom.find(id, "Animation").is_some());
    let json = std::fs::read_to_string(dir.join("scenes/Scene1.json")).unwrap();
    assert!(json.contains("\"Tracks\": {"), "keys are readable JSON in the file");

    // Drag the last key to 1.5 s, change its easing by data, delete the first and undo.
    r.click(start);
    let (k0, k1) = (r.s.ed.timeline_at(2, 1.0), r.s.ed.timeline_at(2, 1.5));
    r.drag(k0, k1);
    let (_, _, k) = r.s.ed.animation().unwrap();
    assert_eq!(k.tracks[0].keys[1].time, 1.5, "the key moved");
    assert_eq!(r.s.ed.tl.picks, [Pick::Key(0, 1)]);
    r.key(Key::Delete, Modifiers::NONE);
    assert_eq!(r.s.ed.animation().unwrap().2.tracks[0].keys.len(), 1, "Delete removes the key");
    assert!(r.s.ed.cur.exists(b), "and not the object");
    r.at(pos2(700.0, 300.0));
    r.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(r.s.ed.animation().unwrap().2.tracks[0].keys.len(), 2, "undo");
    r.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(r.s.ed.animation().unwrap().2.tracks[0].keys[1].time, 1.0, "undo the move of the key");

    // Double click adds a key and a marker.
    let at = r.s.ed.timeline_at(2, 0.5);
    for _ in 0..2 {
        r.button(at, PointerButton::Primary, true);
        r.button(at, PointerButton::Primary, false);
    }
    assert_eq!(r.s.ed.animation().unwrap().2.tracks[0].keys.len(), 3);
    r.wait(20);
    let at = r.s.ed.timeline_at(0, 0.5);
    for _ in 0..2 {
        r.button(at, PointerButton::Primary, true);
        r.button(at, PointerButton::Primary, false);
    }
    assert_eq!(r.s.ed.animation().unwrap().2.markers, [(0.5, "Marker1".to_string())]);

    // A colour change in the same moment makes its own track.
    r.s.ed.seek(1.0);
    r.wait(1);
    r.s.ed.mark("");
    r.s.ed.set(b, P::Color, threelua::types::Value::Color(glam::Vec3::new(0.9, 0.2, 0.2)));
    r.wait(2);
    let (_, _, k) = r.s.ed.animation().unwrap();
    assert!(k.track("", P::Color).is_some());
    // Easing of a selected key is changed in the corner above the names.
    let at = r.s.ed.timeline_at(2, 1.0);
    r.click(at);
    assert_eq!(r.s.ed.tl.picks, [Pick::Key(0, 2)]);
    let corner = r.s.ed.ruler_at(0.0) - vec2(200.0, 0.0);
    r.click(corner);
    r.wait(3);
    r.click(corner - vec2(0.0, 24.0));
    r.wait(3);
    assert_ne!(r.s.ed.animation().unwrap().2.tracks[0].keys[2].style, "Sine", "another easing was picked");
    r.s.ed.seek(0.5);
    let at = r.s.ed.timeline_at(3, 1.0);
    r.click(at);
    r.s.ed.sel = vec![b];
    r.at(pos2(700.0, 300.0));
    r.shot("editor-animation");

    // Play: the animation runs for real when told to, and stopping restores everything.
    r.s.ed.set(anim, P::Playing, threelua::types::Value::Bool(true));
    r.key(Key::F5, Modifiers::NONE);
    r.wait(45);
    let live = r.s.ed.play.as_ref().unwrap().engine.world.borrow().dom.get(b).unwrap().vec3(P::Position);
    assert!(live.distance(end) < 0.1, "played to the end: {live} {end}");
    r.key(Key::F5, Modifiers::NONE);
    // Another tab shows the plain design again.
    r.s.ed.bot.tab = Low::Output;
    r.wait(2);
    assert_eq!(r.s.ed.cur.get(b).unwrap().vec3(P::Position), p0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pose_a_character() {
    let dir = project("rig");
    let mut r = Rig::open(&dir, (1440, 860));
    r.s.ed.sel.clear();
    let c = r.s.ed.insert("Character", None);
    r.s.ed.cur.pivot_to(c, threelua::types::CFrame::new(glam::Vec3::new(6.0, 2.6, 8.0), glam::Quat::IDENTITY));
    r.s.ed.new_animation();
    r.s.ed.open_animation(r.s.ed.tl.open.unwrap());
    r.wait(2);
    let arm = r.s.ed.cur.find(c, "RightArm").unwrap();
    r.s.ed.sel = vec![arm];
    r.s.ed.seek(0.5);
    r.key(Key::Num3, Modifiers::NONE);
    let before = r.s.ed.cur.get(arm).unwrap().clone();
    let pin = before.vec3(P::PivotOffset);
    assert!(pin.y > 0.5, "the shoulder");
    // Turn the arm in place around the shoulder, as the gizmo does.
    let q = threelua::types::euler_to_quat(glam::Vec3::new(0.0, 0.0, 120.0));
    let shoulder = before.vec3(P::Position) + pin;
    r.s.ed.mark("");
    r.s.ed.set(arm, P::Rotation, threelua::types::Value::Vec3(glam::Vec3::new(0.0, 0.0, 120.0)));
    r.s.ed.set(arm, P::Position, threelua::types::Value::Vec3(shoulder - q * pin));
    r.wait(2);
    let (_, _, k) = r.s.ed.animation().unwrap();
    assert_eq!(k.tracks.len(), 2, "{k:?}");
    // At any moment in between, the shoulder has not moved.
    for t in [0.1, 0.25, 0.4] {
        r.s.ed.seek(t);
        r.wait(1);
        let i = r.s.ed.cur.get(arm).unwrap();
        let s = i.vec3(P::Position) + threelua::types::euler_to_quat(i.vec3(P::Rotation)) * pin;
        assert!(s.distance(shoulder) < 1e-3, "{s} {shoulder}");
        assert!(i.vec3(P::Rotation).z > 1.0);
    }
    // Moving the whole character takes its animation along.
    r.s.ed.bot.tab = threelua::editor::bottom::Tab::Output;
    r.wait(1);
    r.s.ed.cur.pivot_to(c, threelua::types::CFrame::new(glam::Vec3::new(-20.0, 2.6, 8.0), glam::Quat::IDENTITY));
    r.s.ed.bot.tab = threelua::editor::bottom::Tab::Animation;
    r.s.ed.seek(0.25);
    r.wait(2);
    let i = r.s.ed.cur.get(arm).unwrap();
    let s = i.vec3(P::Position) + threelua::types::euler_to_quat(i.vec3(P::Rotation)) * pin;
    assert!((s.x - (shoulder.x - 26.0)).abs() < 1e-2, "{s}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_and_both_ways_to_publish() {
    use threelua::project::{embedded, Bundle};
    let dir = project("publish");
    let mut r = Rig::open(&dir, (1440, 860));
    r.s.ed.project.settings.max_fps = 90;
    r.s.ed.project.settings.volume = 0.5;
    r.s.ed.project.settings.shadows = false;
    r.s.ed.project.settings.invert_y = true;
    let want = r.s.ed.project.settings.clone();
    for how in [Bundle::OneFile, Bundle::Separate] {
        let out = dir.join("build");
        let v = r.s.ed.publish_to(&out, false, true, how);
        assert!(v.len() == 1 && v[0].0, "{v:?}");
        let exe = threelua::editor::game_path(&out, "Test Game", false, how);
        let (p, warn) = Project::load(embedded(&exe).unwrap().unwrap()).unwrap();
        assert!(warn.is_empty());
        assert_eq!(p.settings, want, "{how:?} keeps every setting");
        assert_eq!(exe.parent().unwrap().join("data/project.json").is_file(), how == Bundle::Separate);
    }
    let _ = std::fs::remove_dir_all(dir);
}
