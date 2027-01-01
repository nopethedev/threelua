//! Property animation used by TweenService.
use crate::dom::{Dom, Id};
use crate::schema::P;
use crate::types::Value;
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Begin,
    Playing,
    Paused,
    Completed,
    Cancelled,
}
pub struct Tween {
    pub id: u64,
    pub target: Id,
    /// (property, value when it started, goal)
    pub props: Vec<(P, Option<Value>, Value)>,
    pub time: f32,
    pub style: &'static str,
    pub dir: &'static str,
    pub repeats: i32,
    pub reverses: bool,
    pub delay: f32,
    pub elapsed: f32,
    pub state: State,
}

pub fn ease(style: &str, dir: &str, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match dir {
        "In" => ease_in(style, t),
        "InOut" if t < 0.5 => ease_in(style, t * 2.0) * 0.5,
        "InOut" => 1.0 - ease_in(style, 2.0 - t * 2.0) * 0.5,
        _ => 1.0 - ease_in(style, 1.0 - t),
    }
}
fn ease_in(style: &str, t: f32) -> f32 {
    match style {
        "Linear" => t,
        "Sine" => 1.0 - (t * PI * 0.5).cos(),
        "Cubic" => t.powi(3),
        "Quart" => t.powi(4),
        "Quint" => t.powi(5),
        "Exponential" => {
            if t <= 0.0 {
                0.0
            } else {
                2f32.powf(10.0 * (t - 1.0))
            }
        }
        "Circular" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "Back" => t * t * (2.70158 * t - 1.70158),
        "Elastic" => {
            if t <= 0.0 || t >= 1.0 {
                t
            } else {
                -2f32.powf(10.0 * (t - 1.0)) * ((t - 1.075) * 2.0 * PI / 0.3).sin()
            }
        }
        "Bounce" => {
            let u = 1.0 - t;
            let (n, d) = (7.5625, 2.75);
            1.0 - if u < 1.0 / d {
                n * u * u
            } else if u < 2.0 / d {
                n * (u - 1.5 / d).powi(2) + 0.75
            } else if u < 2.5 / d {
                n * (u - 2.25 / d).powi(2) + 0.9375
            } else {
                n * (u - 2.625 / d).powi(2) + 0.984375
            }
        }
        _ => t * t,
    }
}

impl Tween {
    /// Advances and writes the properties. Returns true when it just finished.
    pub fn step(&mut self, dom: &mut Dom, dt: f32) -> bool {
        if self.state != State::Playing {
            return false;
        }
        if !dom.exists(self.target) {
            self.state = State::Cancelled;
            return true;
        }
        self.elapsed += dt;
        let e = self.elapsed - self.delay;
        if e < 0.0 {
            return false;
        }
        for (p, from, _) in &mut self.props {
            if from.is_none() {
                *from = dom.read(self.target, *p);
            }
        }
        let leg = self.time.max(1e-5);
        let cycle = if self.reverses { leg * 2.0 } else { leg };
        let done = self.repeats >= 0 && e >= cycle * (self.repeats + 1) as f32;
        let t = if done {
            if self.reverses { 0.0 } else { 1.0 }
        } else {
            let c = (e % cycle) / leg;
            if c > 1.0 { 2.0 - c } else { c }
        };
        let k = ease(self.style, self.dir, t);
        for (p, from, to) in &self.props {
            let v = if done && !self.reverses { Some(to.clone()) } else { from.as_ref().and_then(|f| f.lerp(to, k)) };
            if let Some(v) = v {
                let _ = dom.set(self.target, *p, v);
            }
        }
        if done {
            self.state = State::Completed;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ENUMS;
    #[test]
    fn easing_hits_both_ends() {
        for s in ENUMS.iter().find(|e| e.0 == "EasingStyle").unwrap().1 {
            for d in ["In", "Out", "InOut"] {
                assert!(ease(s, d, 0.0).abs() < 0.002, "{s} {d} start {}", ease(s, d, 0.0));
                assert!((ease(s, d, 1.0) - 1.0).abs() < 0.002, "{s} {d} end");
            }
        }
    }
}
