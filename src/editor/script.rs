//! The script editor: highlighting, checking, completion and navigation.
use super::theme::{self, Shades, ACCENT, RED};
use super::*;
use crate::api::{self, K};
use crate::schema::{schema, ClassDef};
use crate::syntax::{tokenize, Kind};
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use std::hash::{Hash, Hasher};


pub struct Item {
    pub label: String,
    /// Text put into the script.
    pub insert: String,
    pub detail: String,
    pub doc: String,
    color: u8,
}
#[derive(Default)]
pub struct State {
    pub jump: Option<(Id, u32)>,
    pub want_focus: bool,
    job: Option<(u64, LayoutJob)>,
    check: Option<(u64, Option<(u32, String)>)>,
    items: Vec<Item>,
    pick: usize,
    /// Byte length of the word being completed.
    prefix: usize,
    /// Completion was closed for this text.
    hushed: bool,
    find: Option<String>,
    find_focus: bool,
    replace: String,
}
fn hash(t: &str, extra: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (t, extra).hash(&mut h);
    h.finish()
}
struct Palette {
    key: Color32,
    text: Color32,
    num: Color32,
    dim: Color32,
    call: Color32,
    known: Color32,
}
fn palette(dark: bool) -> Palette {
    let g = Color32::from_rgb;
    if dark {
        Palette { key: g(238, 142, 98), text: g(158, 200, 124), num: g(226, 190, 106), dim: g(120, 124, 122), call: g(122, 184, 222), known: g(108, 200, 184) }
    } else {
        Palette { key: g(178, 70, 20), text: g(50, 120, 40), num: g(150, 98, 0), dim: g(128, 132, 130), call: g(20, 92, 160), known: g(0, 116, 104) }
    }
}
const KNOWN: &[&str] = &[
    "game", "Scenes", "workspace", "Workspace", "script", "Storage", "Players", "Lighting", "Instance", "Enum", "task", "math", "string", "table",
    "Vector3", "Vector2", "Color3", "CFrame", "UDim2", "UDim", "TweenService", "TweenInfo", "RunService", "Input", "UserInputService", "SoundService",
    "GameSettings",
    "Debris", "CollectionService", "SaveService", "HttpService", "NumberRange", "NumberSequence", "ColorSequence", "RaycastParams", "Random", "self",
];
pub fn highlight(src: &str, dark: bool, size: f32) -> LayoutJob {
    let p = palette(dark);
    let plain = Shades::of(dark).text;
    let mut job = LayoutJob::default();
    let mut add = |t: &str, c: Color32| {
        if !t.is_empty() {
            job.append(t, 0.0, TextFormat { font_id: theme::mono(size), color: c, line_height: Some((size * 1.41).round()), ..Default::default() });
        }
    };
    let toks = tokenize(src);
    let mut at = 0;
    for (k, t) in toks.iter().enumerate() {
        add(&src[at..t.range.start], plain);
        let s = &src[t.range.clone()];
        let next = toks.get(k + 1).map(|n| &src[n.range.clone()]);
        let after_dot = k > 0 && matches!(&src[toks[k - 1].range.clone()], "." | ":");
        add(
            s,
            match t.kind {
                Kind::Comment => p.dim,
                Kind::Str | Kind::Interp => p.text,
                Kind::Num => p.num,
                Kind::Keyword => p.key,
                Kind::Name if s == "continue" => p.key,
                Kind::Name if !after_dot && KNOWN.contains(&s) => p.known,
                Kind::Name if matches!(next, Some("(" | "{")) => p.call,
                _ => plain,
            },
        );
        at = t.range.end;
    }
    add(&src[at..], plain);
    if src.is_empty() {
        add(" ", plain);
    }
    job.wrap.max_width = f32::INFINITY;
    job
}

