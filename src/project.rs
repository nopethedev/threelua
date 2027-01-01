//! Loading and saving project folders, plus the packed form embedded in published games.
//!
//! ```text
//! MyGame/
//!   project.json        name, start scene, window and graphics settings
//!   scenes/Menu.json    one file per scene, scripts included
//!   storage.json        prefabs and modules
//!   global.json         scripts that outlive scenes
//!   assets/             images, meshes, sounds
//! ```
use crate::dom::{Dom, Id};
use crate::schema::P;
use crate::types::*;
use anyhow::{anyhow, bail, Context, Result};
use glam::{Vec2, Vec3};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a project's files come from: a folder, or an archive inside a published exe.
#[derive(Clone)]
pub enum Files {
    Dir(PathBuf),
    Pack(Arc<BTreeMap<String, Vec<u8>>>),
}
impl Files {
    pub fn read(&self, rel: &str) -> Result<Vec<u8>> {
        let clean = clean_path(rel)?;
        match self {
            Files::Dir(d) => std::fs::read(d.join(&clean)).with_context(|| format!("cannot read {clean}")),
            Files::Pack(p) => p.get(&clean).cloned().ok_or_else(|| anyhow!("{clean} is not in the published game")),
        }
    }
    pub fn exists(&self, rel: &str) -> bool {
        match (self, clean_path(rel)) {
            (Files::Dir(d), Ok(c)) => d.join(c).is_file(),
            (Files::Pack(p), Ok(c)) => p.contains_key(&c),
            _ => false,
        }
    }
    pub fn dir(&self) -> Option<&Path> {
        match self {
            Files::Dir(d) => Some(d),
            _ => None,
        }
    }
}
/// Normalises a project-relative path and refuses anything that leaves the project.
pub fn clean_path(rel: &str) -> Result<String> {
    let r = rel.replace('\\', "/");
    if r.starts_with('/') || r.contains(':') || r.split('/').any(|s| s == "..") {
        bail!("{rel} is outside the project folder");
    }
    Ok(r.split('/').filter(|s| !s.is_empty() && *s != ".").collect::<Vec<_>>().join("/"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    pub version: String,
    pub start_scene: String,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub vsync: bool,
    /// Low, Medium, High or Ultra.
    pub quality: String,
    pub render_scale: f32,
    pub hdr_output: bool,
    pub icon: String,
    /// Players may drag the window edges.
    pub resizable: bool,
    /// Frames per second the game never exceeds. 0 means no limit.
    pub max_fps: u32,
    pub show_fps: bool,
    /// F11 and Alt+Enter switch to fullscreen.
    pub fullscreen_key: bool,
    /// Stop the game while another window is in front.
    pub pause_in_background: bool,
    pub shadows: bool,
    pub ambient_occlusion: bool,
    pub antialiasing: bool,
    /// Loudness of everything, 0 to 1.
    pub volume: f32,
    pub mute_in_background: bool,
    /// Multiplies how far the mouse turns the camera.
    pub mouse_speed: f32,
    pub invert_y: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "My Game".into(),
            version: "1.0.0".into(),
            start_scene: String::new(),
            width: 1280,
            height: 720,
            fullscreen: false,
            vsync: true,
            quality: "High".into(),
            render_scale: 1.0,
            hdr_output: false,
            icon: String::new(),
            resizable: true,
            max_fps: 0,
            show_fps: false,
            fullscreen_key: true,
            pause_in_background: false,
            shadows: true,
            ambient_occlusion: true,
            antialiasing: true,
            volume: 1.0,
            mute_in_background: false,
            mouse_speed: 1.0,
            invert_y: false,
        }
    }
}

#[derive(Clone)]
pub struct Project {
    pub settings: Settings,
    pub dom: Dom,
    pub files: Files,
}

