//! What an AI tool can do in the editor. `mcp` carries the calls; everything here works on the
//! same `Editor` the window shows, so each change appears on screen and can be undone.
use super::*;
use crate::animation::{dir_named, find_target, style_named, type_of, Anim, Key as AnimKey, Track};
use crate::docs::{class_page, lua_value};
use crate::play::{self, format_log, Headless};
use crate::project::{json_value, value_json, Bundle};
use crate::schema::schema;
use crate::{api, template};
use anyhow::{anyhow, bail, Context};
use serde_json::{json, Map, Value as J};

pub enum Content {
    Text(String),
    Image(image::RgbaImage),
}
pub type Answer = Result<Vec<Content>>;

/// A rendering job for whoever owns the graphics card connection.
pub struct Shot {
    pub size: (u32, u32),
    pub camera: Option<CFrame>,
    /// The running game as the player sees it, instead of the editor's view of the design.
    pub game: bool,
}

/// Name, description, arguments as JSON schema.
pub fn tools() -> Vec<(&'static str, &'static str, J)> {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let n = |d: &str| json!({ "type": "number", "description": d });
    let b = |d: &str| json!({ "type": "boolean", "description": d });
    let o = |d: &str| json!({ "type": "object", "description": d });
    let strings = |d: &str| json!({ "type": "array", "items": { "type": "string" }, "description": d });
    let obj = |p: J, req: &[&str]| json!({ "type": "object", "properties": p, "required": req });
    let path = "Path such as Scenes.Scene1.Lamp.Bulb, as get_tree prints it. Names with spaces: Scenes.Scene1[\"Big Door\"]";
    vec![
        ("get_project", "The open project: folder, scenes, settings, what is selected, whether the game is playing and whether there are unsaved changes.", obj(json!({}), &[])),
        ("get_tree", "The objects of the project as an indented outline. Start here.", obj(json!({ "path": s("Only this object and what is inside it. Default: everything"), "depth": n("How many levels. Default 4") }), &[])),
        ("find_objects", "Searches objects by name, class or tag.", obj(json!({ "name": s("Part of the name"), "class": s("Class, including classes that inherit from it, such as BasePart"), "tag": s("Tag") }), &[])),
        ("get_object", "Every property, attribute and tag of one object.", obj(json!({ "path": s(path) }), &["path"])),
        ("get_docs", "The reference for a class, library or enum, such as Part, Humanoid, TweenService, Input or Material. Without a name it lists what exists. Look things up instead of guessing.", obj(json!({ "name": s("Class, library, type or enum") }), &[])),
        (
            "create_objects",
            "Creates objects, each with everything inside it. Positions are the centre in studs (a character is 5 studs tall), Y is up. Parts fall unless Anchored is true. Returns the new paths.",
            obj(
                json!({
                    "parent": s("Where they go. Default: the open scene"),
                    "objects": { "type": "array", "items": o("{\"Class\": \"Part\", \"Name\": \"Wall\", \"Props\": {\"Position\": [0, 5, 0], \"Size\": [10, 10, 1], \"Color\": \"#c08040\", \"Material\": \"Brick\", \"Anchored\": true}, \"Children\": [...]}. Values: numbers, booleans, strings, [x, y, z], \"#rrggbb\", UDim2 as [xScale, xOffset, yScale, yOffset], enum items by name. Scripts take their text in Props.Source") }
                }),
                &["objects"],
            ),
        ),
        (
            "set_properties",
            "Changes properties of existing objects. Name renames. Object references are given as paths.",
            obj(
                json!({ "changes": { "type": "array", "items": obj(json!({ "path": s(path), "properties": o("Property names and new values, written as in create_objects"), "attributes": o("Custom attributes; null removes one"), "tags": strings("Replaces all tags") }), &["path"]) } }),
                &["changes"],
            ),
        ),
        ("delete_objects", "Deletes objects and everything inside them.", obj(json!({ "paths": strings("Paths") }), &["paths"])),
        ("move_object", "Puts an object inside another one. Places in the world do not change.", obj(json!({ "path": s(path), "parent": s("The new parent") }), &["path", "parent"])),
        ("duplicate_object", "Copies an object, optionally several times with a step between the copies.", obj(json!({ "path": s(path), "count": n("Number of copies, default 1"), "offset": json!({ "type": "array", "items": { "type": "number" }, "description": "[x, y, z] in studs from one copy to the next" }) }), &["path"])),
        ("read_script", "The text of a script, with line numbers.", obj(json!({ "path": s(path) }), &["path"])),
        ("write_script", "Replaces the text of a script, or creates the script when the path does not exist yet. Scripts are Lua with Roblox-like additions (+=, continue, `text {value}`, task.wait). script.Parent is the object the script is in. Reports syntax errors.", obj(json!({ "path": s("Path of the script. The part before the last dot is its parent"), "source": s("The whole script"), "class": s("Script (default) or ModuleScript, for a new one") }), &["path", "source"])),
        ("edit_script", "Replaces one piece of a script. The old text has to occur exactly once.", obj(json!({ "path": s(path), "old": s("Text to replace, without line numbers"), "new": s("New text") }), &["path", "old", "new"])),
        ("check", "Finds syntax errors, missing files and missing scenes without running the game.", obj(json!({}), &[])),
        (
            "test_game",
            "Runs a private copy of the game without a window for a few simulated seconds and returns what it printed and every script error. Use it after changing scripts. It can press keys, run Lua and take a picture at the end.",
            obj(
                json!({
                    "seconds": n("Simulated seconds, default 3, at most 60"),
                    "scene": s("Scene to start in. Default: the start scene"),
                    "keys": strings("Keys held down the whole time, such as W or Space"),
                    "lua": s("Lua to run after the first half second, for example to call functions or print values"),
                    "screenshot": b("Return a picture of the last moment")
                }),
                &[],
            ),
        ),
        ("screenshot", "A picture of the scene from the editor's view or a camera you place, or of the running game.", obj(json!({ "width": n("Default 1280"), "height": n("Default 720"), "position": json!({ "type": "array", "items": { "type": "number" }, "description": "Camera [x, y, z]" }), "look_at": json!({ "type": "array", "items": { "type": "number" }, "description": "Point [x, y, z] in the middle of the picture" }), "game": b("The running game instead of the design") }), &[])),
        ("play", "Starts the game in the editor window, where the user sees it.", obj(json!({}), &[])),
        ("stop", "Stops the game in the editor window.", obj(json!({}), &[])),
        ("run_lua", "Runs Lua in the game that is playing in the editor window and returns what it prints. Changes are gone after stop.", obj(json!({ "code": s("Lua") }), &["code"])),
        ("get_output", "The latest lines of the Output panel.", obj(json!({ "lines": n("Default 50") }), &[])),
        (
            "set_animation",
            "Creates or replaces a keyframe animation. It moves its parent and anything inside the parent. Scripts play it with script.Parent.Open:Play(); autoplay starts it with the scene.",
            obj(
                json!({
                    "parent": s("Object the animation belongs to"),
                    "name": s("Name of the animation"),
                    "length": n("Seconds. Default: the last key"),
                    "looped": b("Repeat"),
                    "autoplay": b("Start with the scene"),
                    "tracks": { "type": "array", "items": o("{\"target\": \"\", \"property\": \"Position\", \"keys\": [{\"time\": 0, \"value\": [0, 5, 0]}, {\"time\": 1, \"value\": [0, 9, 0], \"style\": \"Sine\", \"direction\": \"InOut\"}]}. target is a path below the parent with / between names, empty for the parent itself. style shapes the way to the next key: Linear, Sine, Quad, Cubic, Back, Bounce, Elastic, ... or Hold") },
                    "markers": { "type": "array", "items": o("{\"time\": 0.5, \"name\": \"Step\"}, heard by the MarkerReached event") }
                }),
                &["parent", "name", "tracks"],
            ),
        ),
        ("set_settings", "Changes project settings. get_project shows their names and values.", obj(json!({ "settings": o("Names and new values") }), &["settings"])),
        ("list_assets", "Files in the assets folder. Images, models (.glb, .gltf, .obj) and sounds (.ogg, .wav, .mp3) copied into that folder can be used as assets/name.", obj(json!({}), &[])),
        ("undo", "Takes back the last change, yours or the user's.", obj(json!({}), &[])),
        ("save", "Saves the project.", obj(json!({}), &[])),
        ("publish", "Saves and makes a game that runs without ThreeLua. Returns where the files are.", obj(json!({ "separate": b("False: everything in one executable. True: the executable next to a data folder with the game's files"), "windows": b("Default: true where possible"), "linux": b("Default: false"), "folder": s("Where to. Default: build in the project folder") }), &[])),
    ]
}
/// Explains the engine to the AI when it connects.
pub const ABOUT: &str = "ThreeLua is a 3D game engine with Roblox-like Lua scripting. These tools work in the project that is open in its editor: the user sees every change and can undo it.\n\
Objects form a tree: Scenes hold parts, models, lights, scripts and interface; Storage holds prefabs for :Clone(); Global holds scripts that outlive scenes. Scripts live inside the object they control (script.Parent).\n\
Good order of work: get_tree, get_docs for anything you are unsure of, create_objects or write_script, check, test_game, screenshot to look at the result, save.\n\
Give scenery Anchored = true. Interface uses UDim2 [xScale, xOffset, yScale, yOffset]; prefer scale.";

