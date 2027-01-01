//! Output, the command bar and the asset list.
use super::theme::{self, Shades, ACCENT, RED};
use super::*;
use egui::{pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Sense, TextEdit, Ui};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Tab {
    #[default]
    Output,
    Assets,
    Animation,
}
#[derive(Default)]
pub struct State {
    pub tab: Tab,
    filter: String,
    hide_info: bool,
    cmd: String,
    history: Vec<String>,
    at: usize,
    /// Lua line to run in the game.
    pub run: Option<String>,
    pub assets_changed: bool,
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
}
pub const KINDS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tga", "glb", "gltf", "obj", "ogg", "wav", "mp3"];

impl Editor {
    pub(super) fn bottom(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let s = Shades::from(ui);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, s.header);
        let mut h = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 1.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        for (k, n) in [(Tab::Output, "Output"), (Tab::Assets, "Assets"), (Tab::Animation, "Animation")] {
            let on = self.bot.tab == k;
            let t = RichText::new(n).font(if on { theme::bold(12.5) } else { egui::FontId::proportional(12.5) }).color(if on { s.text } else { s.dim });
            if h.add(egui::Button::new(t).frame(false)).clicked() {
                self.bot.tab = k;
            }
            h.add_space(6.0);
        }
        h.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if self.bot.tab == Tab::Animation {
                if ui.small_button("New animation").on_hover_text("For the selected object, or the scene when nothing is selected").clicked() {
                    self.new_animation();
                }
            } else if self.bot.tab == Tab::Assets {
                if ui.small_button("Import files").clicked() {
                    if let Some(f) = rfd::FileDialog::new().add_filter("Images, models and sounds", KINDS).pick_files() {
                        self.import(&f);
                    }
                }
                if ui.small_button("Open folder").clicked() {
                    open_path(&self.folder.join("assets"));
                }
                if ui.small_button("Reload").on_hover_text("Read changed files again").clicked() {
                    self.assets_dirty();
                }
            } else {
                if ui.small_button("Clear").clicked() {
                    self.log.clear();
                }
                if ui.small_button("Copy").clicked() {
                    self.dlg.copy_text = Some(self.log.iter().map(crate::play::format_log).collect::<Vec<_>>().join("\n"));
                }
                ui.checkbox(&mut self.bot.hide_info, "Problems only");
                ui.add(TextEdit::singleline(&mut self.bot.filter).hint_text("Filter").desired_width(130.0));
            }
        });
        match self.bot.tab {
            Tab::Output => self.output(ui),
            Tab::Assets => self.assets(ui),
            Tab::Animation => self.timeline(ui),
        }
    }
    pub fn assets_dirty(&mut self) {
        self.bot.assets_changed = true;
        self.bot.thumbs.clear();
        self.forget_meshes();
    }

    fn output(&mut self, ui: &mut Ui) {
        let s = Shades::from(ui);
        let bar = 30.0;
        let all = ui.available_rect_before_wrap();
        let list = Rect::from_min_max(all.min, pos2(all.right(), all.bottom() - bar));
        let q = self.bot.filter.to_lowercase();
        let rows: Vec<usize> = (0..self.log.len())
            .filter(|i| {
                let l = &self.log[*i];
                (!self.bot.hide_info || l.level != Level::Info) && (q.is_empty() || l.text.to_lowercase().contains(&q))
            })
            .collect();
        let mut go = None;
        let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(list));
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).id_salt("output").show_rows(&mut ui2, 19.0, rows.len(), |ui, range| {
            for k in range {
                let l = &self.log[rows[k]];
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 0.0, ui.visuals().faint_bg_color);
                }
                let c = match l.level {
                    Level::Info => s.text,
                    Level::Warn => ui.visuals().warn_fg_color,
                    Level::Error => RED,
                };
                if l.level != Level::Info {
                    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, c);
                }
                let mut x = r.right() - 10.0;
                if let Some((p, n)) = &l.script {
                    let g = ui.painter().text(pos2(x, r.center().y), Align2::RIGHT_CENTER, if *n > 0 { format!("{p}:{n}") } else { p.clone() }, egui::FontId::proportional(11.5), if resp.hovered() { ACCENT } else { s.dim });
                    x = g.left() - 12.0;
                    if resp.clicked() {
                        go = Some((p.clone(), *n));
                    }
                }
                let clip = ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(x, r.bottom())).intersect(ui.clip_rect()));
                clip.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, l.text.replace('\n', "  "), theme::mono(12.5), c);
                let tip = l.text.clone();
                if tip.len() > 90 {
                    resp.on_hover_text(tip);
                }
            }
        });
        if let Some((p, n)) = go {
            if let Some(id) = self.by_path(&p) {
                self.open_script(id, Some(n));
            }
        }
        // Command bar.
        let r = Rect::from_min_max(pos2(all.left(), all.bottom() - bar), all.max);
        ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0_f32, s.line));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let hint = if self.playing() { "Run Lua in the game, for example  Scenes.Scene1.Object1.Transparency = 1" } else { "Press Play to run Lua here while the game is running" };
        let e = c.add_enabled(self.playing(), TextEdit::singleline(&mut self.bot.cmd).font(theme::mono(12.5)).hint_text(hint).desired_width(f32::INFINITY));
        if e.has_focus() {
            let (up, down) = c.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
            if up && self.bot.at > 0 {
                self.bot.at -= 1;
                self.bot.cmd = self.bot.history[self.bot.at].clone();
            }
            if down && self.bot.at < self.bot.history.len() {
                self.bot.at += 1;
                self.bot.cmd = self.bot.history.get(self.bot.at).cloned().unwrap_or_default();
            }
        }
        if e.lost_focus() && c.input(|i| i.key_pressed(Key::Enter)) && !self.bot.cmd.trim().is_empty() {
            let t = std::mem::take(&mut self.bot.cmd);
            self.log.push(LogLine { level: Level::Info, text: format!("> {t}"), script: None });
            self.bot.history.push(t.clone());
            self.bot.at = self.bot.history.len();
            self.bot.run = Some(t);
            e.request_focus();
        }
        // The children above do not claim space, and the panel would shrink around them.
        ui.allocate_rect(all, Sense::hover());
    }

    /// Copies files into the project's assets folder and returns their project paths.
    pub fn import(&mut self, files: &[PathBuf]) -> Vec<String> {
        let dir = self.folder.join("assets");
        let mut out = vec![];
        for f in files {
            let Some(n) = f.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
            if !super::props::has_ext(&n, KINDS) && !n.ends_with(".bin") {
                self.say(Level::Warn, format!("{n}: this kind of file is not supported"));
                continue;
            }
            let to = dir.join(&n);
            let same = std::fs::canonicalize(f).ok().zip(std::fs::canonicalize(&to).ok()).is_some_and(|(a, b)| a == b);
            let r = std::fs::create_dir_all(&dir).and_then(|_| if same { Ok(0) } else { std::fs::copy(f, &to) });
            match r {
                Ok(_) => out.push(format!("assets/{n}")),
                Err(e) => self.say(Level::Error, format!("{n}: {e}")),
            }
        }
        if !out.is_empty() {
            self.bot.tab = Tab::Assets;
            self.assets_dirty();
            let t = format!("Imported {} file{}", out.len(), if out.len() == 1 { "" } else { "s" });
            self.toast(t);
        }
        out
    }
    fn thumb(&mut self, ctx: &egui::Context, a: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.bot.thumbs.get(a) {
            return t.clone();
        }
        let img = match a.strip_prefix("threelua://") {
            Some(n) => crate::art::builtin(n),
            None => self.project.files.read(a).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.thumbnail(128, 128).to_rgba8()),
        };
        let t = img.map(|i| {
            let i = image::imageops::thumbnail(&i, 96.min(i.width()), 96.min(i.height()).max(1));
            let c = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
            ctx.load_texture(a, c, egui::TextureOptions::LINEAR)
        });
        self.bot.thumbs.insert(a.into(), t.clone());
        t
    }
    fn assets(&mut self, ui: &mut Ui) {
        let s = Shades::from(ui);
        let mut list = self.asset_list();
        let mine = list.len();
        list.extend(crate::art::BUILTIN.iter().map(|b| format!("threelua://{b}")));
        let mut del = None;
        ScrollArea::vertical().auto_shrink(false).id_salt("assets").show(ui, |ui| {
            ui.add_space(8.0);
            if mine == 0 {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Drop images, models (.glb, .gltf, .obj) or sounds onto this window to import them.").color(s.dim));
                });
                ui.add_space(6.0);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add_space(8.0);
                for a in &list {
                    let (r, resp) = ui.allocate_exact_size(vec2(92.0, 96.0), Sense::click_and_drag());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 5.0, ui.visuals().widgets.hovered.bg_fill);
                    }
                    let b = Rect::from_center_size(pos2(r.center().x, r.top() + 37.0), vec2(64.0, 62.0));
                    let image = a.starts_with("threelua://") || super::props::has_ext(a, &KINDS[..6]);
                    let th = if image { self.thumb(ui.ctx(), a) } else { None };
                    if let Some(t) = th {
                        let z = t.size_vec2();
                        let k = (b.width() / z.x).min(b.height() / z.y);
                        ui.painter().image(t.id(), Rect::from_center_size(b.center(), z * k), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        ui.painter().rect_filled(b.shrink(4.0), 4.0, s.field);
                        let c = if super::props::has_ext(a, &["glb", "gltf", "obj"]) { "MeshPart" } else { "Sound" };
                        theme::class_icon(ui.painter(), Rect::from_center_size(b.center(), vec2(26.0, 26.0)), class(c).unwrap(), &s);
                    }
                    let name = a.trim_start_matches("threelua://").rsplit('/').next().unwrap();
                    let short: String = if name.chars().count() > 14 { name.chars().take(12).chain("..".chars()).collect() } else { name.into() };
                    ui.painter().text(pos2(r.center().x, r.bottom() - 13.0), Align2::CENTER_CENTER, short, egui::FontId::proportional(11.5), s.text);
                    resp.dnd_set_drag_payload(DragAsset(a.clone()));
                    if resp.dragged() {
                        if let Some(m) = ui.ctx().pointer_latest_pos() {
                            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("dragged")));
                            let g = p.layout_no_wrap(name.to_string(), egui::FontId::proportional(12.5), s.text);
                            let bg = Rect::from_min_size(m + vec2(14.0, 4.0), g.size() + vec2(14.0, 8.0));
                            p.rect_filled(bg, 4.0, s.header);
                            p.galley(bg.min + vec2(7.0, 4.0), g, s.text);
                        }
                    }
                    if resp.double_clicked() {
                        let onto = self.sel.last().copied();
                        self.drop_asset(a, onto, None);
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Add to scene").clicked() {
                            let onto = self.sel.last().copied();
                            self.drop_asset(a, onto, None);
                            ui.close();
                        }
                        if ui.button("Copy path").clicked() {
                            self.dlg.copy_text = Some(a.clone());
                            ui.close();
                        }
                        if a.starts_with("assets/") && ui.button("Delete file").clicked() {
                            del = Some(a.clone());
                            ui.close();
                        }
                    });
                    resp.on_hover_text(format!("{a}\nDrag onto a part or into the scene"));
                }
            });
        });
        if let Some(d) = del {
            self.dlg.delete_file = Some(d);
        }
    }
}
pub fn open_path(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
    let c = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(c).arg(p).spawn();
}
