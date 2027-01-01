//! What `threelua new` and the editor's "Create project" make.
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

/// Makes `<place>/<name>` with one starter scene and returns its path.
pub fn create(place: &Path, name: &str) -> Result<PathBuf> {
    let folder = crate::editor::file_name(name);
    create_at(&place.join(&folder), name)
}
pub fn create_at(dir: &Path, name: &str) -> Result<PathBuf> {
    if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
        bail!("{} already exists and is not empty", dir.display());
    }
    let mut p = Project::empty(Files::Dir(dir.to_path_buf()));
    p.settings.name = name.to_string();
    p.settings.start_scene = "Scene1".into();
    fill(&mut p.dom);
    std::fs::create_dir_all(dir)?;
    p.save()?;
    Ok(dir.to_path_buf())
}
fn fill(d: &mut Dom) {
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
    put(d, "Part", "Ground", s, vec![fixed.clone(), (P::Size, v(160.0, 2.0, 160.0)), (P::Position, v(0.0, -1.0, 0.0)), (P::Material, e("Material", "Grass")), (P::Color, Value::Color(rgb(112, 150, 74)))]);
    put(d, "SpawnLocation", "Spawn", s, vec![(P::Position, v(0.0, 0.25, 16.0)), (P::Material, e("Material", "Marble")), (P::Color, Value::Color(rgb(232, 230, 224)))]);
    let b = put(d, "Part", "Object1", s, vec![fixed.clone(), (P::Size, v(4.0, 4.0, 4.0)), (P::Position, v(0.0, 4.0, -4.0)), (P::Material, e("Material", "SmoothPlastic")), (P::Color, Value::Color(rgb(240, 184, 84)))]);
    put(d, "Script", "Spin", b, vec![(P::Source, Value::str(SPIN))]);
    for (i, (x, z, h)) in [(-16.0, -12.0, 3.0), (-11.0, -16.0, 5.0), (-5.0, -19.0, 7.0)].into_iter().enumerate() {
        put(d, "Part", &format!("Step{}", i + 1), s, vec![fixed.clone(), (P::Size, v(5.0, h, 5.0)), (P::Position, v(x, h * 0.5, z)), (P::Material, e("Material", "WoodPlanks")), (P::Color, Value::Color(rgb(196, 148, 100)))]);
    }
    let l = put(d, "Model", "Lamp", s, vec![]);
    put(d, "Part", "Post", l, vec![fixed.clone(), (P::Shape, e("PartType", "Cylinder")), (P::Size, v(0.6, 9.0, 0.6)), (P::Position, v(13.0, 4.5, 0.0)), (P::Material, e("Material", "Metal")), (P::Color, Value::Color(rgb(52, 54, 56)))]);
    let bulb = put(d, "Part", "Bulb", l, vec![fixed, (P::Shape, e("PartType", "Ball")), (P::Size, v(2.0, 2.0, 2.0)), (P::Position, v(13.0, 9.6, 0.0)), (P::Color, Value::Color(rgb(255, 226, 170))), (P::Emissive, n(3.0))]);
    put(d, "PointLight", "Light", bulb, vec![(P::Brightness, n(3.0)), (P::Range, n(26.0)), (P::Color, Value::Color(rgb(255, 214, 150)))]);
    put(d, "ClickDetector", "ClickDetector", bulb, vec![]);
    put(d, "Script", "Switch", bulb, vec![(P::Source, Value::str(LAMP))]);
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
    fn the_template_runs_without_errors() {
        let dir = std::env::temp_dir().join(format!("threelua-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        super::create_at(&dir, "Test").unwrap();
        assert!(super::create_at(&dir, "Test").is_err(), "never overwrites");
        let (p, warn) = crate::project::Project::open(&dir).unwrap();
        assert!(warn.is_empty(), "{warn:?}");
        let mut h = crate::play::Headless::new(&p, None, (640, 360)).unwrap();
        h.run(2.0);
        assert_eq!(h.errors(), 0, "{:?}", h.log.iter().map(|l| &l.text).collect::<Vec<_>>());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
