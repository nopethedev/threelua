//! Renders real frames without a window and measures the pixels.
//! With THREELUA_DOCS=1 the pictures for the documentation are written to docs/images.
use image::RgbaImage;
use std::path::{Path, PathBuf};
use threelua::render::Quality;
use threelua::play::{frame, offscreen, Headless};
use threelua::project::{Files, Project};
use threelua::render::Renderer;
use threelua::schema::P;
use threelua::types::*;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}
fn save(img: &RgbaImage, name: &str) {
    let docs = std::env::var_os("THREELUA_DOCS").is_some();
    let dir: PathBuf = root().join(if docs { "docs/images" } else { "target/shots" });
    std::fs::create_dir_all(&dir).unwrap();
    img.save(dir.join(name)).unwrap();
}
/// A scene made by one Lua script, seen from a fixed camera.
struct Stage {
    h: Headless,
}
const BASE: &str = r#"
local cam = workspace.CurrentCamera
cam.CameraType = "Scriptable"
cam.CFrame = CFrame.lookAt(Vector3.new(0, 12, 22), Vector3.new(0, 2, 0))
local light = Lighting
light.ClockTime = 14
function part(name, pos, size, color)
    local p = Instance.new("Part")
    p.Name, p.Position, p.Size, p.Color, p.Anchored = name, pos, size, color, true
    p.Parent = workspace
    return p
end
ground = part("Ground", Vector3.new(0, -0.5, 0), Vector3.new(80, 1, 80), Color3.new(0.6, 0.6, 0.6))
ground.Material = "SmoothPlastic"
"#;
impl Stage {
    fn new(src: &str, size: (u32, u32)) -> Stage {
        let mut p = Project::empty(Files::Dir(root().join("samples/Moonfall")));
        let s = p.dom.add("Scene", "Scene1", p.dom.scenes);
        let id = p.dom.add("Script", "Setup", s);
        p.dom.set(id, P::Source, Value::str(&format!("{BASE}\n{src}"))).unwrap();
        let mut h = Headless::new(&p, None, size).unwrap();
        h.run(0.2);
        let st = Stage { h };
        st.ok();
        st
    }
    fn ok(&self) {
        assert!(self.h.log.iter().all(|l| l.level == threelua::engine::Level::Info), "{:?}", self.h.log.iter().map(|l| &l.text).collect::<Vec<_>>());
    }
    fn lua(&mut self, src: &str) {
        self.h.engine.lua.eval(src);
        self.h.run(1.0 / 60.0);
        self.ok();
    }
    fn shot(&self, r: &mut Renderer) -> RgbaImage {
        self.h.picture(r).unwrap()
    }
    /// Pixel of a world position.
    fn at(&self, p: [f32; 3]) -> (u32, u32) {
        let w = self.h.engine.world.borrow();
        let n = frame(&w).unwrap().view.view_proj.project_point3(p.into());
        (((n.x * 0.5 + 0.5) * w.viewport.x) as u32, ((0.5 - n.y * 0.5) * w.viewport.y) as u32)
    }
}
/// Average colour around a pixel.
fn look(i: &RgbaImage, (x, y): (u32, u32)) -> [f32; 3] {
    let mut s = [0.0; 3];
    for dy in 0..5 {
        for dx in 0..5 {
            let p = i.get_pixel((x + dx).saturating_sub(2).min(i.width() - 1), (y + dy).saturating_sub(2).min(i.height() - 1));
            (0..3).for_each(|k| s[k] += p[k] as f32 / 25.0);
        }
    }
    s
}
fn lum(c: [f32; 3]) -> f32 {
    (c[0] + c[1] + c[2]) / 3.0
}

