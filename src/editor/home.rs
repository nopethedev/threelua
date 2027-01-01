//! The start screen: new projects from a template, recent projects and samples.
use super::prefs::{preview_file, Prefs};
use super::theme::{self, Shades};
use super::*;
use crate::template::Template;
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, Ui};
use std::path::Path;

pub struct Home {
    pick: Template,
    /// None until the user types a name; then theirs is kept when the template changes.
    name: Option<String>,
    place: String,
    pub error: Option<String>,
    logo: Option<TextureHandle>,
    cards: Vec<TextureHandle>,
    /// Name, folder, when it was last saved, picture.
    recent: Option<Vec<Entry>>,
    settings: bool,
    pub chosen: Option<PathBuf>,
}
struct Entry {
    path: PathBuf,
    name: String,
    when: String,
    picture: Option<TextureHandle>,
}
fn default_place() -> PathBuf {
    let h = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let docs = h.join("Documents");
    if docs.is_dir() { docs } else { h }.join("ThreeLua")
}
impl Home {
    pub fn new(prefs: &Prefs) -> Home {
        let place = prefs.place.clone().unwrap_or_else(default_place);
        Home { pick: Template::Player, name: None, place: place.to_string_lossy().into(), error: None, logo: None, cards: vec![], recent: None, settings: false, chosen: None }
    }
    /// Reads the recent projects again the next time the screen is shown.
    pub fn refresh(&mut self) {
        self.recent = None;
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
fn ago(t: std::time::SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    let f = |n: u64, u: &str| format!("{n} {u}{} ago", if n == 1 { "" } else { "s" });
    match s {
        0..=59 => "Just now".into(),
        60..=3599 => f(s / 60, "minute"),
        3600..=86_399 => f(s / 3600, "hour"),
        86_400..=2_591_999 => f(s / 86_400, "day"),
        _ => f(s / 2_592_000, "month"),
    }
}
fn load(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let i = image::load_from_memory(bytes).ok()?.to_rgba8();
    let c = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
    Some(ctx.load_texture(name, c, egui::TextureOptions::LINEAR))
}
fn entry(ctx: &egui::Context, p: &Path) -> Entry {
    let j: serde_json::Value = std::fs::read(p.join("project.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let folder = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let when = std::fs::metadata(p.join("project.json")).and_then(|m| m.modified()).map(ago).unwrap_or_default();
    let picture = preview_file(p).and_then(|f| std::fs::read(f).ok()).and_then(|b| load(ctx, "preview", &b));
    Entry { path: p.into(), name: j["name"].as_str().map_or(folder, String::from), when, picture }
}
/// Draws a picture that fills `r`, cropping what does not fit.
fn cover(ui: &Ui, r: Rect, t: &TextureHandle, round: egui::CornerRadius) {
    let s = t.size_vec2();
    let k = (r.width() / s.x).max(r.height() / s.y);
    let used = r.size() / (s * k);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), used);
    let m = egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(t.id(), uv);
    ui.painter().add(m);
}
fn clipped(ui: &Ui, at: Pos2, a: Align2, t: &str, f: FontId, c: Color32, w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(t.into(), f, c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w);
    let g = ui.painter().layout_job(job);
    let r = a.anchor_size(at, g.size());
    ui.painter().galley(r.min, g, c);
}

impl Home {
    pub fn ui(&mut self, ctx: &egui::Context, prefs: &mut Prefs) {
        let s = Shades::of(!prefs.light);
        if self.cards.is_empty() {
            let p: [&[u8]; 4] = [
                include_bytes!("../../assets/templates/blank.png"),
                include_bytes!("../../assets/templates/base.png"),
                include_bytes!("../../assets/templates/player.png"),
                include_bytes!("../../assets/templates/demo.png"),
            ];
            self.cards = p.iter().filter_map(|b| load(ctx, "template", b)).collect();
        }
        if self.recent.is_none() {
            self.recent = Some(prefs.recent.iter().map(|p| entry(ctx, p)).collect());
        }
        let side = egui::Frame::new().fill(s.header).inner_margin(egui::Margin::symmetric(16, 18));
        egui::SidePanel::left("home side").exact_width(316.0).resizable(false).show_separator_line(false).frame(side).show(ctx, |ui| self.side(ui, prefs, &s));
        let main = egui::Frame::new().fill(s.panel).inner_margin(egui::Margin::symmetric(30, 26));
        egui::CentralPanel::default().frame(main).show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.create(ui, prefs, &s));
        });
        let mut open = self.settings;
        egui::Window::new("Editor settings").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| prefs::prefs_ui(ui, prefs));
        self.settings = open;
    }
    fn side(&mut self, ui: &mut Ui, prefs: &mut Prefs, s: &Shades) {
        ui.horizontal(|ui| {
            let logo = self.logo.get_or_insert_with(|| {
                let i = image::imageops::resize(&crate::art::builtin("icon").unwrap(), 96, 96, image::imageops::FilterType::Lanczos3);
                ui.ctx().load_texture("home logo", egui::ColorImage::from_rgba_unmultiplied([96, 96], &i), egui::TextureOptions::LINEAR)
            });
            ui.add(egui::Image::new((logo.id(), vec2(44.0, 44.0))));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new("ThreeLua").font(theme::bold(20.0)));
                ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(s.dim).size(12.0));
            });
        });
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Your projects").font(theme::bold(14.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Open folder").on_hover_text("Open a project that is not in the list").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        if d.join("project.json").is_file() {
                            self.chosen = Some(d);
                        } else {
                            self.error = Some("That folder has no project.json, so it is not a ThreeLua project.".into());
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);
        let foot = 34.0;
        let list = self.recent.take().unwrap_or_default();
        let mut forget = None;
        ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - foot).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if list.is_empty() {
                ui.label(RichText::new("Projects you open show up here.").color(s.dim));
            }
            for e in &list {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
                let hot = resp.hovered() || resp.contains_pointer();
                if hot {
                    ui.painter().rect_filled(r, 6.0, ui.visuals().widgets.hovered.bg_fill);
                }
                let pic = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(70.0, 44.0));
                match &e.picture {
                    Some(t) => cover(ui, pic, t, 4.into()),
                    None => {
                        ui.painter().rect_filled(pic, 4.0, s.panel);
                        let first = e.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                        ui.painter().text(pic.center(), Align2::CENTER_CENTER, first, theme::bold(18.0), s.dim);
                    }
                }
                let (x, w) = (pic.right() + 10.0, r.right() - pic.right() - if hot { 34.0 } else { 16.0 });
                clipped(ui, pos2(x, r.top() + 10.0), Align2::LEFT_TOP, &e.name, theme::bold(13.5), s.text, w);
                clipped(ui, pos2(x, r.top() + 30.0), Align2::LEFT_TOP, &e.when, FontId::proportional(11.5), s.dim, w);
                if hot {
                    let c = Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(20.0, 20.0));
                    let b = ui.interact(c, ui.id().with(&e.path), Sense::click()).on_hover_text("Remove from this list. The files stay.");
                    theme::glyph(ui.painter(), c.shrink(4.0), theme::Glyph::Close, if b.hovered() { s.text } else { s.dim });
                    if b.clicked() {
                        forget = Some(e.path.clone());
                        continue;
                    }
                }
                if resp.on_hover_text(e.path.to_string_lossy()).clicked() {
                    self.chosen = Some(e.path.clone());
                }
            }
            let shipped = samples();
            if !shipped.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("Samples").color(s.dim));
                for p in shipped {
                    let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    if ui.add(egui::Button::new(n).frame(false)).on_hover_text("Opens the sample itself. The Demo template makes a copy instead.").clicked() {
                        self.chosen = Some(p);
                    }
                }
            }
        });
        self.recent = Some(list);
        if let Some(f) = forget {
            prefs.recent.retain(|r| *r != f);
            self.recent = None;
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if ui.button("Editor settings").clicked() {
                self.settings = !self.settings;
            }
        });
    }
    /// The template's own name, made free in the chosen folder.
    fn suggested(&self) -> String {
        let base = self.pick.name();
        let place = Path::new(&self.place);
        let free = |n: &String| !place.join(n).exists();
        std::iter::once(base.to_string()).chain((2..).map(|i| format!("{base} {i}"))).find(free).unwrap()
    }
    fn create(&mut self, ui: &mut Ui, prefs: &mut Prefs, s: &Shades) {
        let width = ui.available_width().min(1040.0);
        ui.set_max_width(width);
        ui.label(RichText::new("New project").font(theme::bold(22.0)));
        ui.add_space(14.0);
        let gap = 14.0;
        let cols = if width > 760.0 { 4 } else { 2 };
        let w = (width - gap * (cols - 1) as f32) / cols as f32;
        let (pic_h, h) = (w * 0.62, w * 0.62 + 88.0);
        let mut go = false;
        for row in Template::ALL.chunks(cols) {
            let (area, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            for (k, t) in row.iter().enumerate() {
                let r = Rect::from_min_size(area.min + vec2(k as f32 * (w + gap), 0.0), vec2(w, h));
                let resp = ui.interact(r, ui.id().with(t.title()), Sense::click());
                let on = self.pick == *t;
                ui.painter().rect_filled(r, 8.0, if resp.hovered() { ui.visuals().widgets.hovered.bg_fill } else { s.header });
                let pic = Rect::from_min_size(r.min, vec2(w, pic_h));
                if let Some(c) = self.cards.get(*t as usize) {
                    cover(ui, pic, c, egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 });
                }
                let line = if on { Stroke::new(2.0_f32, theme::ACCENT) } else { Stroke::new(1.0_f32, s.line) };
                ui.painter().rect_stroke(r, 8.0, line, StrokeKind::Inside);
                ui.painter().text(pos2(r.left() + 12.0, pic.bottom() + 10.0), Align2::LEFT_TOP, t.title(), theme::bold(14.5), s.text);
                let g = ui.painter().layout(t.about().into(), FontId::proportional(12.0), s.dim, w - 24.0);
                ui.painter().with_clip_rect(r.shrink(4.0)).galley(pos2(r.left() + 12.0, pic.bottom() + 31.0), g, s.dim);
                if resp.clicked() {
                    self.pick = *t;
                    self.error = None;
                }
                go |= resp.double_clicked();
            }
            ui.add_space(gap);
        }
        ui.add_space(10.0);
        let hint = self.suggested();
        egui::Grid::new("new project").num_columns(2).min_row_height(30.0).spacing(vec2(14.0, 8.0)).show(ui, |ui| {
            ui.label("Name");
            let mut n = self.name.clone().unwrap_or(hint.clone());
            if ui.add(TextEdit::singleline(&mut n).desired_width(320.0).margin(vec2(8.0, 6.0))).changed() {
                self.name = Some(n);
            }
            ui.end_row();
            ui.label("Folder");
            ui.horizontal_centered(|ui| {
                ui.add(TextEdit::singleline(&mut self.place).desired_width(320.0).margin(vec2(8.0, 6.0)));
                if ui.button("Browse").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.place = d.to_string_lossy().into();
                    }
                }
            });
            ui.end_row();
        });
        ui.add_space(14.0);
        let t = RichText::new("Create project").font(theme::bold(13.5)).color(Color32::from_rgb(40, 30, 10));
        go |= ui.add_sized(vec2(150.0, 34.0), egui::Button::new(t).fill(theme::ACCENT)).clicked();
        if let Some(e) = &self.error {
            ui.add_space(8.0);
            ui.label(RichText::new(e).color(theme::RED));
        }
        if go {
            let name = self.name.clone().unwrap_or(hint);
            let place = PathBuf::from(self.place.trim());
            match crate::template::create(&place, name.trim(), self.pick) {
                Ok(p) => {
                    prefs.place = Some(place);
                    self.name = None;
                    self.error = None;
                    self.chosen = Some(p);
                }
                Err(e) => self.error = Some(format!("{e:#}")),
            }
        }
    }
}