fn f(v: f32) -> J {
    // Shortest text that reads back as the same f32, so files stay free of 0.30000001.
    serde_json::from_str(&format!("{v}")).unwrap_or(J::Null)
}
fn col(c: Vec3) -> J {
    let u = c * 255.0;
    if (u - u.round()).abs().max_element() < 0.01 && u.min_element() >= 0.0 && u.max_element() <= 255.5 {
        J::String(hex(c))
    } else {
        json!([f(c.x), f(c.y), f(c.z)])
    }
}
fn fa(j: &J) -> Option<Vec<f32>> {
    j.as_array()?.iter().map(|v| v.as_f64().map(|v| v as f32)).collect()
}
fn un_col(j: &J) -> Option<Vec3> {
    match j {
        J::String(s) => parse_hex(s),
        _ => fa(j).filter(|a| a.len() == 3).map(|a| Vec3::new(a[0], a[1], a[2])),
    }
}

/// A single value as it appears in save files. References are lost.
pub fn value_json(v: &Value) -> J {
    to_json(v, &HashMap::new())
}
pub fn json_value(j: &J, ty: PType) -> Option<Value> {
    from_json(j, ty)
}
fn to_json(v: &Value, ids: &HashMap<Id, String>) -> J {
    match v {
        Value::Nil => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                json!(*n as i64)
            } else {
                json!(n)
            }
        }
        Value::Str(s) => J::String(s.to_string()),
        Value::Vec3(v) => json!([f(v.x), f(v.y), f(v.z)]),
        Value::Vec2(v) => json!([f(v.x), f(v.y)]),
        Value::Color(c) => col(*c),
        Value::UDim(u) => json!([f(u.scale), f(u.offset)]),
        Value::UDim2(u) => json!([f(u.x.scale), f(u.x.offset), f(u.y.scale), f(u.y.offset)]),
        Value::Range(a, b) => json!([f(*a), f(*b)]),
        Value::Enum(e) => J::String(e.name().into()),
        Value::Ref(r) => r.and_then(|r| ids.get(&r)).map(|s| J::String(s.clone())).unwrap_or(J::Null),
        Value::CFrame(c) => {
            let r = c.rot;
            json!([f(c.pos.x), f(c.pos.y), f(c.pos.z), f(r.x), f(r.y), f(r.z), f(r.w)])
        }
        Value::NumSeq(s) => J::Array(s.iter().map(|(t, v)| json!([f(*t), f(*v)])).collect()),
        Value::ColorSeq(s) => J::Array(s.iter().map(|(t, v)| json!([f(*t), col(*v)])).collect()),
    }
}
fn from_json(j: &J, ty: PType) -> Option<Value> {
    Some(match ty {
        PType::Bool => Value::Bool(j.as_bool()?),
        PType::Num => Value::Num(j.as_f64()?),
        PType::OptNum => j.as_f64().map(Value::Num).unwrap_or(Value::Nil),
        PType::Str => Value::str(j.as_str()?),
        PType::Vec3 => fa(j).filter(|a| a.len() == 3).map(|a| Value::Vec3(Vec3::new(a[0], a[1], a[2])))?,
        PType::Vec2 => fa(j).filter(|a| a.len() == 2).map(|a| Value::Vec2(Vec2::new(a[0], a[1])))?,
        PType::Color => Value::Color(un_col(j)?),
        PType::UDim => fa(j).filter(|a| a.len() == 2).map(|a| Value::UDim(UDim::new(a[0], a[1])))?,
        PType::UDim2 => fa(j).filter(|a| a.len() == 4).map(|a| Value::UDim2(UDim2::new(a[0], a[1], a[2], a[3])))?,
        PType::Range => match j.as_f64() {
            Some(n) => Value::Range(n as f32, n as f32),
            None => fa(j).filter(|a| a.len() == 2).map(|a| Value::Range(a[0], a[1]))?,
        },
        PType::Enum(t) => Value::Enum(EnumVal::parse(t, j.as_str()?)?),
        PType::Ref => Value::Ref(None),
        PType::CFrame => fa(j).filter(|a| a.len() == 7).map(|a| {
            let q = glam::Quat::from_xyzw(a[3], a[4], a[5], a[6]);
            Value::CFrame(Box::new(CFrame::new(Vec3::new(a[0], a[1], a[2]), q.normalize())))
        })?,
        PType::NumSeq => {
            let mut v = vec![];
            for k in j.as_array()? {
                v.push((k.get(0)?.as_f64()? as f32, k.get(1)?.as_f64()? as f32));
            }
            Value::NumSeq(Arc::new(v))
        }
        PType::ColorSeq => {
            let mut v = vec![];
            for k in j.as_array()? {
                v.push((k.get(0)?.as_f64()? as f32, un_col(k.get(1)?)?));
            }
            Value::ColorSeq(Arc::new(v))
        }
    })
}
/// Attributes have no schema, so they are stored as `{"Vector3": [..]}` unless JSON already
/// says everything (strings, numbers, booleans).
fn attr_to_json(v: &Value) -> J {
    match v {
        Value::Bool(_) | Value::Num(_) | Value::Str(_) => to_json(v, &HashMap::new()),
        _ => json!({ v.type_name(): to_json(v, &HashMap::new()) }),
    }
}
fn attr_from_json(j: &J) -> Option<Value> {
    match j {
        J::Bool(b) => Some(Value::Bool(*b)),
        J::Number(n) => Some(Value::Num(n.as_f64()?)),
        J::String(s) => Some(Value::str(s)),
        J::Object(o) => {
            let (k, v) = o.iter().next()?;
            let ty = match k.as_str() {
                "Vector3" => PType::Vec3,
                "Vector2" => PType::Vec2,
                "Color3" => PType::Color,
                "UDim" => PType::UDim,
                "UDim2" => PType::UDim2,
                "NumberRange" => PType::Range,
                "CFrame" => PType::CFrame,
                "NumberSequence" => PType::NumSeq,
                "ColorSequence" => PType::ColorSeq,
                _ => return None,
            };
            from_json(v, ty)
        }
        _ => None,
    }
}

