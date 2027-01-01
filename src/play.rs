//! Glue between a running engine and the renderer, and running games without a window.
use crate::dom::Id;
use crate::engine::{Engine, Level, LogLine, Options, World};
use crate::project::Project;
use crate::render::{gpu::Gpu, ui::UiState, Frame, Quality, Renderer};
use crate::schema::P;
use crate::ui::View;
use anyhow::{Context, Result};
use glam::Vec2;
use wgpu::TextureView;

/// Draws the engine's current state as the player sees it.
pub fn draw(r: &mut Renderer, w: &World, out: &TextureView, width: u32, height: u32) {
    if let Some(f) = frame(w) {
        r.draw(&f, out, width, height);
    }
}
pub fn frame(w: &World) -> Option<Frame<'_>> {
    let view = w.view()?;
    Some(Frame {
        dom: &w.dom,
        scene: w.active?,
        files: &w.files,
        view,
        time: w.time,
        particles: Some(&w.particles),
        nodes: &w.nodes,
        ui: ui_state(w, &view),
        hide: if w.cam.first_person { w.local_character() } else { None },
        grid: false,
        render_scale: w.settings.render_scale,
    })
}
fn ui_state(w: &World, v: &View) -> UiState {
    let prompt = w.prompt.and_then(|(id, held)| {
        let i = w.dom.get(id)?;
        let part = i.parent?;
        let c = w.dom.world_cframe(part)?;
        let up = w.dom.get(part).map(|p| if p.is_a("BasePart") { p.vec3(P::Size).y * 0.5 } else { 0.0 }).unwrap_or(0.0);
        let clip = v.view_proj * (c.pos + glam::Vec3::Y * (up + 1.0)).extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let at = Vec2::new(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5) * w.canvas();
        let hold = i.num(P::HoldDuration);
        let text = |p| i.str(p).to_string();
        Some((at, i.en(P::KeyCode).to_string(), text(P::ActionText), text(P::ObjectText), if hold > 0.0 { held / hold } else { 0.0 }))
    });
    UiState { hover: w.hover, down: w.gui_down, focus: w.focus, prompt, time: w.time, fps: w.settings.show_fps.then_some(w.fps) }
}

pub fn format_log(l: &LogLine) -> String {
    let tag = match l.level {
        Level::Info => "",
        Level::Warn => "warning: ",
        Level::Error => "error: ",
    };
    match &l.script {
        Some((p, n)) if l.level != Level::Info && !l.text.contains(p.as_str()) => format!("{tag}{p}:{n}: {}", l.text),
        _ => format!("{tag}{}", l.text),
    }
}

/// A game running without window or sound.
pub struct Headless {
    pub engine: Engine,
    pub log: Vec<LogLine>,
}
impl Headless {
    pub fn new(p: &Project, scene: Option<String>, size: (u32, u32)) -> Result<Headless> {
        let engine = Engine::new(p, Options { scene, ..Default::default() })?;
        engine.world.borrow_mut().viewport = Vec2::new(size.0 as f32, size.1 as f32);
        Ok(Headless { engine, log: vec![] })
    }
    pub fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as u32 {
            self.engine.step(1.0 / 60.0);
            self.log.extend(self.engine.take_log());
            if self.engine.quit_requested() {
                break;
            }
        }
    }
    pub fn errors(&self) -> usize {
        self.log.iter().filter(|l| l.level == Level::Error).count()
    }
    pub fn picture(&self, r: &mut Renderer) -> Result<image::RgbaImage> {
        let w = self.engine.world.borrow();
        let f = frame(&w).context("the scene has no camera")?;
        r.picture(&f, w.viewport.x as u32, w.viewport.y as u32)
    }
}
pub fn offscreen(quality: Quality) -> Result<Renderer> {
    let g = Gpu::headless()?;
    Ok(Renderer::new(&g, quality, wgpu::TextureFormat::Rgba8Unorm))
}
/// Handy for tools that only have an id.
pub fn scene_name(w: &World) -> String {
    let n = |i: Id| w.dom.get(i).map(|i| i.name.to_string());
    w.active.and_then(n).unwrap_or_default()
}
