//! What `threelua new` and the editor's start screen make.
use crate::dom::{Dom, Id};
use crate::project::{Files, Project};
use crate::schema::P;
use crate::types::*;
use anyhow::{bail, Result};
use glam::{Vec2, Vec3};
use std::path::{Path, PathBuf};

const SPIN: &str = r#"-- This script lives inside the block, so script.Parent is the block.
local block = script.Parent

block.Touched:Connect(function(hit)
    if hit.Parent:FindFirstChildOfClass("Humanoid") then
        block.Color = Color3.fromHSV(math.random(), 0.6, 1)
    end
end)

while true do
    local dt = task.wait()
    block.Rotation += Vector3.new(0, 45 * dt, 0)
end
"#;
const LAMP: &str = r#"-- Click the lamp to switch it on and off.
local bulb = script.Parent
local detector = bulb.ClickDetector

detector.MouseClick:Connect(function()
    local on = not bulb.Light.Enabled
    bulb.Light.Enabled = on
    bulb.Emissive = on and 3 or 0
end)
"#;
const HUD: &str = r#"-- Shows how long you have been playing.
local label = script.Parent

while true do
    label.Text = `Time: {math.floor(time())}`
    task.wait(1)
end
"#;

const TURN: &str = r#"-- This script lives inside the block, so script.Parent is the block.
local block = script.Parent

while true do
    local dt = task.wait()
    block.Rotation += Vector3.new(0, 45 * dt, 0)
end
"#;

/// What a new project starts with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Template {
    Blank,
    Base,
    Player,
    Demo,
}
impl Template {
    pub const ALL: [Template; 4] = [Template::Blank, Template::Base, Template::Player, Template::Demo];
    pub fn title(self) -> &'static str {
        match self {
            Template::Blank => "Blank",
            Template::Base => "Base",
            Template::Player => "Base with Player",
            Template::Demo => "Demo",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Template::Blank => "An empty scene with a camera, the sun and the sky.",
            Template::Base => "Ground, a spinning block and a lamp you can click. No character, so the camera is yours.",
            Template::Player => "The same place with a character that walks, jumps and has a camera behind it.",
            Template::Demo => "Your own copy of Moonfall, the sample game, to play and take apart.",
        }
    }
    pub fn parse(s: &str) -> Option<Template> {
        Some(match s.to_lowercase().as_str() {
            "blank" => Template::Blank,
            "base" => Template::Base,
            "player" | "base-with-player" => Template::Player,
            "demo" | "moonfall" => Template::Demo,
            _ => return None,
        })
    }
    /// Name suggested on the start screen.
    pub fn name(self) -> &'static str {
        if self == Template::Demo { "Moonfall" } else { "My Game" }
    }
}
/// The sample game, packed by build.rs.
static DEMO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/demo.pak"));

