//! The editor's window and the screen for choosing a project.
use super::theme;
use super::*;
use super::home::Home;
use super::prefs::{preview_file, Prefs};
use crate::app::{self, player::Cursor, Screen};
use crate::mcp::{self, Reply, Server};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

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
    /// When to take the picture for the start screen.
    picture: Option<Instant>,
}
struct App {
    folder: Option<PathBuf>,
    prefs: Prefs,
    win: Option<Win>,
    error: Option<anyhow::Error>,
    next: Instant,
    /// Calls from AI programs.
    agent: Option<Server>,
}
/// Something arrived from another thread.
struct Wake;
pub fn run(folder: Option<PathBuf>) -> Result<()> {
    let el = EventLoop::<Wake>::with_user_event().build()?;
    let proxy = el.create_proxy();
    let agent = mcp::live_dir().and_then(|d| {
        let wake = move || {
            let _ = proxy.send_event(Wake);
        };
        Server::start(&d, wake).map_err(|e| eprintln!("warning: AI programs cannot connect: {e:#}")).ok()
    });
    let mut app = App { folder, prefs: Prefs::load(), win: None, error: None, next: Instant::now(), agent };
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
        ctx.set_zoom_factor(self.prefs.ui_scale);
        let max = screen.gpu.device.limits().max_texture_dimension_2d as usize;
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(max));
        let paint = Paint::new(&screen.gpu, screen.format);
        let mut w = Win { screen, state, ctx, paint, studio: None, home: Home::new(&self.prefs), cursor: Cursor::default(), last: Instant::now(), title: String::new(), picture: None };
        if let Some(ed) = ed {
            self.show(&mut w, ed);
        }
        Ok(w)
    }
    fn show(&mut self, w: &mut Win, mut ed: Editor) {
        self.prefs.used(&ed.folder);
        self.prefs.save();
        ed.use_prefs(self.prefs.clone());
        w.picture = Some(Instant::now() + Duration::from_secs(2));
        w.studio = Some(Studio::new(w.ctx.clone(), ed, &w.screen.gpu));
    }
    /// Carries out what AI programs asked for. This also works while the window is minimised.
    fn serve(&mut self) {
        let (Some(mut w), Some(agent)) = (self.win.take(), self.agent.take()) else { return };
        while let Ok(c) = agent.calls.try_recv() {
            if !self.prefs.mcp {
                c.answer(Err(anyhow::anyhow!("the user turned off MCP connections in ThreeLua's Editor settings")));
                continue;
            }
            // On the start screen a project can simply be opened.
            if let (None, "show", Some(f)) = (&w.studio, c.tool.as_str(), &c.folder) {
                match Editor::open(f.clone()) {
                    Ok(ed) => self.show(&mut w, ed),
                    Err(e) => {
                        c.answer(Err(e));
                        continue;
                    }
                }
            }
            match &mut w.studio {
                Some(s) => s.serve(&c),
                None => c.reply(Reply::Elsewhere(None)),
            }
        }
        (self.win, self.agent) = (Some(w), Some(agent));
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
                let (home, old) = (&mut w.home, self.prefs.clone());
                let full = w.ctx.run(input, |c| home.ui(c, &mut self.prefs));
                if self.prefs != old {
                    self.prefs.save();
                    theme::apply(&w.ctx, !self.prefs.light);
                    w.ctx.set_zoom_factor(self.prefs.ui_scale);
                }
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
            if e.prefs != self.prefs {
                self.prefs = e.prefs.clone();
                self.prefs.save();
            }
            if std::mem::take(&mut e.just_saved) {
                w.picture = Some(now);
            }
            if w.picture.is_some_and(|t| t <= now) && e.tab == Tab::Scene && !e.playing() {
                w.picture = None;
                if let Some((f, i)) = preview_file(&e.folder).zip(s.picture(280, 176)) {
                    let _ = std::fs::create_dir_all(f.parent().unwrap());
                    let _ = i.save(f);
                }
            }
            let e = &mut s.ed;
            if e.quit {
                el.exit();
            }
            if let Some(p) = e.open_other.take() {
                w.studio = None;
                w.home.refresh();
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
impl ApplicationHandler<Wake> for App {
    fn user_event(&mut self, _: &ActiveEventLoop, _: Wake) {
        self.serve();
        self.next = Instant::now();
    }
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
