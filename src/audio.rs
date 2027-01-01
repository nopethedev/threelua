//! Sound playback: a small mixer with pitch, panning and distance fade on top of rodio.
//! Without an audio device (servers, tests) everything still runs, just silently.
use crate::project::Files;
use anyhow::{bail, Result};
use rodio::Source;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RATE: u32 = 44100;

pub struct Clip {
    /// Interleaved stereo at 44.1 kHz.
    pub data: Vec<f32>,
}
impl Clip {
    pub fn seconds(&self) -> f32 {
        self.data.len() as f32 / 2.0 / RATE as f32
    }
}
struct Voice {
    clip: Arc<Clip>,
    pos: f64,
    speed: f64,
    gain: [f32; 2],
    /// Gain actually applied, eased towards `gain` to avoid clicks.
    cur: [f32; 2],
    looped: bool,
}
struct Mixer {
    voices: HashMap<u64, Voice>,
    frame: [f32; 2],
    right: bool,
    /// Loudness of everything, and the value it is easing from.
    master: f32,
    now: f32,
}
impl Default for Mixer {
    fn default() -> Self {
        Mixer { voices: HashMap::new(), frame: [0.0; 2], right: false, master: 1.0, now: 1.0 }
    }
}
struct Out(Arc<Mutex<Mixer>>);
impl Iterator for Out {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let mut m = self.0.lock().unwrap();
        if m.right {
            m.right = false;
            return Some(m.frame[1]);
        }
        let mut f = [0.0f32; 2];
        m.voices.retain(|_, v| {
            let n = v.clip.data.len() / 2;
            if n == 0 {
                return false;
            }
            if v.pos >= n as f64 {
                if !v.looped {
                    return false;
                }
                v.pos %= n as f64;
            }
            let i = v.pos as usize;
            let k = (v.pos - i as f64) as f32;
            let j = if i + 1 < n { i + 1 } else if v.looped { 0 } else { i };
            for c in 0..2 {
                v.cur[c] += (v.gain[c] - v.cur[c]) * 0.002;
                let (a, b) = (v.clip.data[i * 2 + c], v.clip.data[j * 2 + c]);
                f[c] += (a + (b - a) * k) * v.cur[c];
            }
            v.pos += v.speed;
            true
        });
        // Soft limit so stacked sounds do not crackle.
        m.now += (m.master - m.now) * 0.002;
        let k = m.now;
        m.frame = f.map(|s| (s * k).tanh());
        m.right = true;
        Some(m.frame[0])
    }
}
impl Source for Out {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub struct Audio {
    mixer: Arc<Mutex<Mixer>>,
    _stream: Option<rodio::OutputStream>,
    clips: HashMap<String, Option<Arc<Clip>>>,
    files: Files,
    pub warnings: Vec<String>,
    next_shot: u64,
}
impl Audio {
    pub fn new(files: Files, device: bool) -> Self {
        let mixer = Arc::new(Mutex::new(Mixer::default()));
        let stream = device
            .then(|| rodio::OutputStreamBuilder::open_default_stream().ok())
            .flatten()
            .map(|mut s| {
                s.log_on_drop(false);
                s.mixer().add(Out(mixer.clone()));
                s
            });
        Audio { mixer, _stream: stream, clips: HashMap::new(), files, warnings: vec![], next_shot: 1 << 63 }
    }
    pub fn clip(&mut self, id: &str) -> Option<Arc<Clip>> {
        if id.is_empty() {
            return None;
        }
        if let Some(c) = self.clips.get(id) {
            return c.clone();
        }
        let r = match id.strip_prefix("threelua://") {
            Some(n) => synth(n),
            None => self.files.read(id).and_then(decode),
        };
        let c = match r {
            Ok(c) => Some(Arc::new(c)),
            Err(e) => {
                self.warnings.push(format!("sound {id}: {e:#}"));
                None
            }
        };
        self.clips.insert(id.into(), c.clone());
        c
    }
    pub fn play(&mut self, key: u64, clip: Arc<Clip>, from: f32, looped: bool) {
        if self._stream.is_none() {
            return;
        }
        let pos = (from.max(0.0) * RATE as f32) as f64;
        self.mixer.lock().unwrap().voices.insert(key, Voice { clip, pos, speed: 1.0, gain: [0.0; 2], cur: [0.0; 2], looped });
    }
    pub fn update(&mut self, key: u64, gain: [f32; 2], speed: f32, looped: bool) {
        if let Some(v) = self.mixer.lock().unwrap().voices.get_mut(&key) {
            if v.cur == [0.0; 2] {
                v.cur = gain;
            }
            v.gain = gain;
            v.speed = speed.clamp(0.05, 8.0) as f64;
            v.looped = looped;
        }
    }
    pub fn stop(&mut self, key: u64) {
        self.mixer.lock().unwrap().voices.remove(&key);
    }
    /// Whether a sound is being tracked. Always true without a device, so nothing restarts.
    pub fn has(&self, key: u64) -> bool {
        self._stream.is_none() || self.mixer.lock().unwrap().voices.contains_key(&key)
    }
    /// Loudness of everything together, 0 to 1.
    pub fn master(&mut self, v: f32) {
        self.mixer.lock().unwrap().master = v.clamp(0.0, 1.0);
    }
    pub fn stop_all(&mut self) {
        self.mixer.lock().unwrap().voices.clear();
    }
    /// Fire and forget.
    pub fn one_shot(&mut self, id: &str, volume: f32, speed: f32) {
        if let Some(c) = self.clip(id) {
            self.next_shot += 1;
            let k = self.next_shot;
            self.play(k, c, 0.0, false);
            self.update(k, [volume; 2], speed, false);
        }
    }
}

fn decode(bytes: Vec<u8>) -> Result<Clip> {
    let d = rodio::Decoder::new(std::io::Cursor::new(bytes))?;
    let (ch, rate) = (d.channels().max(1) as usize, d.sample_rate());
    // Ten minutes is plenty and stops a broken header from eating all memory.
    let s: Vec<f32> = d.take(rate as usize * ch * 600).collect();
    let n = s.len() / ch;
    if n == 0 || rate == 0 {
        bail!("no audio in the file");
    }
    let out_n = (n as u64 * RATE as u64 / rate as u64) as usize;
    let mut data = Vec::with_capacity(out_n * 2);
    for i in 0..out_n {
        let p = i as f64 * rate as f64 / RATE as f64;
        let a = (p as usize).min(n - 1);
        let b = (a + 1).min(n - 1);
        let k = (p - a as f64) as f32;
        for c in 0..2 {
            let c = c.min(ch - 1);
            data.push(s[a * ch + c] + (s[b * ch + c] - s[a * ch + c]) * k);
        }
    }
    Ok(Clip { data })
}

pub const BUILTIN: &[&str] =
    &["click", "hover", "coin", "jump", "land", "step", "hit", "explosion", "powerup", "win", "lose", "laser", "door", "wind", "blip", "whoosh"];

/// Built-in effects, generated so that a new project has sound without shipping any files.
fn synth(name: &str) -> Result<Clip> {
    let mut seed = 0x2545F491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let sin = |f: f32, t: f32| (t * f * TAU).sin();
    let sq = |f: f32, t: f32| if (t * f).fract() < 0.5 { 0.5 } else { -0.5 };
    let fade = |t: f32, d: f32| (1.0 - t / d).clamp(0.0, 1.0);
    let notes = |t: f32, step: f32, ns: &[f32]| ns[((t / step) as usize).min(ns.len() - 1)];
    let mut lp = 0.0f32;
    let (len, mut f): (f32, Box<dyn FnMut(f32) -> f32>) = match name {
        "click" => (0.06, Box::new(move |t| sin(1100.0 - t * 6000.0, t) * fade(t, 0.06).powi(2) * 0.5)),
        "hover" => (0.04, Box::new(move |t| sin(700.0, t) * fade(t, 0.04) * 0.2)),
        "coin" => (0.4, Box::new(move |t| {
            let f = if t < 0.07 { 988.0 } else { 1319.0 };
            (sq(f, t) * 0.5 + sin(f, t) * 0.5) * fade(t, 0.4) * 0.45
        })),
        "jump" => (0.22, Box::new(move |t| sin(220.0 + 900.0 * t, t) * fade(t, 0.22) * 0.45)),
        "land" => (0.16, Box::new(move |t| {
            lp += (noise() - lp) * 0.08;
            (sin(90.0 - t * 200.0, t) * 0.5 + lp) * fade(t, 0.16).powi(2)
        })),
        "step" => (0.09, Box::new(move |t| {
            lp += (noise() - lp) * 0.2;
            lp * fade(t, 0.09).powi(2) * 0.6
        })),
        "hit" => (0.2, Box::new(move |t| (noise() * 0.5 + sin(160.0 - 300.0 * t, t)) * fade(t, 0.2).powi(3) * 0.7)),
        "explosion" => (1.3, Box::new(move |t| {
            lp += (noise() - lp) * (0.35 * fade(t, 1.3).powi(2) + 0.01);
            (lp * 1.5 + sin(55.0 - 20.0 * t, t) * 0.4) * fade(t, 1.3).powi(2)
        })),
        "powerup" => (0.6, Box::new(move |t| {
            let f = notes(t, 0.1, &[523.0, 659.0, 784.0, 1047.0, 1319.0, 1568.0]);
            (sq(f, t) * 0.4 + sin(f, t) * 0.4) * fade(t, 0.6).sqrt() * 0.4
        })),
        "win" => (1.1, Box::new(move |t| {
            let f = notes(t, 0.16, &[523.0, 659.0, 784.0, 1047.0]);
            (sin(f, t) + sin(f * 1.5, t) * 0.5 + sin(f * 2.0, t) * 0.25) * fade(t, 1.1) * 0.35
        })),
        "lose" => (0.9, Box::new(move |t| {
            let f = notes(t, 0.22, &[392.0, 370.0, 349.0, 262.0]);
            (sin(f, t) + sq(f, t) * 0.3) * fade(t, 0.9) * 0.4
        })),
        "laser" => (0.25, Box::new(move |t| sq(1600.0 * (-t * 9.0).exp() + 120.0, t) * fade(t, 0.25) * 0.4)),
        "door" => (0.5, Box::new(move |t| {
            lp += (noise() - lp) * 0.05;
            (lp * 1.4 + sq(70.0 + 20.0 * sin(6.0, t), t) * 0.15) * fade(t, 0.5) * (t * 20.0).min(1.0)
        })),
        "blip" => (0.14, Box::new(move |t| (sin(660.0, t) + sin(1320.0, t) * 0.3) * fade(t, 0.14).powi(2) * 0.45)),
        "whoosh" => (0.7, Box::new(move |t| {
            let swell = (t / 0.7 * std::f32::consts::PI).sin();
            lp += (noise() - lp) * (0.03 + 0.25 * swell);
            lp * swell * 0.9
        })),
        // Loops cleanly: the swell is periodic over its four seconds.
        "wind" => (4.0, Box::new(move |t| {
            lp += (noise() - lp) * (0.02 + 0.012 * sin(0.25, t));
            lp * (1.0 + 0.4 * sin(0.5, t)) * (t * 20.0).min((4.0 - t) * 20.0).min(1.0)
        })),
        _ => bail!("no built-in sound has this name; try {}", BUILTIN.join(", ")),
    };
    let n = (len * RATE as f32) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let s = f(i as f32 / RATE as f32);
        data.extend([s, s]);
    }
    Ok(Clip { data })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin_sounds_are_audible_and_bounded() {
        for n in BUILTIN {
            let c = synth(n).unwrap();
            let peak = c.data.iter().fold(0f32, |a, s| a.max(s.abs()));
            assert!(peak > 0.05 && peak <= 2.0, "{n} peak {peak}");
        }
        assert!(synth("nope").is_err());
    }
}