// ---- completion ----
#[derive(Clone)]
enum Ty {
    Node(Id),
    Class(&'static ClassDef),
    Lib(String),
    EnumRoot,
    Enum(u8),
}
const LUA_LIBS: &[(&str, &[&str])] = &[
    ("math", &["abs", "ceil", "clamp", "cos", "deg", "exp", "floor", "huge", "lerp", "log", "map", "max", "min", "noise", "pi", "rad", "random", "randomseed", "round", "sign", "sin", "sqrt", "tan", "atan"]),
    ("string", &["byte", "char", "endsWith", "find", "format", "gmatch", "gsub", "len", "lower", "match", "rep", "reverse", "split", "startsWith", "sub", "trim", "upper"]),
    ("table", &["clear", "clone", "concat", "create", "find", "freeze", "insert", "remove", "sort", "unpack"]),
    ("os", &["clock", "date", "time"]),
];
/// Splits `a.b:c("x").d` into its steps, reading backwards from the end of `s`.
fn chain(s: &str) -> Vec<String> {
    let b: Vec<char> = s.chars().collect();
    let mut i = b.len();
    let mut out = vec![];
    loop {
        let end = i;
        if i > 0 && (b[i - 1] == ')' || b[i - 1] == ']') {
            let mut depth = 0;
            while i > 0 {
                i -= 1;
                match b[i] {
                    ')' | ']' => depth += 1,
                    '(' | '[' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
        }
        while i > 0 && (b[i - 1].is_alphanumeric() || b[i - 1] == '_') {
            i -= 1;
        }
        if i == end {
            break;
        }
        out.push(b[i..end].iter().collect::<String>());
        if i > 0 && (b[i - 1] == '.' || b[i - 1] == ':') {
            i -= 1;
        } else {
            break;
        }
    }
    out.reverse();
    out
}
fn quoted(s: &str) -> Option<&str> {
    let a = s.find(['"', '\''])?;
    let q = s[a..].chars().next()?;
    let e = s[a + 1..].find(q)?;
    Some(&s[a + 1..a + 1 + e])
}
impl Editor {
    fn resolve(&self, steps: &[String], script: Id, before: &str, depth: u32) -> Option<Ty> {
        let d = self.design();
        let first = steps.first()?;
        let word = first.split('(').next().unwrap();
        let scene = d.scene_of(script).unwrap_or(self.scene);
        let mut skip = 1;
        let mut ty = match word {
            "script" => Ty::Node(script),
            "workspace" | "Workspace" => Ty::Node(scene),
            "game" => Ty::Node(d.root),
            "Scenes" => Ty::Node(d.scenes),
            "Storage" => Ty::Node(d.storage),
            "Players" => Ty::Node(d.players),
            "Lighting" => Ty::Class(class("Lighting")?),
            "Enum" => Ty::EnumRoot,
            "Instance" => match steps.get(1) {
                Some(n) if n.starts_with("new(") => {
                    skip = 2;
                    Ty::Class(class(quoted(n)?)?)
                }
                _ => Ty::Lib("Instance".into()),
            },
            w if LUA_LIBS.iter().any(|l| l.0 == w) || api::LIBS.iter().chain(api::TYPES).any(|l| l.0 == w) => Ty::Lib(w.into()),
            w => {
                // Follow the latest `local w = ...` above the cursor.
                if depth > 6 {
                    return None;
                }
                let mut found = None;
                for (n, l) in before.lines().enumerate() {
                    let t = l.trim().trim_start_matches("local ").trim_start();
                    if let Some(r) = t.strip_prefix(w).map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                        if !r.starts_with('=') {
                            found = Some((n, r.split("--").next().unwrap().trim().trim_end_matches(';').to_string()));
                        }
                    }
                }
                let Some((n, e)) = found else {
                    return match w {
                        "character" | "char" => Some(Ty::Class(class("Model")?)),
                        "player" | "plr" => Some(Ty::Class(class("Player")?)),
                        "hit" | "otherPart" | "other" | "part" => Some(Ty::Class(class("Part")?)),
                        "humanoid" => Some(Ty::Class(class("Humanoid")?)),
                        _ => None,
                    };
                };
                let c = chain(&e);
                if c.concat().len() + c.len() - 1 != e.len() {
                    return None; // more than a plain chain
                }
                let upto: usize = before.lines().take(n).map(|l| l.len() + 1).sum();
                self.resolve(&c, script, &before[..upto.min(before.len())], depth + 1)?
            }
        };
        for s in &steps[skip.min(steps.len())..] {
            let name = s.split('(').next().unwrap();
            let call = s.contains('(');
            ty = match ty {
                Ty::Node(id) => {
                    let i = d.get(id)?;
                    match name {
                        "Parent" => Ty::Node(i.parent?),
                        "FindFirstChild" | "WaitForChild" => Ty::Node(d.find(id, quoted(s)?)?),
                        "FindFirstChildOfClass" | "FindFirstChildWhichIsA" | "FindFirstAncestorOfClass" => Ty::Class(class(quoted(s)?)?),
                        "Clone" if call => Ty::Node(id),
                        "GetService" => self.resolve(&[quoted(s)?.to_string()], script, "", depth + 1)?,
                        "LocalPlayer" => Ty::Class(class("Player")?),
                        "CurrentCamera" => Ty::Class(class("Camera")?),
                        "Character" => Ty::Class(class("Model")?),
                        _ => Ty::Node(d.find(id, name)?),
                    }
                }
                Ty::Class(c) => match name {
                    "Clone" if call => Ty::Class(c),
                    "FindFirstChildOfClass" | "FindFirstChildWhichIsA" => Ty::Class(class(quoted(s)?)?),
                    "FindFirstChild" | "WaitForChild" if quoted(s) == Some("Humanoid") => Ty::Class(class("Humanoid")?),
                    "Character" => Ty::Class(class("Model")?),
                    "Humanoid" => Ty::Class(class("Humanoid")?),
                    "HumanoidRootPart" | "PrimaryPart" => Ty::Class(class("Part")?),
                    _ => return None,
                },
                Ty::EnumRoot => Ty::Enum(enum_type(name)?),
                _ => return None,
            };
        }
        Some(ty)
    }

    /// Suggestions for the cursor at the end of `before`. Returns the length of the word being typed.
    pub fn complete(&self, script: Id, before: &str) -> (Vec<Item>, usize) {
        let prefix: String = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        let head = &before[..before.len() - prefix.len()];
        let line = head.rsplit('\n').next().unwrap_or("");
        let mut v: Vec<Item> = vec![];
        let mut add = |label: &str, insert: String, detail: String, doc: &str, color: u8| {
            v.push(Item { label: label.into(), insert, detail, doc: doc.replace('`', ""), color });
        };
        // Inside strings and comments only the two useful cases get suggestions.
        let in_text = tokenize(before).last().is_some_and(|t| matches!(t.kind, Kind::Comment | Kind::Str | Kind::Interp) && t.range.end == before.len() && !before.ends_with(['"', '\'']));
        let open_quote = line.chars().filter(|c| *c == '"').count() % 2 == 1;
        if open_quote && !line.trim_start().starts_with("--") {
            if line.ends_with("Instance.new(\"") || ["OfClass(\"", "WhichIsA(\"", "IsA(\""].iter().any(|e| line.ends_with(e)) {
                for c in &schema().classes {
                    if c.creatable || !line.ends_with("new(\"") {
                        add(c.name, c.name.into(), "class".into(), c.doc, 2);
                    }
                }
            } else if let Some(h) = line.trim_end_matches('"').strip_suffix("(").or(Some(line)).filter(|h| h.ends_with("Child") || h.contains("Scenes:Load")) {
                if h.ends_with("Load") || h.contains("Scenes:Load") {
                    for s in self.design().children(self.design().scenes) {
                        let n = self.design().get(*s).unwrap().name.to_string();
                        add(&n, n.clone(), "scene".into(), "", 2);
                    }
                } else {
                    let base = h.rsplit_once(':').map(|x| x.0).unwrap_or("");
                    if let Some(Ty::Node(id)) = self.resolve(&chain(base), script, before, 0) {
                        for c in self.design().children(id) {
                            let i = self.design().get(*c).unwrap();
                            add(&i.name, i.name.to_string(), i.class.name.into(), "", 2);
                        }
                    }
                }
            }
        } else if in_text {
            return (vec![], 0);
        } else if head.ends_with('.') && !head.ends_with("..") || head.ends_with(':') {
            let colon = head.ends_with(':');
            let steps = chain(&head[..head.len() - 1]);
            match self.resolve(&steps, script, before, 0) {
                Some(Ty::Lib(l)) => {
                    for (n, _, members) in api::LIBS.iter().chain(api::TYPES) {
                        if *n == l {
                            for (sig, doc) in *members {
                                let Some(rest) = sig.strip_prefix(n) else { continue };
                                if rest.starts_with(if colon { ':' } else { '.' }) {
                                    for part in rest.split(", .") {
                                        let w: String = part.trim_start_matches(['.', ':']).chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                                        add(&w, w.clone(), part.trim_start_matches(['.', ':'])[w.len()..].to_string(), doc, 1);
                                    }
                                }
                            }
                        }
                    }
                    if let (false, Some(m)) = (colon, LUA_LIBS.iter().find(|x| x.0 == l)) {
                        for w in m.1 {
                            add(w, w.to_string(), String::new(), "", 1);
                        }
                    }
                }
                Some(Ty::EnumRoot) => ENUMS.iter().for_each(|e| add(e.0, e.0.into(), "enum".into(), "", 2)),
                Some(Ty::Enum(e)) => ENUMS[e as usize].1.iter().for_each(|i| add(i, i.to_string(), String::new(), "", 0)),
                Some(t @ (Ty::Node(_) | Ty::Class(_))) => {
                    let d = self.design();
                    let c = match t {
                        Ty::Node(id) => {
                            if !colon {
                                for k in d.children(id) {
                                    let i = d.get(*k).unwrap();
                                    add(&i.name, i.name.to_string(), i.class.name.into(), i.class.doc, 2);
                                }
                                add("Parent", "Parent".into(), "Instance".into(), "The object this one lives in.", 0);
                            }
                            d.get(id).map(|i| i.class)
                        }
                        Ty::Class(c) => {
                            if !colon {
                                add("Parent", "Parent".into(), "Instance".into(), "The object this one lives in.", 0);
                            }
                            Some(c)
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if !colon {
                            add("Name", "Name".into(), "string".into(), "Name of the object.", 0);
                            for p in &c.props {
                                add(p.id.name(), p.id.name().into(), p.ty.label(), p.doc, 0);
                            }
                        }
                        for m in api::members_of(c).filter(|m| (m.kind == K::Method) == colon) {
                            let det = if m.kind == K::Event { format!("event {}", m.sig) } else { m.sig.to_string() };
                            add(m.name, m.name.into(), det, m.doc, if m.kind == K::Event { 3 } else { 1 });
                        }
                    }
                }
                None => {
                    if colon && !steps.is_empty() {
                        for m in api::MEMBERS.iter().filter(|m| m.kind == K::Method && matches!(m.class, "Instance" | "BasePart" | "Humanoid")) {
                            add(m.name, m.name.into(), m.sig.into(), m.doc, 1);
                        }
                        add("Connect", "Connect".into(), "(fn) -> connection".into(), "Calls the function each time the event fires.", 1);
                        add("Once", "Once".into(), "(fn) -> connection".into(), "Like Connect, for the next time only.", 1);
                        add("Wait", "Wait".into(), "() -> ...".into(), "Waits for the event and returns its arguments.", 1);
                    }
                }
            }
        } else if !prefix.is_empty() && !prefix.starts_with(|c: char| c.is_ascii_digit()) {
            let mut seen = HashSet::new();
            for t in tokenize(before) {
                let w = &before[t.range.clone()];
                if t.kind == Kind::Name && t.range.end != before.len() && seen.insert(w) && w.len() > 2 && !KNOWN.contains(&w) {
                    add(w, w.into(), String::new(), "", 0);
                }
            }
            for k in crate::syntax::KEYWORDS.iter().chain(&["continue"]) {
                add(k, k.to_string(), "keyword".into(), "", 4);
            }
            for k in KNOWN {
                let doc = api::LIBS.iter().chain(api::TYPES).find(|l| l.0 == *k).map(|l| l.1).or(api::GLOBALS.iter().find(|g| g.0.split(['(', ' ']).next() == Some(*k)).map(|g| g.1));
                add(k, k.to_string(), String::new(), doc.unwrap_or(""), 2);
            }
            for k in ["print", "warn", "require", "pairs", "ipairs", "typeof", "tostring", "tonumber", "pcall", "error", "assert", "select", "time", "tick"] {
                add(k, k.into(), "function".into(), "", 1);
            }
        }
        let q = prefix.to_lowercase();
        v.retain(|i| i.label.to_lowercase().contains(&q) && !(i.label == prefix && i.color == 4));
        v.sort_by_key(|i| (!i.label.starts_with(&prefix), !i.label.to_lowercase().starts_with(&q)));
        let mut seen = HashSet::new();
        v.retain(|i| seen.insert(i.label.clone()));
        if v.len() == 1 && v[0].label == prefix {
            v.clear();
        }
        (v, prefix.len())
    }

    /// The tree that is saved with the project, also while the game runs.
    pub fn design(&self) -> &Dom {
        if self.playing() { &self.project.dom } else { &self.cur }
    }

    pub(super) fn script(&mut self, ui: &mut Ui, id: Id) {
        let Some(mut text) = self.design().get(id).map(|i| i.str(P::Source).to_string()) else {
            self.tab = Tab::Scene;
            return;
        };
        let s = Shades::from(ui);
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, s.field);
        let before_edit = text.clone();
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.sc.find.get_or_insert_default();
            self.sc.find_focus = true;
        }
        let h = hash(&text, 0);
        if self.sc.check.as_ref().is_none_or(|c| c.0 != h) {
            self.sc.check = Some((h, crate::lua::check_syntax(&text)));
        }
        let problem = self.sc.check.as_ref().unwrap().1.clone();
        let mut jump = self.sc.jump.take_if(|j| j.0 == id).map(|j| j.1);
        let mut select: Option<(usize, usize)> = None;

        // Header: where this script lives, and its state.
        egui::Frame::new().fill(s.panel).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(self.design().path(id)).color(s.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((l, e)) = &problem {
                        let t = RichText::new(format!("Line {l}: {e}")).color(RED);
                        if ui.add(egui::Label::new(t).truncate().sense(Sense::click())).on_hover_text(e).clicked() {
                            jump = Some(*l);
                        }
                    } else if self.playing() {
                        ui.label(RichText::new("The game is running. Changes apply the next time you press Play.").color(s.dim));
                    } else {
                        ui.label(RichText::new("No syntax problems").color(s.dim));
                    }
                });
            });
        });
        self.find_bar(ui, &mut text, &mut select, id);

        let edit_id = ui.make_persistent_id(("code", id.to_u64()));
        let focused = ui.memory(|m| m.has_focus(edit_id));
        let state = TextEdit::load_state(ui.ctx(), edit_id);
        let cur = state.as_ref().and_then(|s| s.cursor.char_range());
        let byte = |t: &str, c: usize| t.char_indices().nth(c).map_or(t.len(), |x| x.0);
        let mut move_to: Option<(usize, usize)> = None;
        if let (true, Some(c)) = (focused, cur) {
            let sorted = c.as_sorted_char_range();
            let (a, b) = (byte(&text, sorted.start), byte(&text, sorted.end));
            let hit = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
            let menu = !self.sc.items.is_empty();
            if menu {
                let n = self.sc.items.len();
                if hit(Modifiers::NONE, Key::ArrowDown) {
                    self.sc.pick = (self.sc.pick + 1) % n;
                }
                if hit(Modifiers::NONE, Key::ArrowUp) {
                    self.sc.pick = (self.sc.pick + n - 1) % n;
                }
                if hit(Modifiers::NONE, Key::Escape) {
                    self.sc.items.clear();
                    self.sc.hushed = true;
                }
            }
            if menu && !self.sc.items.is_empty() && (hit(Modifiers::NONE, Key::Tab) || hit(Modifiers::NONE, Key::Enter)) {
                let w = self.sc.items[self.sc.pick.min(self.sc.items.len() - 1)].insert.clone();
                let from = a - self.sc.prefix.min(a);
                text.replace_range(from..b, &w);
                let at = text[..from + w.len()].chars().count();
                move_to = Some((at, at));
                self.sc.items.clear();
                self.sc.hushed = true;
            } else if hit(Modifiers::NONE, Key::Enter) {
                let (add, back) = new_line(&text[..a], &text[b..]);
                text.replace_range(a..b, &add);
                let at = text[..a + add.len() - back].chars().count();
                move_to = Some((at, at));
            } else if hit(Modifiers::SHIFT, Key::Tab) {
                move_to = Some(indent(&mut text, a, b, false));
            } else if hit(Modifiers::NONE, Key::Tab) {
                if text[a..b].contains('\n') {
                    move_to = Some(indent(&mut text, a, b, true));
                } else {
                    text.replace_range(a..b, "    ");
                    let at = sorted.start + 4;
                    move_to = Some((at, at));
                }
            } else if hit(Modifiers::COMMAND, Key::Slash) {
                move_to = Some(comment(&mut text, a, b));
            }
        }
        if let Some(l) = jump {
            let at: usize = text.split('\n').take(l.saturating_sub(1) as usize).map(|x| x.chars().count() + 1).sum();
            let len = text.split('\n').nth(l.saturating_sub(1) as usize).map_or(0, |x| x.chars().count());
            select = Some((at, at + len));
        }
        let scroll_to = select;
        if let Some((a, b)) = select.or(move_to) {
            let mut st = state.unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
            st.store(ui.ctx(), edit_id);
        }
        if std::mem::take(&mut self.sc.want_focus) || (select.is_some() && self.sc.find.is_none()) {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }

        let dark = s.dark;
        let size = self.prefs.script_size;
        let lines = text.split('\n').count();
        let gutter = 18.0 + size * 0.61 * lines.max(100).to_string().len() as f32;
        let mut caret: Option<Rect> = None;
        let mut typed = false;
        ScrollArea::both().auto_shrink(false).id_salt(("code area", id.to_u64())).show(ui, |ui| {
            let avail = ui.available_size();
            let job = &mut self.sc.job;
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _: f32| {
                let t = buf.as_str();
                let h = hash(t, dark as u64 + 2 + ((size * 100.0) as u64) * 4);
                if job.as_ref().is_none_or(|j| j.0 != h) {
                    *job = Some((h, highlight(t, dark, size)));
                }
                ui.fonts_mut(|f| f.layout_job(job.as_ref().unwrap().1.clone()))
            };
            ui.horizontal_top(|ui| {
                ui.add_space(gutter);
                let out = TextEdit::multiline(&mut text)
                    .id(edit_id)
                    .frame(false)
                    .lock_focus(true)
                    .margin(egui::Margin { left: 8, right: 60, top: 6, bottom: 120 })
                    .desired_width((avail.x - gutter).max(200.0))
                    .min_size(vec2(0.0, avail.y))
                    .layouter(&mut layouter)
                    .show(ui);
                typed = out.response.changed();
                let g = &out.galley;
                let o = out.galley_pos;
                let clip = ui.clip_rect();
                let now = out.cursor_range.map(|c| g.pos_from_cursor(c.primary).translate(o.to_vec2()));
                caret = now.filter(|_| out.response.has_focus());
                if let Some((a, _)) = scroll_to {
                    let r = g.pos_from_cursor(CCursor::new(a)).translate(o.to_vec2());
                    ui.scroll_to_rect(r.expand2(vec2(40.0, 80.0)), Some(egui::Align::Center));
                } else if move_to.is_some() {
                    if let Some(r) = now {
                        ui.scroll_to_rect(r.expand2(vec2(8.0, 20.0)), None);
                    }
                }
                // Gutter, drawn over horizontal scrolling.
                let x0 = clip.left();
                let gr = Rect::from_min_max(pos2(x0, clip.top()), pos2(x0 + gutter, clip.bottom()));
                let p = ui.painter();
                p.rect_filled(gr, 0.0, s.field);
                p.vline(gr.right(), gr.y_range(), Stroke::new(1.0_f32, s.line.gamma_multiply(0.6)));
                let mut n = 1;
                for row in &g.rows {
                    let y = o.y + row.rect().center().y;
                    if y > clip.top() - 20.0 && y < clip.bottom() + 20.0 {
                        let bad = problem.as_ref().is_some_and(|q| q.0 == n);
                        let here = caret.is_some_and(|c| (c.center().y - y).abs() < 4.0);
                        if bad {
                            p.rect_filled(Rect::from_min_max(pos2(x0, y - 9.5), pos2(x0 + 3.0, y + 9.5)), 0.0, RED);
                        }
                        let c = if bad { RED } else if here { s.text } else { s.dim.gamma_multiply(0.75) };
                        p.text(pos2(gr.right() - 8.0, y), Align2::RIGHT_CENTER, n, theme::mono(size * 0.89), c);
                    }
                    n += row.ends_with_newline as u32;
                }
            });
        });
        if text != before_edit {
            self.dirty = true;
            self.last_edit.0.clear();
            self.sc.hushed = self.sc.hushed && !typed;
            let d = if self.play.is_some() { &mut self.project.dom } else { &mut self.cur };
            let _ = d.set(id, P::Source, Value::str(&text));
        }
        // Completion follows typing and never pops up just from moving the cursor.
        if typed {
            self.sc.hushed = false;
            let st = TextEdit::load_state(ui.ctx(), edit_id).and_then(|s| s.cursor.char_range());
            if let Some(c) = st {
                let (v, n) = self.complete(id, &text[..byte(&text, c.primary.index)]);
                self.sc.items = v;
                self.sc.prefix = n;
                self.sc.pick = 0;
            }
        } else if move_to.is_some() || ui.input(|i| i.pointer.any_pressed() || [Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End].iter().any(|k| i.key_pressed(*k))) {
            self.sc.items.clear();
        }
        if let Some(c) = caret.filter(|_| !self.sc.items.is_empty() && !self.sc.hushed) {
            self.completions(ui, c, full);
        }
    }

    fn completions(&mut self, ui: &mut Ui, caret: Rect, full: Rect) {
        let s = Shades::from(ui);
        let pal = palette(s.dark);
        let n = self.sc.items.len();
        let (rh, show) = (21.0, n.min(9));
        let size = vec2(430.0, rh * show as f32 + 8.0);
        let pick = self.sc.pick.min(n - 1);
        let doc = self.sc.items[pick].doc.clone();
        let extra = if doc.is_empty() { 0.0 } else { 40.0 };
        let below = caret.bottom() + size.y + extra + 8.0 < full.bottom();
        let at = pos2((caret.left() - 34.0).min(full.right() - size.x - 8.0), if below { caret.bottom() + 4.0 } else { caret.top() - size.y - extra - 4.0 });
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.id().with("complete")));
        let r = Rect::from_min_size(at, size + vec2(0.0, extra));
        p.add(egui::epaint::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(70) }.as_shape(r, 6.0));
        p.rect(r, 6.0, s.panel, Stroke::new(1.0_f32, s.line), egui::StrokeKind::Inside);
        let first = pick.saturating_sub(show - 1).min(n - show);
        for (row, k) in (first..first + show).enumerate() {
            let i = &self.sc.items[k];
            let rr = Rect::from_min_size(at + vec2(4.0, 4.0 + row as f32 * rh), vec2(size.x - 8.0, rh));
            if k == pick {
                p.rect_filled(rr, 4.0, s.select);
            }
            let c = [s.text, pal.call, pal.known, ACCENT, pal.key][i.color as usize];
            let g = p.layout_no_wrap(i.label.clone(), theme::mono(13.0), c);
            let w = g.size().x;
            p.galley(pos2(rr.left() + 8.0, rr.center().y - g.size().y * 0.5), g, c);
            let q = p.with_clip_rect(Rect::from_min_max(pos2(rr.left() + w + 18.0, rr.top()), pos2(rr.right() - 4.0, rr.bottom())));
            q.text(pos2((rr.left() + w + 20.0).max(rr.left() + 150.0), rr.center().y), Align2::LEFT_CENTER, &i.detail, egui::FontId::proportional(11.5), s.dim);
        }
        if !doc.is_empty() {
            let y = at.y + size.y;
            p.hline(r.left()..=r.right(), y, Stroke::new(1.0_f32, s.line));
            let mut job = LayoutJob::simple(doc, egui::FontId::proportional(12.0), s.text, size.x - 20.0);
            job.wrap.max_rows = 2;
            let g = p.layout_job(job);
            p.galley(pos2(r.left() + 10.0, y + 5.0), g, s.text);
        }
    }

    fn find_bar(&mut self, ui: &mut Ui, text: &mut String, select: &mut Option<(usize, usize)>, id: Id) {
        let Some(mut q) = self.sc.find.clone() else { return };
        let s = Shades::from(ui);
        let mut open = true;
        egui::Frame::new().fill(s.header).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                let r = ui.add(TextEdit::singleline(&mut q).hint_text("Find").desired_width(190.0));
                if std::mem::take(&mut self.sc.find_focus) {
                    r.request_focus();
                }
                let hits: Vec<usize> = if q.is_empty() { vec![] } else { text.match_indices(&q).map(|m| m.0).collect() };
                let edit = ui.make_persistent_id(("code", id.to_u64()));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let next = ui.button("Next").clicked() || enter;
                let st = TextEdit::load_state(ui.ctx(), edit).and_then(|s| s.cursor.char_range()).map_or(0, |c| c.as_sorted_char_range().end);
                if next || r.changed() {
                    let from = if r.changed() { 0 } else { st };
                    let at = |b: usize| text[..b].chars().count();
                    if let Some(h) = hits.iter().copied().find(|h| at(*h) >= from).or(hits.first().copied()) {
                        *select = Some((at(h), at(h) + q.chars().count()));
                    }
                }
                if enter {
                    r.request_focus();
                }
                ui.label(RichText::new(format!("{} found", hits.len())).color(s.dim));
                ui.add_space(12.0);
                ui.add(TextEdit::singleline(&mut self.sc.replace).hint_text("Replace with").desired_width(190.0));
                if ui.add_enabled(!hits.is_empty(), egui::Button::new("Replace all")).clicked() {
                    *text = text.replace(&q, &self.sc.replace);
                }
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    open = false;
                }
            });
        });
        self.sc.find = open.then_some(q);
        if !open {
            self.sc.want_focus = true;
        }
    }
}
/// Text for Enter: keeps the indentation, deepens it after block openers and closes the block.
/// The second value is how many bytes the cursor sits before the end of it.
fn new_line(before: &str, after: &str) -> (String, usize) {
    let line = before.rsplit('\n').next().unwrap_or("");
    let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let code = line.split("--").next().unwrap().trim_end();
    let toks: Vec<&str> = tokenize(code).iter().map(|t| &code[t.range.clone()]).collect();
    let last = toks.last().copied().unwrap_or("");
    let opens_fn = toks.iter().rposition(|t| *t == "function").is_some_and(|p| !toks[p..].contains(&"end") && last == ")");
    let opener = matches!(last, "then" | "do" | "else" | "repeat" | "{" | "(") || opens_fn;
    if !opener {
        return (format!("\n{ind}"), 0);
    }
    let mut add = format!("\n{ind}    ");
    // Close the block only when nothing below already does.
    let rest_empty = after.split('\n').next().unwrap_or("").trim().trim_matches(')').is_empty();
    let next = after.lines().skip(1).find(|l| !l.trim().is_empty()).unwrap_or("");
    let next_ind = next.len() - next.trim_start().len();
    let closed = next_ind > ind.len() || (next_ind == ind.len() && ["end", "}", "until", "else", ")"].iter().any(|e| next.trim_start().starts_with(e)));
    let back = if rest_empty && !closed && (matches!(last, "then" | "do") || opens_fn) {
        // `:Connect(function()` still needs its closing bracket.
        let depth = code.matches('(').count() as i32 - code.matches(')').count() as i32;
        let have = after.split('\n').next().unwrap_or("").matches(')').count() as i32;
        let tail = format!("\n{ind}end{}", ")".repeat((depth - have).max(0) as usize));
        add += &tail;
        tail.len()
    } else {
        0
    };
    (add, back)
}
fn line_span(t: &str, a: usize, b: usize) -> (usize, usize) {
    let s = t[..a].rfind('\n').map_or(0, |i| i + 1);
    let e = t[b..].find('\n').map_or(t.len(), |i| b + i);
    (s, e)
}
fn rewrite(t: &mut String, a: usize, b: usize, f: impl Fn(&str) -> String) -> (usize, usize) {
    let (s, e) = line_span(t, a, b);
    let new = t[s..e].split('\n').map(f).collect::<Vec<_>>().join("\n");
    t.replace_range(s..e, &new);
    let c = t[..s].chars().count();
    (c, c + new.chars().count())
}
fn indent(t: &mut String, a: usize, b: usize, more: bool) -> (usize, usize) {
    rewrite(t, a, b, |l| {
        if more {
            if l.is_empty() { String::new() } else { format!("    {l}") }
        } else {
            let n = l.chars().take(4).take_while(|c| *c == ' ').count();
            l.strip_prefix('\t').unwrap_or(&l[n..]).to_string()
        }
    })
}
fn comment(t: &mut String, a: usize, b: usize) -> (usize, usize) {
    let (s, e) = line_span(t, a, b);
    let all = t[s..e].split('\n').filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with("--"));
    rewrite(t, a, b, |l| {
        let n = l.len() - l.trim_start().len();
        if all {
            format!("{}{}", &l[..n], l[n..].strip_prefix("-- ").or(l[n..].strip_prefix("--")).unwrap_or(&l[n..]))
        } else if l.trim().is_empty() {
            l.to_string()
        } else {
            format!("{}-- {}", &l[..n], &l[n..])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chains() {
        assert_eq!(chain("x = script.Parent:FindFirstChild(\"A b\")"), ["script", "Parent", "FindFirstChild(\"A b\")"]);
        assert_eq!(chain("foo(a.b"), ["a", "b"]);
    }
    #[test]
    fn enter_closes_blocks() {
        assert_eq!(new_line("if x then", ""), ("\n    \nend".into(), 4));
        let (t, b) = new_line("part.Touched:Connect(function(hit)", "");
        assert_eq!((t.as_str(), b), ("\n    \nend)", 5));
        assert_eq!(new_line("  foo()", "").0, "\n  ");
        assert_eq!(new_line("if x then", "\n    y()\nend"), ("\n    ".into(), 0));
    }
    #[test]
    fn comments_toggle() {
        let mut t = "a\n  b".to_string();
        let n = t.len();
        comment(&mut t, 0, n);
        assert_eq!(t, "-- a\n  -- b");
        let n = t.len();
        comment(&mut t, 0, n);
        assert_eq!(t, "a\n  b");
    }
}