fn names(path: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut c = path.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '.' => out.push(std::mem::take(&mut cur)),
            '[' if matches!(c.peek(), Some('"' | '\'')) => {
                out.push(std::mem::take(&mut cur));
                let q = c.next().unwrap();
                while let Some(y) = c.next() {
                    if y == '\\' {
                        cur.extend(c.next());
                    } else if y == q {
                        break;
                    } else {
                        cur.push(y);
                    }
                }
                c.next(); // the closing bracket
            }
            _ => cur.push(x),
        }
    }
    out.push(cur);
    out.retain(|n| !n.is_empty());
    out
}
/// Finds an object by path. Paths may also start inside the open scene.
fn locate(d: &Dom, scene: Id, path: &str) -> Result<Id> {
    let mut n = names(path);
    if n.first().is_some_and(|f| f == "game") {
        n.remove(0);
    }
    let mut at = d.root;
    if n.first().is_some_and(|f| f.eq_ignore_ascii_case("workspace")) {
        n.remove(0);
        at = scene;
    } else if n.first().is_some_and(|f| d.find(d.root, f).is_none() && d.find(scene, f).is_some()) {
        at = scene;
    }
    for name in n {
        at = d.find(at, &name).ok_or_else(|| {
            let kids: Vec<String> = d.children(at).iter().take(40).map(|k| d.get(*k).unwrap().name.to_string()).collect();
            anyhow!("there is no {name} in {}. It holds: {}", d.path(at), if kids.is_empty() { "nothing".into() } else { kids.join(", ") })
        })?;
    }
    Ok(at)
}
fn show(v: &Value, d: &Dom) -> J {
    match v {
        Value::Ref(Some(r)) => J::String(d.path(*r)),
        v => value_json(v),
    }
}
fn str_arg<'a>(a: &'a J, k: &str) -> Result<&'a str> {
    a[k].as_str().with_context(|| format!("{k} is missing"))
}
fn vec3(j: &J) -> Option<Vec3> {
    json_value(j, PType::Vec3)?.as_vec3()
}
fn text(s: impl Into<String>) -> Answer {
    Ok(vec![Content::Text(s.into())])
}
fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Problems found without running anything: syntax errors and missing files.
pub fn check(p: &crate::project::Settings, d: &Dom, files: &crate::project::Files) -> Vec<String> {
    let mut out = vec![];
    if d.find(d.scenes, &p.start_scene).is_none() {
        out.push(format!("the start scene \"{}\" does not exist", p.start_scene));
    }
    d.walk(d.root, &mut |id, i| {
        if let Some(Value::Str(s)) = i.try_get(P::Source) {
            if let Some((line, e)) = crate::lua::check_syntax(s) {
                out.push(format!("{}:{line}: {e}", d.path(id)));
            }
        }
        if let Some(Value::Str(s)) = i.try_get(P::Tracks) {
            match (Anim::parse(s), i.parent) {
                (Err(e), _) => out.push(format!("{}: {e}", d.path(id))),
                (Ok(a), Some(o)) => {
                    for t in a.tracks.iter().filter(|t| find_target(d, o, &t.target).is_none()) {
                        out.push(format!("{}: animates {}, which does not exist", d.path(id), t.target));
                    }
                }
                _ => {}
            }
        }
        for (def, v) in i.props() {
            let Value::Str(s) = v else { continue };
            if s.starts_with("assets/") && !matches!(def.id, P::Source | P::Text) && !files.exists(s) {
                out.push(format!("{}.{}: the file {s} does not exist", d.path(id), def.id.name()));
            }
        }
    });
    out
}

