//! Windows: the surface shared by player and editor, and input translation.
pub mod player;

use crate::render::gpu::Gpu;
use anyhow::Result;
use std::sync::Arc;
use wgpu::*;
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Icon, Window};

/// A window's drawing surface.
pub struct Screen {
    pub window: Arc<Window>,
    pub gpu: Gpu,
    surface: Surface<'static>,
    config: SurfaceConfiguration,
    /// Format to render in; the surface itself may only offer its sRGB twin.
    pub format: TextureFormat,
}
impl Screen {
    pub fn new(window: Arc<Window>, vsync: bool, hdr: bool) -> Result<Screen> {
        let instance = Gpu::instance();
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(instance, Some(&surface))?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let has = |f| caps.formats.contains(&f);
        let (stored, format) = if hdr && has(TextureFormat::Rgba16Float) {
            (TextureFormat::Rgba16Float, TextureFormat::Rgba16Float)
        } else if let Some(f) = [TextureFormat::Bgra8Unorm, TextureFormat::Rgba8Unorm].into_iter().find(|f| has(*f)) {
            (f, f)
        } else {
            let f = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
            (f, f.remove_srgb_suffix())
        };
        let size = window.inner_size();
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format: stored,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync },
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: if stored == format { vec![] } else { vec![format] },
        };
        surface.configure(&gpu.device, &config);
        Ok(Screen { window, gpu, surface, config, format })
    }
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }
    pub fn set_vsync(&mut self, on: bool) {
        self.config.present_mode = if on { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
        self.surface.configure(&self.gpu.device, &self.config);
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 && (w, h) != self.size() {
            let max = self.gpu.device.limits().max_texture_dimension_2d;
            self.config.width = w.min(max);
            self.config.height = h.min(max);
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }
    /// The next image to draw on, or None when this frame should be skipped.
    pub fn next(&mut self) -> Result<Option<(SurfaceTexture, TextureView)>> {
        let s = self.window.inner_size();
        if s.width == 0 || s.height == 0 {
            return Ok(None); // minimised
        }
        self.resize(s.width, s.height);
        let t = match self.surface.get_current_texture() {
            Ok(t) => t,
            Err(SurfaceError::Timeout) => return Ok(None),
            Err(SurfaceError::Lost | SurfaceError::Outdated) => {
                self.surface.configure(&self.gpu.device, &self.config);
                match self.surface.get_current_texture() {
                    Ok(t) => t,
                    Err(SurfaceError::OutOfMemory) => anyhow::bail!("the graphics card ran out of memory"),
                    Err(_) => return Ok(None),
                }
            }
            Err(SurfaceError::OutOfMemory) => anyhow::bail!("the graphics card ran out of memory"),
            Err(SurfaceError::Other) => return Ok(None),
        };
        let v = t.texture.create_view(&TextureViewDescriptor { format: Some(self.format), ..Default::default() });
        Ok(Some((t, v)))
    }
}

pub fn icon(img: &image::RgbaImage) -> Option<Icon> {
    let i = image::imageops::resize(img, 64, 64, image::imageops::FilterType::Lanczos3);
    Icon::from_rgba(i.into_raw(), 64, 64).ok()
}
pub fn logo_icon() -> Option<Icon> {
    icon(&crate::art::builtin("icon")?)
}
/// Shows a problem even when no terminal is attached.
pub fn alert(text: &str) {
    eprintln!("error: {text}");
    if cfg!(windows) {
        rfd::MessageDialog::new().set_title("ThreeLua").set_level(rfd::MessageLevel::Error).set_description(text).show();
    }
}

pub fn mouse(b: MouseButton) -> Option<u8> {
    Some(match b {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 3,
        _ => return None,
    })
}
/// Names follow the position on a US keyboard, so WASD stays in place on every layout.
pub fn key(k: PhysicalKey) -> Option<&'static str> {
    let PhysicalKey::Code(c) = k else { return None };
    use KeyCode::*;
    Some(match c {
        KeyA => "A", KeyB => "B", KeyC => "C", KeyD => "D", KeyE => "E", KeyF => "F", KeyG => "G", KeyH => "H",
        KeyI => "I", KeyJ => "J", KeyK => "K", KeyL => "L", KeyM => "M", KeyN => "N", KeyO => "O", KeyP => "P",
        KeyQ => "Q", KeyR => "R", KeyS => "S", KeyT => "T", KeyU => "U", KeyV => "V", KeyW => "W", KeyX => "X",
        KeyY => "Y", KeyZ => "Z",
        Digit0 | Numpad0 => "Zero", Digit1 | Numpad1 => "One", Digit2 | Numpad2 => "Two", Digit3 | Numpad3 => "Three",
        Digit4 | Numpad4 => "Four", Digit5 | Numpad5 => "Five", Digit6 | Numpad6 => "Six", Digit7 | Numpad7 => "Seven",
        Digit8 | Numpad8 => "Eight", Digit9 | Numpad9 => "Nine",
        Space => "Space", Enter | NumpadEnter => "Return", Escape => "Escape", Backspace => "Backspace", Tab => "Tab",
        ShiftLeft => "LeftShift", ShiftRight => "RightShift", ControlLeft => "LeftControl", ControlRight => "RightControl",
        AltLeft => "LeftAlt", AltRight => "RightAlt", ArrowUp => "Up", ArrowDown => "Down", ArrowLeft => "Left",
        ArrowRight => "Right", Delete => "Delete", Insert => "Insert", Home => "Home", End => "End", PageUp => "PageUp",
        PageDown => "PageDown", Minus | NumpadSubtract => "Minus", Equal | NumpadAdd => "Equals", Comma => "Comma",
        Period | NumpadDecimal => "Period", Slash | NumpadDivide => "Slash", Semicolon => "Semicolon", Quote => "Quote",
        BracketLeft => "LeftBracket", BracketRight => "RightBracket", Backslash => "BackSlash", Backquote => "Backquote",
        F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6", F7 => "F7", F8 => "F8", F9 => "F9",
        F10 => "F10", F11 => "F11", F12 => "F12",
        _ => return None,
    })
}
