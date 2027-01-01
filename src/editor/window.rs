//! The editor's window and the screen for choosing a project.
use super::theme::{self, Shades};
use super::*;
use crate::app::{self, player::save_dir, player::Cursor, Screen};
use egui::{vec2, RichText, TextEdit};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// Remembered between runs.
#[derive(Default, Clone)]
pub struct Prefs {
    pub recent: Vec<PathBuf>,
    pub light: bool,
}
impl Prefs {
    fn file() -> Option<PathBuf> {
        Some(save_dir()?.parent()?.join("editor.json"))
    }
    pub fn load() -> Prefs {
        let j: serde_json::Value = Self::file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let recent = j["recent"].as_array().map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).filter(|p| p.join("project.json").is_file()).collect()).unwrap_or_default();
        Prefs { recent, light: j["light"].as_bool().unwrap_or(false) }
    }
    fn save(&self) {
        if let Some(f) = Self::file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let r: Vec<String> = self.recent.iter().map(|p| p.to_string_lossy().into()).collect();
            let _ = std::fs::write(f, serde_json::json!({ "recent": r, "light": self.light }).to_string());
        }
    }
    fn used(&mut self, p: &Path) {
        let p = std::fs::canonicalize(p).unwrap_or(p.to_path_buf());
        // Windows canonical paths start with \\?\, which other programs dislike.
        let p = PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(8);
        self.save();
    }
}

/// The start screen.
pub struct Home {
    name: String,
    place: String,
    error: Option<String>,
    logo: Option<egui::TextureHandle>,
    pub chosen: Option<PathBuf>,
}
impl Default for Home {
    fn default() -> Self {
        let h = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
        let docs = h.join("Documents");
        let place = if docs.is_dir() { docs } else { h }.join("ThreeLua");
        Home { name: "My Game".into(), place: place.to_string_lossy().into(), error: None, logo: None, chosen: None }
    }
}
/// Sample projects shipped next to the program.
fn samples() -> Vec<PathBuf> {
    let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else { return vec![] };
    let mut v: Vec<PathBuf> = [d.join("samples"), PathBuf::from("samples")]
        .iter()
        .filter_map(|s| std::fs::read_dir(s).ok())
        .flat_map(|r| r.flatten().map(|e| e.path()))
        .filter(|p| p.join("project.json").is_file())
        .collect();
    v.dedup_by_key(|p| p.file_name().map(|n| n.to_owned()));
    v
}
impl Home {
    pub fn ui(&mut self, ctx: &egui::Context, prefs: &Prefs) {
        let s = Shades::of(!prefs.light);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(s.panel)).show(ctx, |ui| {
            let w = 760.0f32.min(ui.available_width() - 40.0);
            let pad = (ui.available_width() - w) * 0.5;
            ui.add_space((ui.available_height() * 0.5 - 230.0).max(24.0));
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                let logo = self.logo.get_or_insert_with(|| {
                    let i = image::imageops::resize(&crate::art::builtin("icon").unwrap(), 128, 128, image::imageops::FilterType::Lanczos3);
                    ctx.load_texture("home logo", egui::ColorImage::from_rgba_unmultiplied([128, 128], &i), egui::TextureOptions::LINEAR)
                });
                ui.add(egui::Image::new((logo.id(), vec2(64.0, 64.0))));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new("ThreeLua").font(theme::bold(28.0)));
                    ui.label(RichText::new("3D games in Lua").color(s.dim));
                });
            });
            ui.add_space(26.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(w * 0.5 - 20.0);
                    ui.label(RichText::new("New project").font(theme::bold(15.0)));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Name").color(s.dim));
                    ui.add(TextEdit::singleline(&mut self.name).desired_width(w * 0.5 - 40.0).margin(vec2(8.0, 6.0)));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Folder").color(s.dim));
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut self.place).desired_width(w * 0.5 - 116.0).margin(vec2(8.0, 6.0)));
                        if ui.button("Browse").clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                self.place = d.to_string_lossy().into();
                            }
                        }
                    });
                    ui.add_space(12.0);
                    let b = egui::Button::new(RichText::new("Create project").font(theme::bold(13.5)).color(egui::Color32::from_rgb(40, 30, 10))).fill(theme::ACCENT);
                    if ui.add_sized(vec2(140.0, 32.0), b).clicked() {
                        match crate::template::create(&PathBuf::from(&self.place), self.name.trim()) {
                            Ok(p) => self.chosen = Some(p),
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                    }
                    if let Some(e) = &self.error {
                        ui.add_space(6.0);
                        ui.label(RichText::new(e).color(theme::RED));
                    }
                });
                ui.add_space(30.0);
                ui.vertical(|ui| {
                    ui.set_width(w * 0.5 - 20.0);
                    ui.label(RichText::new("Open").font(theme::bold(15.0)));
                    ui.add_space(8.0);
                    if ui.add_sized(vec2(140.0, 28.0), egui::Button::new("Open a folder")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            if d.join("project.json").is_file() {
                                self.chosen = Some(d);
                            } else {
                                self.error = Some("That folder has no project.json, so it is not a ThreeLua project.".into());
                            }
                        }
                    }
                    for (t, list) in [("Recent", prefs.recent.clone()), ("Samples", samples())] {
                        if list.is_empty() {
                            continue;
                        }
                        ui.add_space(12.0);
                        ui.label(RichText::new(t).color(s.dim));
                        for p in list {
                            let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            if ui.add(egui::Button::new(RichText::new(n).font(theme::bold(13.0))).frame(false)).on_hover_text(p.to_string_lossy()).clicked() {
                                self.chosen = Some(p);
                            }
                        }
                    }
                });
            });
        });
    }
}