/// Runs a copy of a project away from the editor's own thread.
pub fn test_game(p: Project, a: &J) -> Answer {
    let secs = (a["seconds"].as_f64().unwrap_or(3.0) as f32).clamp(0.1, 60.0);
    let mut h = Headless::new(&p, a["scene"].as_str().map(String::from), (1280, 720))?;
    h.run(0.5f32.min(secs));
    if let Some(code) = a["lua"].as_str() {
        h.engine.lua.eval(code);
        h.engine.flush();
    }
    for k in a["keys"].as_array().into_iter().flatten().filter_map(|k| k.as_str()) {
        let k: &'static str = ENUMS.iter().find(|e| e.0 == "KeyCode").and_then(|e| e.1.iter().find(|n| n.eq_ignore_ascii_case(k))).copied().ok_or_else(|| anyhow!("{k} is not a key. get_docs KeyCode lists them"))?;
        h.engine.push_input(crate::input::InputEvent::Key(k, true));
    }
    h.run((secs - 0.5).max(0.0));
    let e = h.errors();
    let mut out = format!("{} in {secs} simulated seconds of {}.\n", plural(e, "error"), play::scene_name(&h.engine.world.borrow()));
    let w = h.engine.world.borrow();
    if let Some(c) = w.local_character().and_then(|c| w.dom.world_cframe(c)) {
        out += &format!("The character is at {}.\n", lua_value(&Value::Vec3(c.pos)));
    }
    drop(w);
    let n = h.log.len();
    if n > 200 {
        out += &format!("(the last 200 of {n} lines)\n");
    }
    for l in h.log.iter().skip(n.saturating_sub(200)) {
        out += &format!("{}\n", format_log(l));
    }
    let mut v = vec![Content::Text(out)];
    if a["screenshot"].as_bool() == Some(true) {
        let mut r = play::offscreen(Quality::of(&p.settings))?;
        v.push(Content::Image(h.picture(&mut r)?));
    }
    Ok(v)
}

impl Editor {
    /// The project as it is now, unsaved changes included.
    pub fn snapshot(&self) -> Project {
        let dom = if self.playing() { self.project.dom.clone() } else { self.clean() };
        Project { dom, ..self.project.clone() }
    }
    fn at_path(&self, path: &str) -> Result<Id> {
        locate(self.design(), self.home_scene(), path)
    }
    /// The open scene in the design, also while the game shows another one.
    fn home_scene(&self) -> Id {
        let d = self.design();
        if d.exists(self.scene) { self.scene } else { d.children(d.scenes).first().copied().unwrap_or(d.scenes) }
    }
    /// Sets properties from JSON and says what did not work.
    fn apply(&mut self, id: Id, props: &Map<String, J>, bad: &mut Vec<String>) {
        for (k, v) in props {
            let at = format!("{}.{k}", self.cur.path(id));
            if k == "Name" {
                match v.as_str().filter(|s| !s.is_empty()) {
                    Some(n) => self.set(id, P::Name, Value::str(n)),
                    None => bad.push(format!("{at}: a name is text")),
                }
                continue;
            }
            let def = P::from_name(k).and_then(|p| self.cur.get(id)?.class.prop(p));
            let Some(def) = def else {
                bad.push(format!("{at} does not exist. get_docs lists the properties of {}", self.cur.get(id).unwrap().class.name));
                continue;
            };
            let value = match (def.ty, v) {
                (PType::Ref, J::Null) => Some(Value::Ref(None)),
                (PType::Ref, J::String(s)) => match locate(&self.cur, self.scene, s) {
                    Ok(r) => Some(Value::Ref(Some(r))),
                    Err(e) => {
                        bad.push(format!("{at}: {e}"));
                        continue;
                    }
                },
                _ => json_value(v, def.ty),
            };
            match value.map(|v| self.cur.set(id, def.id, v)) {
                Some(Ok(_)) => {}
                Some(Err(e)) => bad.push(e),
                None => bad.push(format!("{at}: expected {}, got {v}", def.ty.label())),
            }
        }
    }
    fn outline(&self, id: Id, depth: usize, level: usize, out: &mut String, left: &mut usize) {
        let d = self.design();
        let Some(i) = d.get(id) else { return };
        if *left == 0 {
            return;
        }
        *left -= 1;
        let pad = "  ".repeat(level);
        let same = &*i.name == i.class.name;
        out.push_str(&format!("{pad}{}{}", i.name, if same { String::new() } else { format!(" ({})", i.class.name) }));
        if i.is_a("BasePart") {
            out.push_str(&format!("  at {}  size {}", lua_value(i.get(P::Position)), lua_value(i.get(P::Size))));
        }
        if level == depth && !i.children.is_empty() {
            out.push_str(&format!("  [{} inside]", i.children.len()));
        }
        out.push('\n');
        if level < depth {
            for c in &i.children {
                self.outline(*c, depth, level + 1, out, left);
            }
        }
    }