#[test]
fn light_shadow_transparency_and_fog() {
    let mut s = Stage::new(r#"part("Box", Vector3.new(0, 4, 0), Vector3.new(4, 4, 4), Color3.new(0.9, 0.1, 0.1))"#, (640, 360));
    let mut r = offscreen(Quality::named("High")).unwrap();
    let a = s.shot(&mut r);
    let (boxp, lit) = (s.at([0.0, 4.0, 2.0]), s.at([12.0, 0.0, 6.0]));
    let c = look(&a, boxp);
    assert!(c[0] > c[1] * 1.8 && c[0] > 40.0, "a red box looks red: {c:?}");

    // The same view without the box casting a shadow differs only where the shadow was.
    s.lua("workspace.Box.CastShadow = false");
    let b = s.shot(&mut r);
    let (mut worst, mut spot) = (0.0, (0, 0));
    for y in (0..360).step_by(4) {
        for x in (0..640).step_by(4) {
            let d = lum(look(&b, (x, y))) - lum(look(&a, (x, y)));
            if d > worst {
                (worst, spot) = (d, (x, y));
            }
        }
    }
    assert!(worst > 40.0, "a clear shadow on the ground, strongest difference {worst} at {spot:?}");
    assert!((lum(look(&a, lit)) - lum(look(&b, lit))).abs() < 3.0, "lit ground is unchanged");

    s.lua("workspace.Box.Transparency = 1");
    let gone = s.shot(&mut r);
    s.lua("workspace.Box:Destroy()");
    let none = s.shot(&mut r);
    let d = lum(look(&gone, boxp)) - lum(look(&none, boxp));
    assert!(d.abs() < 1.5, "Transparency = 1 is invisible, off by {d}");

    s.lua("workspace.Lighting.FogDensity = 0.05; workspace.Lighting.FogColor = Color3.new(1, 0, 1)");
    let f = look(&s.shot(&mut r), s.at([0.0, 0.0, -35.0]));
    assert!(f[0] > f[1] + 25.0 && f[2] > f[1] + 25.0, "distant ground takes the fog colour: {f:?}");
}

#[test]
fn lamps_bloom_decals_particles_and_interface() {
    let mut s = Stage::new(
        r#"
        light.ClockTime = 0
        lamp = part("Lamp", Vector3.new(0, 3, 0), Vector3.new(1, 1, 1), Color3.new(1, 0.5, 0.1))
        local l = Instance.new("PointLight", lamp)
        l.Color, l.Range, l.Brightness, l.Shadows = Color3.new(1, 0.5, 0.1), 20, 0, true
        part("Wall", Vector3.new(-3, 2, 0), Vector3.new(0.5, 4, 6), Color3.new(0.5, 0.5, 0.5))
        "#,
        (640, 360),
    );
    let mut r = offscreen(Quality::named("High")).unwrap();
    let (near, behind) = (s.at([4.0, 0.0, 2.0]), s.at([-8.0, 0.0, 0.0]));
    let halo = { let p = s.at([0.0, 3.0, 0.0]); (p.0 + 16, p.1) };
    let dark = s.shot(&mut r);
    s.lua("workspace.Lamp.PointLight.Brightness = 4");
    let on = s.shot(&mut r);
    let (a, b) = (look(&dark, near), look(&on, near));
    assert!(lum(b) > lum(a) + 30.0 && b[0] > b[2] * 1.5, "the lamp lights the floor in its colour: {a:?} to {b:?}");
    let gain = lum(look(&on, behind)) - lum(look(&dark, behind));
    assert!(gain < 8.0, "the wall blocks the lamp, but the floor behind it gained {gain}");
    s.lua("workspace.Lamp.PointLight.Brightness = 0; workspace.Lamp.Emissive = 20; Lighting.BloomIntensity = 0");
    let sharp = s.shot(&mut r);
    s.lua("Lighting.BloomIntensity = 1");
    let glow = s.shot(&mut r);
    let (a, b) = (lum(look(&sharp, halo)), lum(look(&glow, halo)));
    assert!(b > a + 15.0, "bloom spreads around a glowing part: {a} to {b}");

    s.lua(r#"
        workspace.Lighting.ClockTime = 13
        local board = Instance.new("Part")
        board.Name, board.Size, board.Position, board.Anchored = "Board", Vector3.new(6, 6, 0.5), Vector3.new(7, 4, 0), true
        board.Color = Color3.new(0, 0, 0)
        board.Parent = workspace
        local d = Instance.new("Decal", board)
        d.Face, d.Image = "Back", "assets/moon.png"
    "#);
    let d = look(&s.shot(&mut r), s.at([7.0, 4.0, 0.3]));
    assert!(lum(d) > 60.0, "the decal covers the black board: {d:?}");

    s.lua(r#"
        local g = Instance.new("ScreenGui", workspace)
        local f = Instance.new("Frame", g)
        f.Name, f.Size, f.Position = "Box", UDim2.fromScale(0.25, 0.25), UDim2.fromScale(0.5, 0.5)
        f.BackgroundColor3 = Color3.fromRGB(0, 200, 80)
    "#);
    let u = s.shot(&mut r);
    assert_eq!(u.get_pixel(400, 220).0, [0, 200, 80, 255], "interface colours are exact");
    assert_ne!(u.get_pixel(310, 175).0, [0, 200, 80, 255]);

    let before = s.shot(&mut r);
    s.lua(r#"
        local e = Instance.new("ParticleEmitter", workspace.Ground)
        local a = Instance.new("Part", workspace)
        a.Anchored, a.Transparency, a.Position, a.Size = true, 1, Vector3.new(-9, 3, 4), Vector3.one
        e.Parent = a
        e.Rate, e.LightEmission, e.Brightness = 400, 1, 4
    "#);
    s.h.run(1.0);
    let after = s.shot(&mut r);
    let changed = before.pixels().zip(after.pixels()).filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 25)).count();
    assert!(changed > 200, "particles are visible, {changed} pixels changed");
}

#[test]
fn every_quality_level_and_hdr_output() {
    let s = Stage::new(r#"local b = part("Sun", Vector3.new(0, 4, 0), Vector3.new(4, 4, 4), Color3.new(1, 1, 1)) b.Emissive = 20"#, (480, 270));
    for q in ["Low", "Medium", "High", "Ultra"] {
        let mut r = offscreen(Quality::named(q)).unwrap();
        let c = look(&s.shot(&mut r), s.at([0.0, 4.0, 2.0]));
        assert!(lum(c) > 200.0, "{q}: {c:?}");
    }
    // An HDR display gets values above paper white; 8-bit output cannot hold them.
    let g = threelua::render::gpu::Gpu::headless().unwrap();
    let mut r = Renderer::new(&g, threelua::render::Quality::named("Medium"), wgpu::TextureFormat::Rgba16Float);
    assert!(r.hdr_out);
    let w = s.h.engine.world.borrow();
    let t = g.target(480, 270, wgpu::TextureFormat::Rgba16Float);
    r.draw(&frame(&w).unwrap(), &t.create_view(&Default::default()), 480, 270);
    let peak = peak_f16(&g, &t);
    assert!(peak > 1.2, "peak of the HDR image is {peak}");
}
fn peak_f16(g: &threelua::render::gpu::Gpu, t: &wgpu::Texture) -> f32 {
    let row = (t.width() * 8).next_multiple_of(256);
    let b = g.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * t.height()) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = g.device.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &b, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        t.size(),
    );
    g.queue.submit([e.finish()]);
    b.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let d = b.slice(..).get_mapped_range();
    let half = |v: u16| {
        let (e, m) = ((v >> 10 & 31) as i32, (v & 1023) as f32);
        if e == 0 { m / 1024.0 * 2f32.powi(-14) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
    };
    d.chunks_exact(8).map(|p| half(u16::from_le_bytes([p[0], p[1]]) & 0x7fff)).fold(0.0, f32::max)
}

/// Draws a scene of the sample and saves it.
fn sample(scene: &str, size: (u32, u32), quality: &str, secs: f32, name: &str) -> RgbaImage {
    let (p, _) = Project::open(&root().join("samples/Moonfall")).unwrap();
    let mut h = Headless::new(&p, Some(scene.into()), size).unwrap();
    h.run(secs);
    assert_eq!(h.errors(), 0);
    let mut r = offscreen(Quality::named(quality)).unwrap();
    let t = std::time::Instant::now();
    let i = h.picture(&mut r).unwrap();
    println!("{name}: {}x{} {quality} on {} in {} ms, {:?}", size.0, size.1, r.gpu.name(), t.elapsed().as_millis(), r.stats);
    assert!(r.assets.problems.is_empty(), "{:?}", r.assets.problems);
    save(&i, name);
    let few: std::collections::HashSet<_> = i.pixels().step_by(101).map(|p| p.0).collect();
    assert!(few.len() > 500, "{name} has only {} colours", few.len());
    i
}
#[test]
fn sample_menu() {
    sample("Menu", (1920, 1080), "High", 1.5, "menu.png");
}
#[test]
fn sample_day() {
    sample("Scene1", (1920, 1080), "High", 1.5, "scene1.png");
}
#[test]
fn sample_night() {
    sample("Scene2", (1920, 1080), "High", 1.5, "scene2.png");
}
#[test]
fn sample_in_4k() {
    let i = sample("Scene1", (3840, 2160), "Ultra", 1.5, "4k.png");
    assert_eq!(i.dimensions(), (3840, 2160));
}
#[test]
fn material_gallery() {
    let s = Stage::new(
        r#"
        ground.Color, ground.Material = Color3.fromRGB(96, 98, 100), "Concrete"
        cam.CFrame = CFrame.lookAt(Vector3.new(0, 15, 27), Vector3.new(0, 1.2, 1))
        cam.FieldOfView = 42
        light.ClockTime, light.SunAngle = 15.2, 60
        local tint = { Grass = "6f9a48", Gold = "ffcf70", Wood = "a8774a", WoodPlanks = "b98a55", Brick = "a8553f", Metal = "d0d3d6", DiamondPlate = "b8bcc0",
            Neon = "ffb84d", Glass = "a8d8e8", Ice = "9fdcf0", Water = "3e93a8", Sand = "dcc690", Fabric = "b0543f", Ground = "7a5a3c" }
        for i, m in Enum.Material:GetEnumItems() do
            local row, col = math.floor((i - 1) / 8), (i - 1) % 8
            local b = part(m.Name, Vector3.new((col - 3.5) * 3.5, 1.5, (row - 1) * 4.6), Vector3.new(3, 3, 3), Color3.fromHex(tint[m.Name] or "c9c4bb"))
            b.Shape, b.Material = "Ball", m
            if m.Name == "Glass" then b.Transparency = 0.55 end
            if m.Name == "Neon" then b.Emissive = 2 end
        end
        "#,
        (1920, 1080),
    );
    let mut r = offscreen(Quality::named("High")).unwrap();
    save(&s.shot(&mut r), "materials.png");
}
