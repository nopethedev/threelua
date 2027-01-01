//! Keyboard and mouse state of the running game.
use crate::types::KEYS;
use glam::Vec2;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Key(&'static str, bool),
    /// 1 left, 2 right, 3 middle.
    Mouse(u8, bool),
    /// Position in UI pixels.
    Move(Vec2),
    /// Raw movement, still reported while the cursor is captured.
    Delta(Vec2),
    Wheel(f32),
    Text(String),
    /// Window lost focus: release everything.
    Blur,
}

#[derive(Default)]
pub struct Input {
    pub queue: Vec<InputEvent>,
    pub down: BTreeSet<&'static str>,
    pub pressed: BTreeSet<&'static str>,
    pub released: BTreeSet<&'static str>,
    pub mouse_down: [bool; 4],
    pub mouse_pressed: [bool; 4],
    pub mouse_released: [bool; 4],
    pub mouse: Vec2,
    pub delta: Vec2,
    pub wheel: f32,
    /// Scripts asked for the cursor to be captured.
    pub lock_center: bool,
    pub icon_hidden: bool,
}
/// The canonical name of a key, or None.
pub fn key(name: &str) -> Option<&'static str> {
    KEYS.iter().copied().find(|k| *k == name).or_else(|| {
        let alias = match name {
            "0" => "Zero",
            "1" => "One",
            "2" => "Two",
            "3" => "Three",
            "4" => "Four",
            "5" => "Five",
            "6" => "Six",
            "7" => "Seven",
            "8" => "Eight",
            "9" => "Nine",
            "Enter" => "Return",
            "Shift" => "LeftShift",
            "Ctrl" | "Control" => "LeftControl",
            "Alt" => "LeftAlt",
            "Esc" => "Escape",
            _ => return KEYS.iter().copied().find(|k| k.eq_ignore_ascii_case(name)),
        };
        KEYS.iter().copied().find(|k| *k == alias)
    })
}
impl Input {
    pub fn end_frame(&mut self) {
        self.pressed.clear();
        self.released.clear();
        self.mouse_pressed = [false; 4];
        self.mouse_released = [false; 4];
        self.delta = Vec2::ZERO;
        self.wheel = 0.0;
    }
    /// Applies one event to the state. Returns false for repeats that change nothing.
    pub fn apply(&mut self, e: &InputEvent) -> bool {
        match e {
            InputEvent::Key(k, true) => {
                let new = self.down.insert(k);
                if new {
                    self.pressed.insert(k);
                }
                new
            }
            InputEvent::Key(k, false) => {
                let had = self.down.remove(k);
                if had {
                    self.released.insert(k);
                }
                had
            }
            InputEvent::Mouse(b, d) => {
                let i = (*b as usize).min(3);
                let changed = self.mouse_down[i] != *d;
                self.mouse_down[i] = *d;
                if changed && *d {
                    self.mouse_pressed[i] = true;
                } else if changed {
                    self.mouse_released[i] = true;
                }
                changed
            }
            InputEvent::Move(p) => {
                self.mouse = *p;
                true
            }
            InputEvent::Delta(d) => {
                self.delta += *d;
                true
            }
            InputEvent::Wheel(w) => {
                self.wheel += *w;
                true
            }
            InputEvent::Text(_) | InputEvent::Blur => true,
        }
    }
    pub fn move_vector(&self, arrows: bool) -> Vec2 {
        let d = |a: &str, b: &str| self.down.contains(a) || (arrows && self.down.contains(b));
        let ax = |p: bool, n: bool| p as i32 as f32 - n as i32 as f32;
        Vec2::new(ax(d("D", "Right"), d("A", "Left")), ax(d("W", "Up"), d("S", "Down"))).clamp_length_max(1.0)
    }
}