/// Serialises one subtree. Only properties that differ from their default are written.
pub fn tree_to_json(dom: &Dom, id: Id) -> J {
    let mut targets: Vec<Id> = vec![];
    let mut scan = |i: &crate::dom::Instance| {
        for (_, v) in i.props() {
            if let Value::Ref(Some(r)) = v {
                if !targets.contains(r) {
                    targets.push(*r);
                }
            }
        }
    };
    if let Some(i) = dom.get(id) {
        scan(i);
    }
    dom.walk(id, &mut |_, i| scan(i));
    targets.retain(|t| *t == id || dom.is_descendant(*t, id));
    let ids: HashMap<Id, String> = targets.iter().enumerate().map(|(n, t)| (*t, format!("ref{}", n + 1))).collect();
    node_json(dom, id, &ids)
}
fn node_json(dom: &Dom, id: Id, ids: &HashMap<Id, String>) -> J {
    let i = dom.get(id).expect("live instance");
    let mut o = Map::new();
    o.insert("Class".into(), i.class.name.into());
    o.insert("Name".into(), i.name.to_string().into());
    if let Some(r) = ids.get(&id) {
        o.insert("Id".into(), r.clone().into());
    }
    let mut props = Map::new();
    for (d, v) in i.props() {
        if *v == d.default {
            continue;
        }
        let j = match (d.id, v) {
            // One array entry per line keeps scripts readable in diffs.
            (P::Source, Value::Str(s)) => J::Array(s.split('\n').map(|l| J::String(l.into())).collect()),
            // Keyframes are stored as real JSON, not as text inside JSON.
            (P::Tracks, Value::Str(s)) => serde_json::from_str(s).unwrap_or(J::String(s.to_string())),
            _ => to_json(v, ids),
        };
        props.insert(d.id.name().into(), j);
    }
    if !props.is_empty() {
        o.insert("Props".into(), J::Object(props));
    }
    if !i.attrs.is_empty() {
        let a: Map<String, J> = i.attrs.iter().map(|(k, v)| (k.clone(), attr_to_json(v))).collect();
        o.insert("Attributes".into(), J::Object(a));
    }
    if !i.tags.is_empty() {
        o.insert("Tags".into(), json!(i.tags));
    }
    if !i.children.is_empty() {
        o.insert("Children".into(), J::Array(i.children.iter().map(|c| node_json(dom, *c, ids)).collect()));
    }
    J::Object(o)
}