/// Makes `<place>/<name>` and returns its path.
pub fn create(place: &Path, name: &str, t: Template) -> Result<PathBuf> {
    create_as(&place.join(crate::editor::file_name(name)), name, t)
}
pub fn create_at(dir: &Path, name: &str) -> Result<PathBuf> {
    create_as(dir, name, Template::Player)
}
pub fn create_as(dir: &Path, name: &str, t: Template) -> Result<PathBuf> {
    if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
        bail!("{} already exists and is not empty", dir.display());
    }
    if t == Template::Demo {
        let Files::Pack(files) = crate::project::unpack(DEMO)? else { unreachable!() };
        for (rel, data) in files.iter() {
            let to = dir.join(rel);
            std::fs::create_dir_all(to.parent().unwrap())?;
            std::fs::write(&to, data)?;
        }
        let (mut p, _) = Project::open(dir)?;
        if p.settings.name != name {
            p.settings.name = name.to_string();
            p.save()?;
        }
        return Ok(dir.to_path_buf());
    }
    let mut p = Project::empty(Files::Dir(dir.to_path_buf()));
    p.settings.name = name.to_string();
    p.settings.start_scene = "Scene1".into();
    fill(&mut p.dom, t);
    std::fs::create_dir_all(dir)?;
    p.save()?;
    Ok(dir.to_path_buf())
}
fn fill(d: &mut Dom, t: Template) {
    let player = t == Template::Player;
    let v = |x: f32, y: f32, z: f32| Value::Vec3(Vec3::new(x, y, z));
    let e = |t: &str, i: &str| Value::Enum(EnumVal::of(t, i));
    let n = Value::Num;
    let put = |d: &mut Dom, class: &str, name: &str, parent: Id, props: Vec<(P, Value)>| {
        let id = d.add(class, name, parent);
        for (p, v) in props {
            d.set(id, p, v).expect("template property");
        }
        id
    };
    let fixed = (P::Anchored, Value::Bool(true));
    let s = put(d, "Scene", "Scene1", d.scenes, vec![]);
    put(d, "Lighting", "Lighting", s, vec![(P::ClockTime, n(15.5)), (P::SunAngle, n(40.0))]);
    put(d, "Sky", "Sky", s, vec![]);
    put(d, "Camera", "Camera", s, vec![(P::Position, v(0.0, 13.0, 34.0)), (P::Rotation, v(-16.0, 0.0, 0.0))]);
    if t == Template::Blank {
        return;
    }
    put(d, "Part", "Ground", s, vec![fixed.clone(), (P::Size, v(160.0, 2.0, 160.0)), (P::Position, v(0.0, -1.0, 0.0)), (P::Material, e("Material", "Grass")), (P::Color, Value::Color(rgb(112, 150, 74)))]);
    if player {
        put(d, "SpawnLocation", "Spawn", s, vec![(P::Position, v(0.0, 0.25, 16.0)), (P::Material, e("Material", "Marble")), (P::Color, Value::Color(rgb(232, 230, 224)))]);
    }
    let b = put(d, "Part", "Object1", s, vec![fixed.clone(), (P::Size, v(4.0, 4.0, 4.0)), (P::Position, v(0.0, 4.0, -4.0)), (P::Material, e("Material", "SmoothPlastic")), (P::Color, Value::Color(rgb(240, 184, 84)))]);
    put(d, "Script", "Spin", b, vec![(P::Source, Value::str(if player { SPIN } else { TURN }))]);
    let steps = if player { 3 } else { 0 };
    for (i, (x, z, h)) in [(-16.0, -12.0, 3.0), (-11.0, -16.0, 5.0), (-5.0, -19.0, 7.0)].into_iter().enumerate().take(steps) {
        put(d, "Part", &format!("Step{}", i + 1), s, vec![fixed.clone(), (P::Size, v(5.0, h, 5.0)), (P::Position, v(x, h * 0.5, z)), (P::Material, e("Material", "WoodPlanks")), (P::Color, Value::Color(rgb(196, 148, 100)))]);
    }
    let l = put(d, "Model", "Lamp", s, vec![]);
    put(d, "Part", "Post", l, vec![fixed.clone(), (P::Shape, e("PartType", "Cylinder")), (P::Size, v(0.6, 9.0, 0.6)), (P::Position, v(13.0, 4.5, 0.0)), (P::Material, e("Material", "Metal")), (P::Color, Value::Color(rgb(52, 54, 56)))]);
    let bulb = put(d, "Part", "Bulb", l, vec![fixed, (P::Shape, e("PartType", "Ball")), (P::Size, v(2.0, 2.0, 2.0)), (P::Position, v(13.0, 9.6, 0.0)), (P::Color, Value::Color(rgb(255, 226, 170))), (P::Emissive, n(3.0))]);
    put(d, "PointLight", "Light", bulb, vec![(P::Brightness, n(3.0)), (P::Range, n(26.0)), (P::Color, Value::Color(rgb(255, 214, 150)))]);
    put(d, "ClickDetector", "ClickDetector", bulb, vec![]);
    put(d, "Script", "Switch", bulb, vec![(P::Source, Value::str(LAMP))]);
    if !player {
        return;
    }
    let g = put(d, "ScreenGui", "Hud", s, vec![]);
    let t = put(
        d,
        "TextLabel",
        "Clock",
        g,
        vec![
            (P::AnchorPoint, Value::Vec2(Vec2::new(0.5, 0.0))),
            (P::Position, Value::UDim2(UDim2::new(0.5, 0.0, 0.03, 0.0))),
            (P::Size, Value::UDim2(UDim2::new(0.14, 0.0, 0.05, 0.0))),
            (P::BackgroundColor3, Value::Color(rgb(30, 32, 34))),
            (P::BackgroundTransparency, n(0.25)),
            (P::TextColor3, Value::Color(rgb(250, 248, 240))),
            (P::TextSize, n(26.0)),
            (P::Text, Value::str("Time: 0")),
        ],
    );
    put(d, "UICorner", "UICorner", t, vec![]);
    put(d, "Script", "Timer", t, vec![(P::Source, Value::str(HUD))]);
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_template_runs_without_errors() {
        let dir = std::env::temp_dir().join(format!("threelua-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for t in super::Template::ALL {
            super::create_as(&dir, "Test", t).unwrap();
            assert!(super::create_as(&dir, "Test", t).is_err(), "never overwrites");
            let (p, warn) = crate::project::Project::open(&dir).unwrap();
            assert!(warn.is_empty(), "{t:?} {warn:?}");
            assert_eq!(p.settings.name, "Test");
            let mut h = crate::play::Headless::new(&p, None, (640, 360)).unwrap();
            h.run(2.0);
            assert_eq!(h.errors(), 0, "{t:?} {:?}", h.log.iter().map(|l| &l.text).collect::<Vec<_>>());
            let w = h.engine.world.borrow();
            assert!(w.camera().is_some(), "{t:?} has a camera");
            if t != super::Template::Demo {
                assert_eq!(w.local_character().is_some(), t == super::Template::Player, "{t:?}");
            }
            drop(w);
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
