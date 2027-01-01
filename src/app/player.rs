//! The window a game runs in.
use super::{key, mouse, Screen};
use crate::engine::{Engine, Level, LogLine, Options, World};
use crate::input::InputEvent;
use crate::play;
use crate::project::{Project, Settings};
use crate::render::{Quality, Renderer};
use anyhow::Result;
use glam::Vec2;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{CursorGrabMode, CursorIcon, Fullscreen, Window, WindowId};

/// Folder for SaveService data.
pub fn save_dir() -> Option<std::path::PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let base = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))
    };
    base.map(|b| b.join("ThreeLua").join("saves"))
}

/// Cursor capture and shape.
#[derive(Default)]
pub struct Cursor {
    grabbed: bool,
    hidden: bool,
    hand: bool,
    pub at: Vec2,
}
impl Cursor {
    /// Holds the cursor in place, or lets it go where it was.
    pub fn grab(&mut self, win: &Window, want: bool) {
        if want != self.grabbed {
            self.grabbed = want;
            if want {
                // Not every system can lock the cursor in place; confining it is the next best.
                if win.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                    let _ = win.set_cursor_grab(CursorGrabMode::Confined);
                }
            } else {
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                let _ = win.set_cursor_position(PhysicalPosition::new(self.at.x, self.at.y));
            }
        }
    }
    pub fn update(&mut self, win: &Window, want_grab: bool, hide: bool, hand: bool) {
        self.grab(win, want_grab);
        let hide = hide || want_grab;
        if hide != self.hidden {
            self.hidden = hide;
            win.set_cursor_visible(!hide);
        }
        if hand != self.hand {
            self.hand = hand;
            win.set_cursor(if hand { CursorIcon::Pointer } else { CursorIcon::Default });
        }
    }
    pub fn grabbed(&self) -> bool {
        self.grabbed
    }
}
/// (capture, hide) as the running game wants it.
pub fn cursor_wishes(w: &World) -> (bool, bool) {
    let drag = w.cam.active && (w.input.mouse_down[2] || w.cam.first_person);
    (w.input.lock_center || drag, w.input.icon_hidden)
}

pub struct Setup {
    pub project: Project,
    pub scene: Option<String>,
    pub fullscreen: bool,
    pub size: Option<(u32, u32)>,
    pub quality: Option<String>,
}
struct App {
    s: Setup,
    run: Option<Running>,
    error: Option<anyhow::Error>,
}
struct Running {
    screen: Screen,
    r: Renderer,
    e: Engine,
    cursor: Cursor,
    last: Instant,
    frames: u32,
    since: Instant,
    show_stats: bool,
    /// The settings the window and renderer were last set up with.
    applied: Settings,
    /// When the next frame is due.
    next: Instant,
}

pub fn run(s: Setup) -> Result<()> {
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App { s, run: None, error: None };
    el.run_app(&mut app)?;
    app.error.map(Err).unwrap_or(Ok(()))
}
fn print(l: &LogLine) {
    if l.level == Level::Info {
        println!("{}", play::format_log(l));
    } else {
        eprintln!("{}", play::format_log(l));
    }
}