struct Win {
    screen: Screen,
    state: egui_winit::State,
    ctx: egui::Context,
    paint: Paint,
    studio: Option<Studio>,
    home: Home,
    cursor: Cursor,
    last: Instant,
    title: String,
}
struct App {
    folder: Option<PathBuf>,
    prefs: Prefs,
    win: Option<Win>,
    error: Option<anyhow::Error>,
    next: Instant,
}
pub fn run(folder: Option<PathBuf>) -> Result<()> {
    let el = EventLoop::new()?;
    let mut app = App { folder, prefs: Prefs::load(), win: None, error: None, next: Instant::now() };
    el.run_app(&mut app)?;
    app.error.map(Err).unwrap_or(Ok(()))
}
impl App {
    fn start(&mut self, el: &ActiveEventLoop) -> Result<Win> {
        // Open the project first, so a wrong path is reported before a window appears.
        let ed = self.folder.take().map(Editor::open).transpose()?;
        let attrs = Window::default_attributes().with_title("ThreeLua").with_inner_size(LogicalSize::new(1440, 860)).with_min_inner_size(LogicalSize::new(900, 560)).with_window_icon(app::logo_icon());
        let window = Arc::new(el.create_window(attrs)?);
        let screen = Screen::new(window.clone(), true, false)?;
        println!("Graphics: {}", screen.gpu.name());
        let ctx = egui::Context::default();
        theme::fonts(&ctx);
        theme::apply(&ctx, !self.prefs.light);
        let max = screen.gpu.device.limits().max_texture_dimension_2d as usize;
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(max));
        let paint = Paint::new(&screen.gpu, screen.format);
        let mut w = Win { screen, state, ctx, paint, studio: None, home: Home::default(), cursor: Cursor::default(), last: Instant::now(), title: String::new() };
        if let Some(ed) = ed {
            self.show(&mut w, ed);
        }
        Ok(w)
    }
    fn show(&mut self, w: &mut Win, mut ed: Editor) {
        self.prefs.used(&ed.folder);
        ed.dark = !self.prefs.light;
        w.studio = Some(Studio::new(w.ctx.clone(), ed, &w.screen.gpu));
    }
    fn frame(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let Some(mut w) = self.win.take() else { return Ok(()) };
        let r = self.frame_in(el, &mut w);
        self.win = Some(w);
        r
    }
    fn frame_in(&mut self, el: &ActiveEventLoop, w: &mut Win) -> Result<()> {
        let now = Instant::now();
        let dt = (now - w.last).as_secs_f32();
        w.last = now;
        let Some((tex, view)) = w.screen.next()? else {
            self.next = now + Duration::from_millis(100);
            return Ok(());
        };
        let input = w.state.take_egui_input(&w.screen.window);
        let px = w.screen.size();
        let full = match &mut w.studio {
            Some(s) => s.frame(&mut w.paint, input, dt, &view, px),
            None => {
                let (home, prefs) = (&mut w.home, &self.prefs);
                let full = w.ctx.run(input, |c| home.ui(c, prefs));
                w.paint.draw(&w.screen.gpu, &w.ctx, &full, &view, px);
                full
            }
        };
        w.screen.window.pre_present_notify();
        tex.present();
        w.state.handle_platform_output(&w.screen.window, full.platform_output);
        let wait = full.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);

        let mut cap = Duration::from_millis(500);
        let mut open: Option<PathBuf> = w.home.chosen.take();
        if let Some(s) = &mut w.studio {
            let e = &mut s.ed;
            let grab = e.wants_grab();
            if let Some(p) = w.ctx.pointer_latest_pos().filter(|_| !grab) {
                let k = w.ctx.pixels_per_point();
                w.cursor.at = Vec2::new(p.x * k, p.y * k);
            }
            w.cursor.grab(&w.screen.window, grab);
            cap = if e.play.as_ref().is_some_and(|p| !p.paused) || grab {
                Duration::ZERO
            } else if e.tab == Tab::Scene && w.screen.window.has_focus() {
                Duration::from_millis(50) // clouds, water and particles keep moving
            } else {
                cap
            };
            if e.dark == self.prefs.light {
                self.prefs.light = !e.dark;
                self.prefs.save();
            }
            if e.quit {
                el.exit();
            }
            if let Some(p) = e.open_other.take() {
                w.studio = None;
                if !p.as_os_str().is_empty() {
                    open = Some(p);
                }
            }
        }
        if let Some(p) = open {
            match Editor::open(p) {
                Ok(ed) => self.show(w, ed),
                Err(e) => w.home.error = Some(format!("{e:#}")),
            }
            cap = Duration::ZERO;
        }
        let title = match &w.studio {
            Some(s) => format!("{}{} - ThreeLua", if s.ed.dirty { "* " } else { "" }, s.ed.project.settings.name),
            None => "ThreeLua".into(),
        };
        if title != w.title {
            w.screen.window.set_title(&title);
            w.title = title;
        }
        self.next = now + wait.min(cap);
        Ok(())
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_none() {
            match self.start(el) {
                Ok(w) => self.win = Some(w),
                Err(e) => {
                    self.error = Some(e);
                    el.exit();
                }
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        let Some(w) = &mut self.win else { return };
        match &ev {
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.frame(el) {
                    self.error = Some(e);
                    el.exit();
                }
                return;
            }
            WindowEvent::CloseRequested => {
                match &mut w.studio {
                    Some(s) => s.ed.leave(dialogs::After::Quit),
                    None => el.exit(),
                }
                self.next = Instant::now();
                return;
            }
            WindowEvent::Focused(false) => {
                if let Some(p) = w.studio.as_ref().and_then(|s| s.ed.play.as_ref()) {
                    p.engine.push_input(crate::input::InputEvent::Blur);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(s) = &mut w.studio {
                    let down = event.state == ElementState::Pressed;
                    let k = app::key(event.physical_key).filter(|k| !event.repeat || !down || *k == "Backspace");
                    if down && k == Some("F8") {
                        if let Some(p) = &mut s.ed.play {
                            p.focused = !p.focused;
                            p.engine.push_input(crate::input::InputEvent::Blur);
                        }
                    }
                    if s.ed.game_key(k, down, event.text.as_deref()) {
                        return;
                    }
                }
            }
            _ => {}
        }
        if w.state.on_window_event(&w.screen.window, &ev).repaint {
            self.next = Instant::now();
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, ev: DeviceEvent) {
        if let (Some(s), DeviceEvent::MouseMotion { delta }) = (self.win.as_mut().and_then(|w| w.studio.as_mut()), ev) {
            s.ed.raw_mouse(Vec2::new(delta.0 as f32, delta.1 as f32));
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = &self.win {
            if Instant::now() >= self.next {
                w.screen.window.request_redraw();
                el.set_control_flow(ControlFlow::Poll);
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(self.next));
            }
        }
    }
}