/// Rebuilds a subtree, returned unparented. Unknown properties become warnings, not errors,
/// so projects survive engine updates.
pub fn tree_from_json(dom: &mut Dom, j: &J, warnings: &mut Vec<String>) -> Result<Id> {
    let mut ids = HashMap::new();
    let mut refs = vec![];
    let id = node_from_json(dom, j, &mut ids, &mut refs, warnings)?;
    for (owner, p, target) in refs {
        match ids.get(&target) {
            Some(t) => {
                let _ = dom.set(owner, p, Value::Ref(Some(*t)));
            }
            None => warnings.push(format!("{}: {} points at a missing object", dom.path(owner), p.name())),
        }
    }
    Ok(id)
}
fn node_from_json(
    dom: &mut Dom,
    j: &J,
    ids: &mut HashMap<String, Id>,
    refs: &mut Vec<(Id, P, String)>,
    warnings: &mut Vec<String>,
) -> Result<Id> {
    let class = j["Class"].as_str().context("object without a Class")?;
    let id = dom.try_create(class).ok_or_else(|| anyhow!("unknown class {class}"))?;
    if let Some(n) = j["Name"].as_str() {
        dom.get_mut(id).unwrap().name = Arc::from(n);
    }
    if let Some(r) = j["Id"].as_str() {
        ids.insert(r.into(), id);
    }
    if let Some(props) = j["Props"].as_object() {
        for (k, v) in props {
            let def = P::from_name(k).and_then(|p| dom.get(id).unwrap().class.prop(p));
            let Some(def) = def else {
                warnings.push(format!("{class}: unknown property {k}"));
                continue;
            };
            if def.ty == PType::Ref {
                if let Some(s) = v.as_str() {
                    refs.push((id, def.id, s.into()));
                }
                continue;
            }
            let value = match (def.id, v) {
                (P::Source, J::Array(lines)) => {
                    let l: Vec<&str> = lines.iter().map(|l| l.as_str().unwrap_or("")).collect();
                    Some(Value::str(&l.join("\n")))
                }
                (P::Tracks, J::Object(_)) => Some(Value::str(&v.to_string())),
                _ => from_json(v, def.ty),
            };
            match value {
                Some(v) => {
                    if let Err(e) = dom.set(id, def.id, v) {
                        warnings.push(e);
                    }
                }
                None => warnings.push(format!("{class}.{k}: expected {}", def.ty.label())),
            }
        }
    }
    if let Some(a) = j["Attributes"].as_object() {
        for (k, v) in a {
            if let Some(v) = attr_from_json(v) {
                dom.set_attr(id, k, v);
            }
        }
    }
    if let Some(t) = j["Tags"].as_array() {
        dom.get_mut(id).unwrap().tags = t.iter().filter_map(|t| t.as_str().map(String::from)).collect();
    }
    if let Some(c) = j["Children"].as_array() {
        for c in c {
            match node_from_json(dom, c, ids, refs, warnings) {
                Ok(k) => dom.set_parent(k, Some(id)).map_err(|e| anyhow!(e))?,
                Err(e) => warnings.push(format!("{class}: {e}")),
            }
        }
    }
    Ok(id)
}

fn file_name(name: &str, used: &mut HashSet<String>) -> String {
    let base: String =
        name.chars().map(|c| if c.is_alphanumeric() || " _-".contains(c) { c } else { '_' }).collect::<String>();
    let base = if base.trim().is_empty() { "Scene".to_string() } else { base.trim().to_string() };
    let mut n = base.clone();
    let mut i = 2;
    while !used.insert(n.to_lowercase()) {
        n = format!("{base}_{i}");
        i += 1;
    }
    n
}

impl Project {
    pub fn empty(files: Files) -> Self {
        Project { settings: Settings::default(), dom: Dom::new(), files }
    }

    pub fn open(path: &Path) -> Result<(Project, Vec<String>)> {
        let dir = if path.file_name().is_some_and(|n| n == "project.json") {
            path.parent().unwrap_or(Path::new("."))
        } else {
            path
        };
        if !dir.join("project.json").is_file() {
            bail!("{} is not a ThreeLua project (no project.json in it)", dir.display());
        }
        Self::load(Files::Dir(dir.to_path_buf()))
    }