impl App {
    fn start(&self, el: &ActiveEventLoop) -> Result<Running> {
        let p = &self.s.project;
        let mut st = p.settings.clone();
        st.fullscreen |= self.s.fullscreen;
        if let Some(q) = &self.s.quality {
            st.quality = q.clone();
        }
        let st = &st;
        let (w, h) = self.s.size.unwrap_or((st.width, st.height));
        let custom = (!st.icon.is_empty()).then(|| p.files.read(&st.icon).ok()).flatten();
        let custom = custom.and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgba8());
        let mut attrs = Window::default_attributes()
            .with_title(&st.name)
            .with_resizable(st.resizable)
            .with_inner_size(LogicalSize::new(w, h))
            .with_window_icon(custom.as_ref().and_then(super::icon).or_else(super::logo_icon));
        if self.s.size.is_some() {
            attrs = attrs.with_inner_size(PhysicalSize::new(w, h));
        }
        if st.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs)?);
        let screen = Screen::new(window, st.vsync, st.hdr_output)?;
        let r = Renderer::new(&screen.gpu, Quality::of(st), screen.format);
        println!("Graphics: {}{}", screen.gpu.name(), if r.hdr_out { ", HDR" } else { "" });
        let opts = Options { audio: true, studio: false, save_dir: save_dir(), scene: self.s.scene.clone() };
        let e = Engine::new(p, opts)?;
        e.world.borrow_mut().settings = st.clone();
        let now = Instant::now();
        Ok(Running { applied: st.clone(), next: now, screen, r, e, cursor: Cursor::default(), last: now, frames: 0, since: now, show_stats: false })
    }
    fn fail(&mut self, el: &ActiveEventLoop, e: anyhow::Error) {
        self.error = Some(e);
        el.exit();
    }
}
impl Running {
    /// Follows settings a script changed.
    fn apply(&mut self) {
        let new = self.e.world.borrow().settings.clone();
        if new == self.applied {
            return;
        }
        if new.fullscreen != self.applied.fullscreen {
            self.screen.window.set_fullscreen(new.fullscreen.then_some(Fullscreen::Borderless(None)));
        }
        if new.vsync != self.applied.vsync {
            self.screen.set_vsync(new.vsync);
        }
        let q = Quality::of(&new);
        if q != self.r.quality {
            self.r = Renderer::new(&self.screen.gpu, q, self.screen.format);
        }
        self.applied = new;
    }
    fn frame(&mut self) -> Result<bool> {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32();
        self.last = now;
        let (w, h) = self.screen.size();
        self.e.world.borrow_mut().viewport = Vec2::new(w as f32, h as f32);
        let asleep = {
            let mut w = self.e.world.borrow_mut();
            w.set_loudness();
            !w.focused && w.settings.pause_in_background
        };
        if !asleep {
            self.e.step(dt);
        }
        self.apply();
        let fps = if asleep { 10 } else { self.applied.max_fps };
        self.next = if fps == 0 {
            now
        } else {
            // Counting from when this frame was due keeps the rate exact; a long stall starts over.
            let step = std::time::Duration::from_secs_f64(1.0 / fps as f64);
            (self.next + step).max(now)
        };
        self.e.take_log().iter().for_each(print);
        let (grab, hide) = cursor_wishes(&self.e.world.borrow());
        self.cursor.update(&self.screen.window, grab, hide, self.e.pointing());
        if let Some((t, v)) = self.screen.next()? {
            let (w, h) = self.screen.size();
            play::draw(&mut self.r, &self.e.world.borrow(), &v, w, h);
            self.screen.window.pre_present_notify();
            t.present();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        for p in self.r.assets.problems.drain(..) {
            eprintln!("warning: {p}");
        }
        self.frames += 1;
        let t = self.since.elapsed().as_secs_f32();
        if t >= 0.5 {
            if self.show_stats {
                let s = self.r.stats;
                self.screen.window.set_title(&format!(
                    "{} - {:.0} fps, {} draws, {} k triangles, {} lights",
                    self.e.world.borrow().settings.name,
                    self.frames as f32 / t,
                    s.draws,
                    s.triangles / 1000,
                    s.lights
                ));
            }
            self.frames = 0;
            self.since = Instant::now();
        }
        Ok(!self.e.quit_requested())
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.run.is_none() {
            match self.start(el) {
                Ok(r) => self.run = Some(r),
                Err(e) => self.fail(el, e),
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        let Some(r) = &mut self.run else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => r.screen.resize(s.width, s.height),
            WindowEvent::RedrawRequested => match r.frame() {
                Ok(true) => {}
                Ok(false) => el.exit(),
                Err(e) => self.fail(el, e),
            },
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                let k = key(event.physical_key);
                if down && !event.repeat {
                    let win = &r.screen.window;
                    let alt = r.e.world.borrow().input.down.contains("LeftAlt");
                    if r.applied.fullscreen_key && (k == Some("F11") || (k == Some("Return") && alt)) {
                        let mut w = r.e.world.borrow_mut();
                        w.settings.fullscreen = !w.settings.fullscreen;
                    } else if k == Some("F9") {
                        r.show_stats = !r.show_stats;
                        win.set_title(&r.e.world.borrow().settings.name.clone());
                    }
                }
                if let Some(k) = k.filter(|_| !event.repeat || !down || matches!(k, Some("Backspace"))) {
                    r.e.push_input(InputEvent::Key(k, down));
                }
                if let (true, Some(t)) = (down, event.text) {
                    if t.chars().all(|c| !c.is_control()) {
                        r.e.push_input(InputEvent::Text(t.to_string()));
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(b) = mouse(button) {
                    r.e.push_input(InputEvent::Mouse(b, state == ElementState::Pressed));
                }
            }
            WindowEvent::CursorMoved { position: p, .. } if !r.cursor.grabbed() => {
                r.cursor.at = Vec2::new(p.x as f32, p.y as f32);
                let k = 1080.0 / r.screen.size().1 as f32;
                r.e.push_input(InputEvent::Move(r.cursor.at * k));
            }
            WindowEvent::MouseWheel { delta, .. } => r.e.push_input(InputEvent::Wheel(wheel(delta))),
            WindowEvent::Focused(on) => {
                r.e.world.borrow_mut().focused = on;
                if !on {
                    r.e.push_input(InputEvent::Blur);
                }
            }
            _ => {}
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, ev: DeviceEvent) {
        if let (Some(r), DeviceEvent::MouseMotion { delta }) = (&self.run, ev) {
            r.e.push_input(InputEvent::Delta(Vec2::new(delta.0 as f32, delta.1 as f32)));
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(r) = &self.run {
            if Instant::now() >= r.next {
                r.screen.window.request_redraw();
                el.set_control_flow(ControlFlow::Poll);
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(r.next));
            }
        }
    }
}
pub fn wheel(d: MouseScrollDelta) -> f32 {
    match d {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
    }
}