    /// Runs one tool. `shoot` draws pictures. `test_game` is not here because it runs elsewhere.
    pub fn call_tool(&mut self, tool: &str, a: &J, shoot: &mut dyn FnMut(&Editor, Shot) -> Result<image::RgbaImage>) -> Answer {
        const CHANGES: &[&str] = &["create_objects", "set_properties", "delete_objects", "move_object", "duplicate_object", "write_script", "edit_script", "set_animation", "set_settings", "undo"];
        if CHANGES.contains(&tool) {
            if self.playing() {
                bail!("the game is playing. Call stop first, so that changes go into the project and not into the running copy");
            }
            self.unpose();
        }
        match tool {
            "get_project" => {
                let d = self.design();
                let scenes: Vec<String> = d.children(d.scenes).iter().map(|s| d.get(*s).unwrap().name.to_string()).collect();
                let sel: Vec<String> = self.sel.iter().filter(|s| d.exists(**s)).map(|s| d.path(*s)).collect();
                let j = json!({
                    "folder": self.folder.to_string_lossy(), "scenes": scenes, "openScene": d.get(self.home_scene()).map(|i| i.name.to_string()),
                    "objects": d.count(), "playing": self.playing(), "unsavedChanges": self.dirty, "selected": sel,
                    "settings": settings_json(&self.project.settings), "engine": env!("CARGO_PKG_VERSION"),
                });
                text(serde_json::to_string_pretty(&j)?)
            }
            "get_tree" => {
                let id = match a["path"].as_str() {
                    Some(p) => self.at_path(p)?,
                    None => self.design().root,
                };
                let (mut out, mut left) = (String::new(), 600);
                self.outline(id, a["depth"].as_u64().unwrap_or(4) as usize, 0, &mut out, &mut left);
                if left == 0 {
                    out.push_str("(more objects not shown, ask for a path inside)\n");
                }
                text(out)
            }
            "find_objects" => {
                let d = self.design();
                let (name, cls, tag) = (a["name"].as_str().map(str::to_lowercase), a["class"].as_str(), a["tag"].as_str());
                if let Some(c) = cls.filter(|c| class(c).is_none()) {
                    bail!("there is no class {c}");
                }
                let mut out = vec![];
                d.walk(d.root, &mut |id, i| {
                    let ok = name.as_ref().is_none_or(|n| i.name.to_lowercase().contains(n)) && cls.is_none_or(|c| i.is_a(c)) && tag.is_none_or(|t| i.tags.iter().any(|x| x == t));
                    if ok {
                        out.push(format!("{} ({})", d.path(id), i.class.name));
                    }
                });
                let n = out.len();
                out.truncate(300);
                text(format!("{}\n{}", plural(n, "object"), out.join("\n")))
            }
            "get_object" => {
                let id = self.at_path(str_arg(a, "path")?)?;
                let d = self.design();
                let i = d.get(id).unwrap();
                let props: Map<String, J> = i
                    .props()
                    .map(|(p, v)| {
                        let j = match (p.id, v) {
                            (P::Source, Value::Str(s)) => format!("{} lines, use read_script", s.split('\n').count()).into(),
                            (P::Tracks, Value::Str(s)) => serde_json::from_str(s).unwrap_or(J::Null),
                            _ => show(v, d),
                        };
                        (p.id.name().to_string(), j)
                    })
                    .collect();
                let attrs: Map<String, J> = i.attrs.iter().map(|(k, v)| (k.clone(), show(v, d))).collect();
                let kids: Vec<String> = i.children.iter().map(|c| d.get(*c).unwrap()).map(|c| format!("{} ({})", c.name, c.class.name)).collect();
                text(serde_json::to_string_pretty(&json!({ "path": d.path(id), "class": i.class.name, "properties": props, "attributes": attrs, "tags": i.tags, "children": kids }))?)
            }
            "get_docs" => text(docs(a["name"].as_str().unwrap_or(""))?),
            "create_objects" => {
                let parent = match a["parent"].as_str() {
                    Some(p) => self.at_path(p)?,
                    None => self.scene,
                };
                let list = a["objects"].as_array().context("objects is missing")?;
                self.mark("");
                let (mut bad, mut made) = (vec![], vec![]);
                for o in list {
                    if let Some(id) = self.build(o, parent, &mut bad) {
                        made.push(id);
                    }
                }
                if made.is_empty() {
                    self.undo.pop();
                    bail!("nothing was created: {}", bad.join("; "));
                }
                let paths: Vec<String> = made.iter().map(|i| self.cur.path(*i)).collect();
                self.ex.reveal = made.last().copied();
                self.sel = made;
                done(format!("Created {}", paths.join(", ")), bad)
            }
            "set_properties" => {
                let list = a["changes"].as_array().context("changes is missing")?;
                let ids = list.iter().map(|c| self.at_path(str_arg(c, "path")?)).collect::<Result<Vec<_>>>()?;
                self.mark("");
                let mut bad = vec![];
                for (c, id) in list.iter().zip(&ids) {
                    if let Some(p) = c["properties"].as_object() {
                        self.apply(*id, p, &mut bad);
                    }
                    if let Some(t) = c["attributes"].as_object() {
                        for (k, v) in t {
                            match attribute(v) {
                                Some(v) => self.cur.set_attr(*id, k, v),
                                None => bad.push(format!("attribute {k}: use a number, text, true, false, null, [x, y, z] or \"#rrggbb\"")),
                            }
                        }
                    }
                    if let Some(t) = c["tags"].as_array() {
                        self.cur.get_mut(*id).unwrap().tags = t.iter().filter_map(|t| t.as_str().map(String::from)).collect();
                    }
                }
                self.sel = ids;
                self.tidy();
                done(format!("Changed {}", plural(list.len(), "object")), bad)
            }
            "delete_objects" => {
                let ids = a["paths"].as_array().context("paths is missing")?.iter().map(|p| self.at_path(p.as_str().unwrap_or(""))).collect::<Result<Vec<_>>>()?;
                if let Some(f) = ids.iter().find(|i| self.is_fixed(**i)) {
                    bail!("{} cannot be deleted", self.cur.path(*f));
                }
                let d = &self.cur;
                let scenes = ids.iter().filter(|i| d.get(**i).unwrap().is_a("Scene")).count();
                if scenes >= d.children(d.scenes).len() {
                    bail!("a project needs at least one scene");
                }
                self.mark("");
                for i in &ids {
                    self.cur.destroy(*i);
                }
                self.tidy();
                text(format!("Deleted {}", plural(ids.len(), "object")))
            }
            "move_object" => {
                let (id, to) = (self.at_path(str_arg(a, "path")?)?, self.at_path(str_arg(a, "parent")?)?);
                if self.is_fixed(id) {
                    bail!("{} has a fixed place", self.cur.path(id));
                }
                if self.cur.get(id).unwrap().is_a("Scene") != (to == self.cur.scenes) {
                    bail!("scenes live directly under Scenes, and everything else inside a scene, Storage or Global");
                }
                self.mark("");
                self.cur.set_parent(id, Some(to)).map_err(|e| anyhow!(e))?;
                text(format!("It is now {}", self.cur.path(id)))
            }
            "duplicate_object" => {
                let id = self.at_path(str_arg(a, "path")?)?;
                if self.is_fixed(id) {
                    bail!("{} cannot be copied", self.cur.path(id));
                }
                let count = a["count"].as_u64().unwrap_or(1).clamp(1, 500);
                let step = vec3(&a["offset"]).unwrap_or(Vec3::ZERO);
                let parent = self.cur.get(id).unwrap().parent.unwrap();
                let at = self.cur.world_cframe(id);
                self.mark("");
                let mut made = vec![];
                for k in 1..=count {
                    let n = self.free_name(parent, &self.name(id));
                    let c = self.cur.clone_tree(id).context("it is gone")?;
                    self.set(c, P::Name, Value::str(&n));
                    let _ = self.cur.set_parent(c, Some(parent));
                    if let Some(cf) = at.filter(|_| step != Vec3::ZERO) {
                        self.cur.pivot_to(c, CFrame::new(cf.pos + step * k as f32, cf.rot));
                    }
                    made.push(c);
                }
                let paths: Vec<String> = made.iter().map(|i| self.cur.path(*i)).collect();
                self.sel = made;
                text(format!("Created {}", paths.join(", ")))
            }
            "read_script" => {
                let id = self.script_at(str_arg(a, "path")?)?;
                let src = self.design().get(id).unwrap().str(P::Source);
                text(src.split('\n').enumerate().map(|(n, l)| format!("{:>4}  {l}\n", n + 1)).collect::<String>())
            }
            "write_script" => {
                let (path, src) = (str_arg(a, "path")?, str_arg(a, "source")?);
                let cls = a["class"].as_str().unwrap_or("Script");
                let id = match self.at_path(path) {
                    Ok(_) => self.script_at(path)?,
                    Err(_) => {
                        let mut n = names(path);
                        let name = n.pop().context("path is empty")?;
                        if !class(cls).is_some_and(|c| c.is_a("LuaSourceContainer") && c.creatable) {
                            bail!("{cls} is not a kind of script. Use Script or ModuleScript");
                        }
                        let up: String = n.iter().map(|n| format!("[\"{}\"]", n.replace('"', "\\\""))).collect();
                        let parent = if n.is_empty() { self.scene } else { self.at_path(&up)? };
                        self.mark("");
                        self.cur.add(cls, &name, parent)
                    }
                };
                self.mark("");
                self.set(id, P::Source, Value::str(&src.replace("\r\n", "\n")));
                self.ex.reveal = Some(id);
                self.script_report(id)
            }
            "edit_script" => {
                let id = self.script_at(str_arg(a, "path")?)?;
                let (old, new) = (str_arg(a, "old")?, str_arg(a, "new")?);
                let src = self.cur.get(id).unwrap().str(P::Source);
                match src.matches(old).count() {
                    1 if !old.is_empty() => {}
                    0 => bail!("the old text is not in the script. read_script shows it as it is now"),
                    n => bail!("the old text occurs {n} times. Include more of what is around it"),
                }
                self.mark("");
                self.set(id, P::Source, Value::str(&src.replacen(old, new, 1)));
                self.script_report(id)
            }
            "check" => {
                let v = check(&self.project.settings, self.design(), &self.project.files);
                text(if v.is_empty() { "No problems found.".into() } else { v.join("\n") })
            }
            "set_animation" => self.set_animation(a),
            "set_settings" => {
                let mut j = settings_json(&self.project.settings);
                let new = a["settings"].as_object().context("settings is missing")?;
                for (k, v) in new {
                    let old = j.get(k).with_context(|| format!("there is no setting {k}. get_project lists them"))?;
                    if std::mem::discriminant(old) != std::mem::discriminant(v) {
                        bail!("{k} is {old} now, so {v} does not fit");
                    }
                    j[k] = v.clone();
                }
                if let Some(q) = new.get("quality").and_then(|q| q.as_str()).filter(|q| !["Low", "Medium", "High", "Ultra"].contains(q)) {
                    bail!("quality is Low, Medium, High or Ultra, not {q}");
                }
                self.mark("");
                self.project.settings = settings_from(&j, &self.project.settings);
                text(serde_json::to_string_pretty(&settings_json(&self.project.settings))?)
            }
            "screenshot" => {
                let num = |k: &str, d: u32| a[k].as_u64().map_or(d, |v| v.clamp(64, 3840) as u32);
                let camera = match (vec3(&a["position"]), vec3(&a["look_at"])) {
                    (Some(p), Some(t)) if p != t => Some(CFrame::look_at(p, t)),
                    (Some(p), _) => Some(CFrame::new(p, self.cam.cframe().rot)),
                    (None, Some(t)) => Some(CFrame::look_at(self.cam.pos, t)),
                    _ => None,
                };
                let game = a["game"].as_bool() == Some(true);
                if game && !self.playing() {
                    bail!("the game is not playing. Use test_game with screenshot, or call play first");
                }
                if self.playing() && !game {
                    bail!("the game is playing. Pass game = true, or call stop first");
                }
                let i = shoot(self, Shot { size: (num("width", 1280), num("height", 720)), camera, game })?;
                Ok(vec![Content::Image(i)])
            }
            "play" => {
                if self.playing() {
                    return text("It is playing already.");
                }
                self.start(false);
                if !self.playing() {
                    bail!("it could not start: {}", self.log.last().map(format_log).unwrap_or_default());
                }
                text("The game is running in the editor window. get_output shows what it prints.")
            }
            "stop" => {
                self.stop();
                text("Stopped.")
            }
            "run_lua" => {
                let code = str_arg(a, "code")?;
                let p = self.play.as_mut().context("the game is not playing. Call play first, or use test_game with lua")?;
                self.log.extend(p.engine.take_log());
                p.engine.lua.eval(code);
                p.engine.flush();
                let new = p.engine.take_log();
                let out = new.iter().map(format_log).collect::<Vec<_>>().join("\n");
                self.log.extend(new);
                text(if out.is_empty() { "Done, nothing was printed.".into() } else { out })
            }
            "get_output" => {
                let n = a["lines"].as_u64().unwrap_or(50).clamp(1, 1000) as usize;
                let v: Vec<String> = self.log.iter().skip(self.log.len().saturating_sub(n)).map(format_log).collect();
                text(if v.is_empty() { "The output is empty.".into() } else { v.join("\n") })
            }
            "list_assets" => {
                let v = self.asset_list();
                text(format!("{}\n{}", self.folder.join("assets").display(), if v.is_empty() { "(empty)".into() } else { v.join("\n") }))
            }
            "undo" => {
                if self.undo.is_empty() {
                    bail!("there is nothing to undo");
                }
                self.undo();
                text("Undone.")
            }
            "save" => {
                if !self.save() {
                    bail!("{}", self.log.last().map(format_log).unwrap_or_default());
                }
                text(format!("Saved to {}", self.folder.display()))
            }
            "publish" => {
                let out = a["folder"].as_str().map_or(self.folder.join("build"), PathBuf::from);
                let linux = a["linux"].as_bool().unwrap_or(runtime(true).is_none());
                let windows = a["windows"].as_bool().unwrap_or(runtime(true).is_some());
                let how = if a["separate"].as_bool() == Some(true) { Bundle::Separate } else { Bundle::OneFile };
                let bad = check(&self.project.settings, self.design(), &self.project.files);
                if !bad.is_empty() {
                    bail!("fix these first:\n{}", bad.join("\n"));
                }
                let r = self.publish_to(&out, windows, linux, how);
                let t = r.iter().map(|r| r.1.clone()).collect::<Vec<_>>().join("\n");
                if r.iter().any(|r| !r.0) || r.is_empty() {
                    bail!("{t}");
                }
                text(t)
            }
            t => bail!("there is no tool {t}"),
        }
    }
    fn script_at(&self, path: &str) -> Result<Id> {
        let id = self.at_path(path)?;
        if !self.design().get(id).unwrap().is_a("LuaSourceContainer") {
            bail!("{} is a {}, not a script", self.design().path(id), self.design().get(id).unwrap().class.name);
        }
        Ok(id)
    }
    fn script_report(&self, id: Id) -> Answer {
        let (i, path) = (self.cur.get(id).unwrap(), self.cur.path(id));
        match crate::lua::check_syntax(&i.str(P::Source)) {
            Some((line, e)) => text(format!("Written to {path}, but it has a syntax error in line {line}: {e}")),
            None => text(format!("Written to {path}. No syntax errors.")),
        }
    }
    /// Makes one object from `{Class, Name, Props, Children}`.
    fn build(&mut self, o: &J, parent: Id, bad: &mut Vec<String>) -> Option<Id> {
        let cls = o["Class"].as_str().unwrap_or("");
        let up = self.cur.get(parent)?;
        if cls == "Character" {
            let n = self.free_name(parent, o["Name"].as_str().unwrap_or("Character"));
            let id = crate::character::build_default(&mut self.cur, &n);
            if let Some(p) = vec3(&o["Props"]["Position"]) {
                self.cur.pivot_to(id, CFrame::new(p, glam::Quat::IDENTITY));
            }
            let _ = self.cur.set_parent(id, Some(parent));
            return Some(id);
        }
        let Some(c) = class(cls).filter(|c| c.creatable) else {
            bad.push(format!("\"{cls}\" is not a class that can be created"));
            return None;
        };
        if c.is_a("Scene") != (parent == self.cur.scenes) || parent == self.cur.root || up.class.name == "Players" {
            bad.push(format!("a {cls} cannot be in {}. Scenes go in Scenes, everything else in a scene, Storage or Global", self.cur.path(parent)));
            return None;
        }
        let n = self.free_name(parent, o["Name"].as_str().filter(|n| !n.is_empty()).unwrap_or(cls));
        let id = self.cur.add(cls, &n, parent);
        for k in o.as_object()?.keys().filter(|k| !["Class", "Name", "Props", "Children", "Attributes", "Tags"].contains(&k.as_str())) {
            bad.push(format!("{n}: {k} is not read here. Properties go in Props"));
        }
        if let Some(p) = o["Props"].as_object() {
            self.apply(id, p, bad);
        }
        for (k, v) in o["Attributes"].as_object().into_iter().flatten() {
            if let Some(v) = attribute(v) {
                self.cur.set_attr(id, k, v);
            }
        }
        if let Some(t) = o["Tags"].as_array() {
            self.cur.get_mut(id)?.tags = t.iter().filter_map(|t| t.as_str().map(String::from)).collect();
        }
        for k in o["Children"].as_array().into_iter().flatten() {
            self.build(k, id, bad);
        }
        Some(id)
    }
    fn set_animation(&mut self, a: &J) -> Answer {
        let owner = self.at_path(str_arg(a, "parent")?)?;
        let name = str_arg(a, "name")?;
        let mut anim = Anim { origin: self.cur.world_cframe(owner), ..Default::default() };
        for t in a["tracks"].as_array().context("tracks is missing")? {
            let target = t["target"].as_str().unwrap_or("");
            let prop = t["property"].as_str().context("a track has no property")?;
            let id = find_target(&self.cur, owner, target).with_context(|| format!("there is no {target} in {}", self.cur.path(owner)))?;
            let i = self.cur.get(id).unwrap();
            let p = P::from_name(prop).filter(|p| crate::animation::can_animate(&self.cur, id, *p)).with_context(|| format!("{}.{prop} cannot be animated", i.class.name))?;
            let ty = i.class.prop(p).unwrap().ty;
            let mut tr = Track { target: target.into(), prop: p, keys: vec![] };
            for k in t["keys"].as_array().context("a track has no keys")? {
                let time = k["time"].as_f64().filter(|t| *t >= 0.0).context("a key has no time")? as f32;
                let value = json_value(&k["value"], ty).with_context(|| format!("{target}.{prop} at {time}: expected {}, got {}", ty.label(), k["value"]))?;
                // Enum items are kept by name.
                let value = if type_of(&value) == "string" { Value::str(k["value"].as_str().unwrap_or("")) } else { value };
                let (s, d) = (k["style"].as_str().unwrap_or("Sine"), k["direction"].as_str().unwrap_or("InOut"));
                let style = style_named(s).with_context(|| format!("unknown style {s}"))?;
                tr.keys.push(AnimKey { time, value, style, dir: dir_named(d).with_context(|| format!("unknown direction {d}"))? });
            }
            tr.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            anim.tracks.push(tr);
        }
        for m in a["markers"].as_array().into_iter().flatten() {
            anim.markers.push((m["time"].as_f64().context("a marker has no time")? as f32, m["name"].as_str().context("a marker has no name")?.into()));
        }
        anim.markers.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(o) = self.cur.find(owner, name).filter(|o| !self.cur.get(*o).unwrap().is_a("Animation")) {
            bail!("{} is not an animation", self.cur.path(o));
        }
        self.mark("");
        let id = self.cur.find(owner, name).unwrap_or_else(|| self.cur.add("Animation", name, owner));
        let len = a["length"].as_f64().map_or(anim.last_key(), |l| l as f32).max(0.05);
        self.set(id, P::Length, Value::Num((len as f64 * 1000.0).round() / 1000.0));
        for (k, p) in [("looped", P::Looped), ("autoplay", P::Playing)] {
            if let Some(b) = a[k].as_bool() {
                self.set(id, p, Value::Bool(b));
            }
        }
        self.store_animation(id, anim);
        text(format!("{} is ready, {len} seconds long. Play it with :Play().", self.cur.path(id)))
    }
}
fn done(t: String, bad: Vec<String>) -> Answer {
    text(if bad.is_empty() { t } else { format!("{t}\nProblems:\n{}", bad.join("\n")) })
}
fn attribute(v: &J) -> Option<Value> {
    Some(match v {
        J::Null => Value::Nil,
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => Value::Num(n.as_f64()?),
        J::String(s) => parse_hex(s).filter(|_| s.starts_with('#')).map(Value::Color).unwrap_or(Value::str(s)),
        _ => Value::Vec3(vec3(v)?),
    })
}
fn settings_json(s: &crate::project::Settings) -> J {
    json!({
        "name": s.name, "version": s.version, "startScene": s.start_scene, "icon": s.icon,
        "width": s.width, "height": s.height, "fullscreen": s.fullscreen, "vsync": s.vsync, "resizable": s.resizable,
        "maxFps": s.max_fps, "showFps": s.show_fps, "fullscreenKey": s.fullscreen_key, "pauseInBackground": s.pause_in_background,
        "quality": s.quality, "renderScale": s.render_scale, "hdrOutput": s.hdr_output, "shadows": s.shadows,
        "ambientOcclusion": s.ambient_occlusion, "antialiasing": s.antialiasing, "volume": s.volume,
        "muteInBackground": s.mute_in_background, "mouseSpeed": s.mouse_speed, "invertY": s.invert_y,
    })
}
fn settings_from(j: &J, old: &crate::project::Settings) -> crate::project::Settings {
    let st = |k: &str| j[k].as_str().unwrap_or_default().to_string();
    let yes = |k: &str| j[k].as_bool().unwrap_or_default();
    let num = |k: &str, a: f64, b: f64| j[k].as_f64().unwrap_or(a).clamp(a, b);
    crate::project::Settings {
        name: st("name"),
        version: st("version"),
        start_scene: st("startScene"),
        icon: st("icon"),
        width: num("width", 320.0, 7680.0) as u32,
        height: num("height", 240.0, 4320.0) as u32,
        fullscreen: yes("fullscreen"),
        vsync: yes("vsync"),
        resizable: yes("resizable"),
        max_fps: num("maxFps", 0.0, 1000.0) as u32,
        show_fps: yes("showFps"),
        fullscreen_key: yes("fullscreenKey"),
        pause_in_background: yes("pauseInBackground"),
        quality: st("quality"),
        render_scale: num("renderScale", 0.25, 2.0) as f32,
        hdr_output: yes("hdrOutput"),
        shadows: yes("shadows"),
        ambient_occlusion: yes("ambientOcclusion"),
        antialiasing: yes("antialiasing"),
        volume: num("volume", 0.0, 1.0) as f32,
        mute_in_background: yes("muteInBackground"),
        mouse_speed: num("mouseSpeed", 0.05, 10.0) as f32,
        invert_y: yes("invertY"),
        ..old.clone()
    }
}
fn docs(name: &str) -> Result<String> {
    if let Some(c) = class(name) {
        let mut o = class_page(c);
        // What it inherits matters as much as what it adds.
        for l in c.lineage.iter().filter(|l| **l != c.name) {
            o += &class_page(class(l).unwrap());
        }
        return Ok(o);
    }
    for (n, d, m) in api::LIBS.iter().chain(api::TYPES) {
        if n.eq_ignore_ascii_case(name) {
            return Ok(format!("## {n}\n{d}\n{}", m.iter().map(|(s, d)| format!("- {s}: {d}\n")).collect::<String>()));
        }
    }
    if let Some((n, items)) = ENUMS.iter().find(|e| e.0.eq_ignore_ascii_case(name.trim_start_matches("Enum."))) {
        return Ok(format!("Enum.{n}: {}", items.join(", ")));
    }
    let classes: Vec<&str> = schema().classes.iter().filter(|c| c.creatable).map(|c| c.name).collect();
    let libs: Vec<&str> = api::LIBS.iter().chain(api::TYPES).map(|l| l.0).collect();
    let enums: Vec<&str> = ENUMS.iter().map(|e| e.0).collect();
    let globals: String = api::GLOBALS.iter().map(|(n, d)| format!("- {n}: {d}\n")).collect();
    let all = format!("Classes: {}\n\nLibraries and types: {}\n\nEnums: {}\n\nGlobals:\n{globals}", classes.join(", "), libs.join(", "), enums.join(", "));
    if name.is_empty() {
        return Ok(all);
    }
    bail!("there is nothing called {name}.\n{all}")
}
/// An editor without a window, for when none is open. Changes are saved right away.
pub struct Alone {
    pub ed: Editor,
    r: Option<Renderer>,
}
impl Alone {
    pub fn open(folder: PathBuf) -> Result<Alone> {
        Ok(Alone { ed: Editor::open(folder)?, r: None })
    }
    pub fn create(folder: &std::path::Path, t: &str) -> Result<Alone> {
        let t = template::Template::parse(t).with_context(|| format!("there is no template {t}. Use blank, base, player or demo"))?;
        let name = folder.file_name().context("name the new folder")?.to_string_lossy().to_string();
        template::create_as(folder, &name, t)?;
        Alone::open(folder.into())
    }
    pub fn call(&mut self, tool: &str, a: &J) -> Answer {
        if matches!(tool, "play" | "run_lua" | "stop") {
            bail!("no editor window is open, so there is nothing to play in. Use test_game");
        }
        if tool == "test_game" {
            return test_game(self.ed.snapshot(), a);
        }
        let r = &mut self.r;
        let out = self.ed.call_tool(tool, a, &mut |e, s| {
            if r.is_none() {
                *r = Some(play::offscreen(Quality::of(&e.project.settings))?);
            }
            shoot(e, r.as_mut().unwrap(), s)
        })?;
        if self.ed.dirty && !self.ed.save() {
            bail!("the change could not be saved: {}", self.ed.log.last().map(format_log).unwrap_or_default());
        }
        Ok(out)
    }
}
/// Draws what a `Shot` asks for.
pub fn shoot(e: &Editor, r: &mut Renderer, s: Shot) -> Result<image::RgbaImage> {
    let (w, h) = s.size;
    let size = Vec2::new(w as f32, h as f32);
    if s.game {
        let p = e.play.as_ref().context("the game is not playing")?;
        let world = p.engine.world.borrow();
        let mut f = play::frame(&world).context("the scene has no camera")?;
        if let Some(c) = s.camera {
            f.view = crate::engine::view_from(&c, viewport::FOV, size);
            f.nodes = &[];
        } else {
            // The interface was laid out for the shape of the editor's view.
            let v = world.viewport;
            return r.picture(&f, v.x as u32, v.y as u32);
        }
        return r.picture(&f, w, h);
    }
    let cam = s.camera.unwrap_or(e.cam.cframe());
    let v = crate::engine::view_from(&cam, viewport::FOV, size);
    let nodes = if s.camera.is_none() { crate::ui::layout(&e.cur, e.scene, crate::ui::canvas_size(size), None) } else { vec![] };
    let f = Frame {
        dom: &e.cur,
        scene: e.scene,
        files: &e.project.files,
        view: v,
        time: e.time,
        particles: Some(&e.particles),
        nodes: &nodes,
        ui: Default::default(),
        hide: None,
        grid: false,
        render_scale: 1.0,
    };
    r.picture(&f, w, h)
}