    pub fn load(files: Files) -> Result<(Project, Vec<String>)> {
        let parse = |p: &str| -> Result<J> {
            serde_json::from_slice(&files.read(p)?).with_context(|| format!("{p} is not valid JSON"))
        };
        let j = parse("project.json")?;
        let d = Settings::default();
        let st = |j: &J, d: &str| j.as_str().unwrap_or(d).to_string();
        let w = &j["window"];
        let g = &j["graphics"];
        let (a, m) = (&j["audio"], &j["input"]);
        let yes = |j: &J, d: bool| j.as_bool().unwrap_or(d);
        let settings = Settings {
            name: st(&j["name"], &d.name),
            version: st(&j["version"], &d.version),
            start_scene: st(&j["startScene"], ""),
            width: w["width"].as_u64().unwrap_or(1280).clamp(160, 16384) as u32,
            height: w["height"].as_u64().unwrap_or(720).clamp(120, 16384) as u32,
            fullscreen: w["fullscreen"].as_bool().unwrap_or(false),
            vsync: w["vsync"].as_bool().unwrap_or(true),
            quality: st(&g["quality"], "High"),
            render_scale: g["renderScale"].as_f64().unwrap_or(1.0).clamp(0.25, 2.0) as f32,
            hdr_output: g["hdrOutput"].as_bool().unwrap_or(false),
            icon: st(&j["icon"], ""),
            resizable: yes(&w["resizable"], true),
            max_fps: w["maxFps"].as_u64().unwrap_or(0).min(1000) as u32,
            show_fps: yes(&w["showFps"], false),
            fullscreen_key: yes(&w["fullscreenKey"], true),
            pause_in_background: yes(&w["pauseInBackground"], false),
            shadows: yes(&g["shadows"], true),
            ambient_occlusion: yes(&g["ambientOcclusion"], true),
            antialiasing: yes(&g["antialiasing"], true),
            volume: a["volume"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32,
            mute_in_background: yes(&a["muteInBackground"], false),
            mouse_speed: m["mouseSpeed"].as_f64().unwrap_or(1.0).clamp(0.05, 10.0) as f32,
            invert_y: yes(&m["invertY"], false),
        };
        let mut warnings = vec![];
        let mut dom = Dom::new();
        for s in j["scenes"].as_array().context("project.json has no scenes list")? {
            let name = s.as_str().context("scene names must be strings")?;
            let sj = parse(&format!("scenes/{name}.json"))?;
            let id = tree_from_json(&mut dom, &sj, &mut warnings).with_context(|| format!("in scenes/{name}.json"))?;
            if !dom.get(id).unwrap().is_a("Scene") {
                bail!("scenes/{name}.json does not hold a Scene");
            }
            dom.set_parent(id, Some(dom.scenes)).unwrap();
        }
        for (file, target) in [("storage.json", dom.storage), ("global.json", dom.global)] {
            if files.exists(file) {
                let t = tree_from_json(&mut dom, &parse(file)?, &mut warnings)?;
                for c in dom.children(t).to_vec() {
                    dom.set_parent(c, Some(target)).unwrap();
                }
                dom.destroy(t);
            }
        }
        if let Some(p) = j["players"].as_object() {
            for (k, v) in p {
                let def = P::from_name(k).and_then(|p| dom.get(dom.players).unwrap().class.prop(p));
                if let Some((id, v)) = def.and_then(|d| Some((d.id, from_json(v, d.ty)?))) {
                    let _ = dom.set(dom.players, id, v);
                }
            }
        }
        Ok((Project { settings, dom, files }, warnings))
    }

    /// Writes everything to its folder. Scene files whose scene was removed are deleted.
    pub fn save(&self) -> Result<()> {
        let Files::Dir(dir) = &self.files else { bail!("a published game cannot be saved") };
        std::fs::create_dir_all(dir.join("scenes"))?;
        std::fs::create_dir_all(dir.join("assets"))?;
        let old: Vec<String> = std::fs::read(dir.join("project.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<J>(&b).ok())
            .and_then(|j| Some(j["scenes"].as_array()?.iter().filter_map(|s| s.as_str().map(String::from)).collect()))
            .unwrap_or_default();
        let write = |p: &str, j: &J| -> Result<()> {
            // Write next to the target, then swap, so a crash cannot leave half a file.
            let path = dir.join(p);
            let tmp = dir.join(format!("{p}.tmp"));
            std::fs::write(&tmp, serde_json::to_string_pretty(j)? + "\n")?;
            std::fs::rename(&tmp, &path).with_context(|| format!("cannot write {}", path.display()))?;
            Ok(())
        };
        let mut used = HashSet::new();
        let mut scenes = vec![];
        for s in self.dom.children(self.dom.scenes) {
            let name = file_name(&self.dom.get(*s).unwrap().name, &mut used);
            write(&format!("scenes/{name}.json"), &tree_to_json(&self.dom, *s))?;
            scenes.push(name);
        }
        write("storage.json", &tree_to_json(&self.dom, self.dom.storage))?;
        write("global.json", &tree_to_json(&self.dom, self.dom.global))?;
        let s = &self.settings;
        let players = node_json(&self.dom, self.dom.players, &HashMap::new());
        let j = json!({
            "name": s.name, "version": s.version, "engine": env!("CARGO_PKG_VERSION"),
            "startScene": s.start_scene, "icon": s.icon, "scenes": scenes,
            "window": {
                "width": s.width, "height": s.height, "fullscreen": s.fullscreen, "vsync": s.vsync, "resizable": s.resizable,
                "maxFps": s.max_fps, "showFps": s.show_fps, "fullscreenKey": s.fullscreen_key, "pauseInBackground": s.pause_in_background,
            },
            "graphics": {
                "quality": s.quality, "renderScale": f(s.render_scale), "hdrOutput": s.hdr_output,
                "shadows": s.shadows, "ambientOcclusion": s.ambient_occlusion, "antialiasing": s.antialiasing,
            },
            "audio": { "volume": f(s.volume), "muteInBackground": s.mute_in_background },
            "input": { "mouseSpeed": f(s.mouse_speed), "invertY": s.invert_y },
            "players": players.get("Props").cloned().unwrap_or(json!({})),
        });
        write("project.json", &j)?;
        for o in old {
            if !scenes.iter().any(|s| s.eq_ignore_ascii_case(&o)) && clean_path(&o).is_ok() {
                let _ = std::fs::remove_file(dir.join("scenes").join(format!("{o}.json")));
            }
        }
        Ok(())
    }

    /// The scene the game starts in.
    pub fn start_scene(&self) -> Option<Id> {
        self.dom.find(self.dom.scenes, &self.settings.start_scene).or(self.dom.children(self.dom.scenes).first().copied())
    }
}

// ---------------------------------------------------------------- publishing

const MAGIC: &[u8; 8] = b"3LUAPAK1";

/// Every file a published game needs: its path inside the project and where it is now.
fn game_files(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    fn collect(base: &Path, d: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(d)?.collect::<std::io::Result<_>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            // Symlinks are skipped: they could pull in files from outside the project.
            let t = e.file_type()?;
            if t.is_dir() {
                collect(base, &p, out)?;
            } else if t.is_file() {
                out.push((p.strip_prefix(base)?.to_string_lossy().replace('\\', "/"), p));
            }
        }
        Ok(())
    }
    let mut files = vec![];
    for top in ["project.json", "storage.json", "global.json"] {
        if dir.join(top).is_file() {
            files.push((top.to_string(), dir.join(top)));
        }
    }
    for sub in ["scenes", "assets"] {
        if dir.join(sub).is_dir() {
            collect(dir, &dir.join(sub), &mut files)?;
        }
    }
    Ok(files)
}
/// The same files as one blob.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>> {
    let files = game_files(dir)?;
    let mut out = (files.len() as u32).to_le_bytes().to_vec();
    for (name, path) in files {
        let data = std::fs::read(&path)?;
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend(data);
    }
    Ok(out)
}
pub fn unpack(b: &[u8]) -> Result<Files> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        if b.len() < n {
            bail!("the game data is damaged");
        }
        let (a, r) = b.split_at(n);
        *b = r;
        Ok(a)
    }
    let mut r = b;
    let n = u32::from_le_bytes(take(&mut r, 4)?.try_into()?);
    let mut m = BTreeMap::new();
    for _ in 0..n {
        let l = u32::from_le_bytes(take(&mut r, 4)?.try_into()?) as usize;
        let name = String::from_utf8(take(&mut r, l)?.to_vec())?;
        let l = u64::from_le_bytes(take(&mut r, 8)?.try_into()?) as usize;
        m.insert(name, take(&mut r, l)?.to_vec());
    }
    Ok(Files::Pack(Arc::new(m)))
}
/// How a published game is laid out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Bundle {
    /// Everything inside one executable.
    #[default]
    OneFile,
    /// The executable with the game's files in a `data` folder next to it.
    Separate,
}
/// Folder next to the executable that holds the files of a `Separate` game.
pub const DATA: &str = "data";
/// Marks a `data` folder as written by `publish`, so the next publish may replace it.
const MARK: &str = "README.txt";

/// Turns a runtime executable and a project into a standalone game. `out` is the executable
/// to write. Returns the size of everything written.
pub fn publish(project: &Path, runtime: &Path, out: &Path, how: Bundle) -> Result<u64> {
    let mut exe = std::fs::read(runtime).with_context(|| format!("cannot read runtime {}", runtime.display()))?;
    if let Some(r) = payload_range(&exe) {
        exe.truncate(r.start); // publishing from a published game: replace, do not stack
    }
    let folder = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let mut size = 0;
    let pack = match how {
        Bundle::OneFile => pack_dir(project)?,
        Bundle::Separate => {
            let data = folder.join(DATA);
            if data.exists() {
                // Only ever replace a folder an earlier publish made.
                if !data.join(MARK).is_file() {
                    bail!("{} already exists and is not a published game, so it was left alone", data.display());
                }
                std::fs::remove_dir_all(&data).with_context(|| format!("cannot replace {}", data.display()))?;
            }
            for (name, from) in game_files(project)? {
                let to = data.join(&name);
                std::fs::create_dir_all(to.parent().unwrap())?;
                size += std::fs::copy(&from, &to).with_context(|| format!("cannot copy {name}"))?;
            }
            std::fs::write(data.join(MARK), "Files of a game made with ThreeLua. Keep this folder next to the program.\n")?;
            vec![] // an empty pack tells the executable to look in `data`
        }
    };
    exe.extend(&pack);
    exe.extend((pack.len() as u64).to_le_bytes());
    exe.extend(MAGIC);
    std::fs::write(out, &exe).with_context(|| format!("cannot write {}", out.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(size + exe.len() as u64)
}
fn payload_range(exe: &[u8]) -> Option<std::ops::Range<usize>> {
    let n = exe.len();
    if n < 16 || &exe[n - 8..] != MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(exe[n - 16..n - 8].try_into().ok()?) as usize;
    let start = (n - 16).checked_sub(len)?;
    Some(start..n - 16)
}
/// The game that belongs to an executable, if it is a published one.
pub fn embedded(exe: &Path) -> Result<Option<Files>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut fh = std::fs::File::open(exe)?;
    let n = fh.metadata()?.len();
    if n < 16 {
        return Ok(None);
    }
    fh.seek(SeekFrom::End(-16))?;
    let mut tail = [0u8; 16];
    fh.read_exact(&mut tail)?;
    if &tail[8..] != MAGIC {
        return Ok(None);
    }
    let len = u64::from_le_bytes(tail[..8].try_into()?);
    if len == 0 {
        let data = exe.parent().unwrap_or(Path::new(".")).join(DATA);
        if !data.join("project.json").is_file() {
            bail!("the \"{DATA}\" folder with the game's files is missing. Keep it next to the program.");
        }
        return Ok(Some(Files::Dir(data)));
    }
    let start = (n - 16).checked_sub(len).context("the game data is damaged")?;
    fh.seek(SeekFrom::Start(start))?;
    let mut b = vec![0; len as usize];
    fh.read_exact(&mut b)?;
    unpack(&b).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_publish() {
        let dir = std::env::temp_dir().join(format!("threelua-proj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Project::empty(Files::Dir(dir.clone()));
        let d = &mut p.dom;
        let s = d.add("Scene", "Level: 1", d.scenes);
        let a = d.add("Part", "A", s);
        d.set(a, P::Color, Value::Color(rgb(10, 20, 30))).unwrap();
        d.set(a, P::Size, Value::Vec3(Vec3::new(0.1, 2.5, 3.0))).unwrap();
        d.set(a, P::Roughness, Value::Num(0.25)).unwrap();
        d.set_attr(a, "Spin", Value::Vec3(Vec3::X));
        let w = d.add("WeldConstraint", "W", a);
        let b = d.add("Part", "B", s);
        d.set(w, P::Part1, Value::Ref(Some(b))).unwrap();
        let sc = d.add("Script", "S", a);
        d.set(sc, P::Source, Value::str("print('hi')\n-- done\n")).unwrap();
        d.add("Scene", "Gone", d.scenes);
        p.save().unwrap();
        assert!(dir.join("scenes/Gone.json").exists());
        let gone = p.dom.find(p.dom.scenes, "Gone").unwrap();
        p.dom.destroy(gone);
        p.save().unwrap();
        assert!(!dir.join("scenes/Gone.json").exists());

        let (q, warn) = Project::open(&dir).unwrap();
        assert!(warn.is_empty(), "{warn:?}");
        let s2 = q.dom.find(q.dom.scenes, "Level: 1").unwrap();
        assert_eq!(tree_to_json(&q.dom, s2), tree_to_json(&p.dom, s));
        let a2 = q.dom.find(s2, "A").unwrap();
        assert_eq!(q.dom.get(a2).unwrap().attrs["Spin"], Value::Vec3(Vec3::X));

        let rt = dir.join("runtime.bin");
        std::fs::write(&rt, b"pretend this is an exe").unwrap();
        let out = dir.join("out/game.bin");
        publish(&dir, &rt, &out, Bundle::OneFile).unwrap();
        let n = publish(&dir, &out, &dir.join("out/game2.bin"), Bundle::OneFile).unwrap();
        assert_eq!(n, std::fs::metadata(&out).unwrap().len(), "republishing replaces the payload");
        let files = embedded(&out).unwrap().unwrap();
        let (r, _) = Project::load(files).unwrap();
        assert_eq!(r.dom.count(), q.dom.count());
        assert!(embedded(&rt).unwrap().is_none());

        // The same game as an executable with its files beside it.
        let (folder, asset) = (dir.join("sep"), dir.join("assets/a.txt"));
        std::fs::write(&asset, "one").unwrap();
        let exe = folder.join("game.bin");
        publish(&dir, &out, &exe, Bundle::Separate).unwrap();
        assert!(std::fs::metadata(&exe).unwrap().len() < n, "the files are not in the executable too");
        assert_eq!(std::fs::read(folder.join("data/assets/a.txt")).unwrap(), b"one");
        let (r, _) = Project::load(embedded(&exe).unwrap().unwrap()).unwrap();
        assert_eq!(r.dom.count(), q.dom.count());
        std::fs::remove_file(&asset).unwrap();
        publish(&dir, &rt, &exe, Bundle::Separate).unwrap();
        assert!(!folder.join("data/assets/a.txt").exists(), "publishing again removes files that are gone");
        std::fs::remove_dir_all(folder.join("data")).unwrap();
        assert!(embedded(&exe).err().unwrap().to_string().contains("missing"));
        std::fs::create_dir_all(folder.join("data")).unwrap();
        std::fs::write(folder.join("data/mine.txt"), "x").unwrap();
        assert!(publish(&dir, &rt, &exe, Bundle::Separate).is_err(), "someone else's data folder is left alone");
        assert!(folder.join("data/mine.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paths_stay_inside() {
        for bad in ["../x", "a/../../x", "/etc/passwd", "C:\\x"] {
            assert!(clean_path(bad).is_err(), "{bad}");
        }
        assert_eq!(clean_path("assets\\a//b.png").unwrap(), "assets/a/b.png");
    }
}
