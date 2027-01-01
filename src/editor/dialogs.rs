//! Menus, the toolbar, the status bar and every dialog.
use super::theme::{self, glyph_button, Glyph, Shades, GREEN, RED};
use super::*;
use crate::project::Bundle;
use egui::{vec2, Button, ComboBox, DragValue, RichText, Sense, TextEdit, Ui};

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    /// True starts from the start scene instead of the open one.
    Start(bool),
    Stop,
    Save,
    Undo,
    Redo,
}
#[derive(Clone, PartialEq)]
pub enum After {
    Quit,
    Home,
}
#[derive(Default)]
pub struct State {
    pub deferred: Option<Act>,
    pub copy_text: Option<String>,
    pub delete_file: Option<String>,
    settings: bool,
    section: usize,
    prefs: bool,
    pub mcp: bool,
    publish: Option<Publish>,
    keys: bool,
    about: bool,
    /// Waiting for an answer about unsaved changes.
    pub leaving: Option<After>,
    logo: Option<egui::TextureHandle>,
}
struct Publish {
    out: String,
    windows: bool,
    linux: bool,
    how: Bundle,
    result: Vec<(bool, String)>,
}
/// The program a published game is built on, if this installation has it.
pub fn runtime(windows: bool) -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    if windows == cfg!(windows) && (windows || cfg!(target_os = "linux")) {
        return Some(me);
    }
    let n = if windows { "ThreeLua.exe" } else { "threelua-linux" };
    let d = me.parent()?;
    [d.join("runtimes").join(n), d.join(n)].into_iter().find(|p| p.is_file())
}
pub fn file_name(game: &str) -> String {
    let n: String = game.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect();
    let n = n.trim();
    if n.is_empty() { "Game".into() } else { n.into() }
}
/// Where the executable of a game goes inside the publish folder. A game with separate files
/// gets its own folder, so the whole of it can be zipped or moved.
pub fn game_path(out: &std::path::Path, name: &str, windows: bool, how: Bundle) -> PathBuf {
    let exe = if windows { format!("{name}.exe") } else { name.to_string() };
    match how {
        Bundle::OneFile => out.join(exe),
        Bundle::Separate => out.join(format!("{name} {}", if windows { "Windows" } else { "Linux" })).join(exe),
    }
}

/// How to set up an AI program, with texts to copy.
fn connect_ui(ui: &mut Ui, prefs: &mut super::prefs::Prefs) {
    ui.set_width(500.0);
    ui.label("AI programs that support MCP can build and script in this editor. You see every change as it happens, and Ctrl+Z takes it back.");
    ui.add_space(6.0);
    ui.checkbox(&mut prefs.mcp, "Allow MCP connections");
    ui.add_space(8.0);
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or("threelua".into());
    let config = serde_json::json!({ "mcpServers": { "threelua": { "command": exe, "args": ["mcp"] } } });
    let texts = [
        ("Claude Code: run this once in a terminal", format!("claude mcp add threelua -- \"{exe}\" mcp")),
        ("Other programs: add this to their MCP settings", serde_json::to_string_pretty(&config).unwrap_or_default()),
    ];
    for (title, mut text) in texts {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).strong());
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(text.clone());
            }
        });
        ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_rows(1).desired_width(f32::INFINITY));
        ui.add_space(8.0);
    }
    ui.label("It works on the project that is open here. Put a project folder after mcp to always use that one, even while ThreeLua is closed.");
}
impl Editor {
    pub(super) fn leave(&mut self, a: After) {
        if self.dirty {
            self.dlg.leaving = Some(a);
        } else {
            self.go(a);
        }
    }
    fn go(&mut self, a: After) {
        match a {
            After::Quit => self.quit = true,
            After::Home => self.open_other = Some(PathBuf::new()),
        }
    }
    pub(super) fn top(&mut self, ctx: &egui::Context) {
        let s = Shades::of(!self.prefs.light);
        egui::TopBottomPanel::top("menu").exact_height(28.0).frame(egui::Frame::new().fill(s.panel).inner_margin(egui::Margin::symmetric(8, 2))).show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let logo = self.dlg.logo.get_or_insert_with(|| {
                    let i = image::imageops::resize(&crate::art::builtin("icon").unwrap(), 40, 40, image::imageops::FilterType::Lanczos3);
                    ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied([40, 40], &i), egui::TextureOptions::LINEAR)
                });
                ui.add(egui::Image::new((logo.id(), vec2(19.0, 19.0))));
                ui.add_space(4.0);
                self.menus(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let star = if self.dirty { " (unsaved)" } else { "" };
                    ui.label(RichText::new(format!("{}{star}", self.project.settings.name)).color(s.dim));
                });
            });
        });
        egui::TopBottomPanel::top("tools").exact_height(38.0).frame(egui::Frame::new().fill(s.header).inner_margin(egui::Margin::symmetric(8, 5))).show(ctx, |ui| self.toolbar(ui));
    }
    fn menus(&mut self, ui: &mut Ui) {
        let item = |ui: &mut Ui, t: &str, key: &str, on: bool| {
            let r = ui.add_enabled(on, Button::new(t).shortcut_text(key)).clicked();
            if r {
                ui.close();
            }
            r
        };
        let edit = !self.playing();
        ui.menu_button("File", |ui| {
            ui.set_min_width(200.0);
            if item(ui, "New or open project", "", true) {
                self.leave(After::Home);
            }
            if item(ui, "Save", "Ctrl+S", true) {
                self.dlg.deferred = Some(Act::Save);
            }
            ui.separator();
            if item(ui, "Import files", "", true) {
                if let Some(f) = rfd::FileDialog::new().add_filter("Images, models and sounds", super::bottom::KINDS).pick_files() {
                    self.import(&f);
                }
            }
            if item(ui, "Show project folder", "", true) {
                super::bottom::open_path(&self.folder.clone());
            }
            ui.separator();
            if item(ui, "Project settings", "", edit) {
                self.dlg.settings = true;
            }
            if item(ui, "Editor settings", "", true) {
                self.dlg.prefs = true;
            }
            if item(ui, "Publish", "", edit) {
                self.open_publish();
            }
            ui.separator();
            if item(ui, "Quit", "", true) {
                self.leave(After::Quit);
            }
        });
        ui.menu_button("Edit", |ui| {
            ui.set_min_width(200.0);
            if item(ui, "Undo", "Ctrl+Z", edit && !self.undo.is_empty()) {
                self.dlg.deferred = Some(Act::Undo);
            }
            if item(ui, "Redo", "Ctrl+Y", edit && !self.redo.is_empty()) {
                self.dlg.deferred = Some(Act::Redo);
            }
            ui.separator();
            let has = !self.roots().is_empty();
            if item(ui, "Copy", "Ctrl+C", has) {
                self.copy();
            }
            if item(ui, "Paste", "Ctrl+V", !self.clip.is_empty()) {
                self.paste(None);
            }
            if item(ui, "Duplicate", "Ctrl+D", has) {
                self.duplicate();
            }
            if item(ui, "Delete", "Del", has) {
                self.delete();
            }
            ui.separator();
            if item(ui, "Group", "Ctrl+G", has) {
                self.group();
            }
            if item(ui, "Ungroup", "Ctrl+Shift+G", has) {
                self.ungroup();
            }
        });
        ui.menu_button("View", |ui| {
            ui.set_min_width(200.0);
            ui.checkbox(&mut self.show_ui, "Interface");
            ui.checkbox(&mut self.show_grid, "Ground grid");
            if item(ui, "Frame selection", "F", !self.sel.is_empty()) {
                self.frame_selection();
            }
            ui.separator();
            ui.label(RichText::new("Preview shape").color(Shades::from(ui).dim));
            for (k, d) in viewport::DEVICES.iter().enumerate() {
                ui.radio_value(&mut self.vp.device, k, d.0);
            }
            ui.separator();
            ui.checkbox(&mut self.prefs.light, "Light theme");
            if item(ui, "Editor settings", "", true) {
                self.dlg.prefs = true;
            }
        });
        ui.menu_button("Help", |ui| {
            ui.set_min_width(200.0);
            if item(ui, "Controls", "", true) {
                self.dlg.keys = true;
            }
            if item(ui, "Connect an AI", "", true) {
                self.dlg.mcp = true;
            }
            if item(ui, "About ThreeLua", "", true) {
                self.dlg.about = true;
            }
        });
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let edit = !self.playing();
            ui.add_enabled_ui(edit, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if glyph_button(ui, Glyph::Save, false, None, "Save (Ctrl+S)").clicked() {
                        self.dlg.deferred = Some(Act::Save);
                    }
                    ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                        if glyph_button(ui, Glyph::Undo, false, None, "Undo (Ctrl+Z)").clicked() {
                            self.dlg.deferred = Some(Act::Undo);
                        }
                    });
                    ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                        if glyph_button(ui, Glyph::Redo, false, None, "Redo (Ctrl+Y)").clicked() {
                            self.dlg.deferred = Some(Act::Redo);
                        }
                    });
                    gap(ui);
                    for (g, t, tip) in [
                        (Glyph::Select, Tool::Select, "Select (1)"),
                        (Glyph::Move, Tool::Move, "Move (2)"),
                        (Glyph::Rotate, Tool::Rotate, "Rotate (3)"),
                        (Glyph::Scale, Tool::Scale, "Scale (4). Ctrl resizes both sides, Shift keeps proportions"),
                    ] {
                        if glyph_button(ui, g, self.tool == t, None, tip).clicked() {
                            self.tool = t;
                        }
                    }
                    gap(ui);
                    if glyph_button(ui, Glyph::Magnet, self.snap, None, "Snap to grid. Hold Alt to ignore it").clicked() {
                        self.snap = !self.snap;
                    }
                    ui.add_enabled_ui(self.snap, |ui| {
                        ui.add_sized(vec2(58.0, 22.0), DragValue::new(&mut self.snap_move).range(0.05..=64.0).speed(0.05).max_decimals(2).suffix(" st")).on_hover_text("Move and scale step, in studs");
                        ui.add_space(2.0);
                        ui.add_sized(vec2(58.0, 22.0), DragValue::new(&mut self.snap_turn).range(1.0..=90.0).speed(0.5).max_decimals(1).suffix(" deg")).on_hover_text("Rotation step");
                    });
                    ui.add_space(4.0);
                    let t = if self.local_axes { "Local" } else { "World" };
                    if ui.add_sized(vec2(52.0, 22.0), Button::new(t)).on_hover_text("Axes of the move and rotate handles").clicked() {
                        self.local_axes = !self.local_axes;
                    }
                });
            });
            // The play controls stay in the middle of the window.
            let w = 250.0;
            let mid = egui::Rect::from_center_size(full.center(), vec2(w, 28.0));
            if mid.left() > ui.cursor().left() {
                ui.add_space(mid.left() - ui.cursor().left());
            } else {
                gap(ui);
            }
            self.play_controls(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if edit && ui.add_sized(vec2(72.0, 24.0), Button::new("Publish")).on_hover_text("Make an .exe of the game").clicked() {
                    self.open_publish();
                }
                gap(ui);
                if glyph_button(ui, Glyph::Ui, self.show_ui, None, "Show interface").clicked() {
                    self.show_ui = !self.show_ui;
                }
                if glyph_button(ui, Glyph::Grid, self.show_grid, None, "Show ground grid").clicked() {
                    self.show_grid = !self.show_grid;
                }
                let t = if self.vp.ui_offset { "UI: Offset" } else { "UI: Scale" };
                if ui.add_sized(vec2(76.0, 22.0), Button::new(t)).on_hover_text("What dragging interface changes. Scale adapts to every screen size, Offset is fixed pixels.").clicked() {
                    self.vp.ui_offset = !self.vp.ui_offset;
                }
            });
        });
    }
    fn play_controls(&mut self, ui: &mut Ui) {
        let wide = |ui: &mut Ui, g: Glyph, t: &str, c: egui::Color32, tip: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(84.0, 26.0), Sense::click());
            let v = ui.visuals();
            ui.painter().rect_filled(r, 5.0, if resp.hovered() { v.widgets.active.bg_fill } else { v.widgets.hovered.bg_fill });
            theme::glyph(ui.painter(), egui::Rect::from_center_size(r.left_center() + vec2(18.0, 0.0), vec2(14.0, 14.0)), g, c);
            ui.painter().text(r.left_center() + vec2(33.0, 0.0), egui::Align2::LEFT_CENTER, t, theme::bold(13.0), Shades::from(ui).text);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t));
            resp.on_hover_text(tip)
        };
        ui.spacing_mut().item_spacing.x = 5.0;
        if let Some(p) = &mut self.play {
            if wide(ui, Glyph::Stop, "Stop", RED, "Stop and go back to editing (F5)").clicked() {
                self.dlg.deferred = Some(Act::Stop);
            }
            let (g, t) = if p.paused { (Glyph::Play, "Resume") } else { (Glyph::Pause, "Pause") };
            if wide(ui, g, t, Shades::from(ui).text, "Pause or resume (F6)").clicked() {
                p.paused = !p.paused;
                p.focused = !p.paused;
            }
        } else {
            if wide(ui, Glyph::Play, "Play", GREEN, "Test the open scene (F5)").clicked() {
                self.dlg.deferred = Some(Act::Start(false));
            }
            if ui.add_sized(vec2(112.0, 26.0), Button::new("Play from start")).on_hover_text("Test from the start scene, like a player would see it").clicked() {
                self.dlg.deferred = Some(Act::Start(true));
            }
        }
    }
    pub(super) fn status_bar(&mut self, ctx: &egui::Context) {
        let s = Shades::of(!self.prefs.light);
        egui::TopBottomPanel::bottom("status").exact_height(23.0).frame(egui::Frame::new().fill(s.header).inner_margin(egui::Margin::symmetric(10, 2))).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let small = |t: String| RichText::new(t).size(11.5).color(s.dim);
                if let Some((t, until)) = self.status.clone() {
                    if self.now < until {
                        ui.label(RichText::new(t).size(11.5).color(s.text));
                        ctx.request_repaint_after(std::time::Duration::from_millis(300));
                    } else {
                        self.status = None;
                    }
                } else if let Some(p) = &self.play {
                    let t = if p.paused { "Paused" } else if p.focused { "The game has the keyboard and mouse. F8 frees them, F5 stops." } else { "Click the game to control it" };
                    ui.label(small(t.into()));
                } else if self.tab == Tab::Scene {
                    ui.label(small("Hold the right mouse button and use WASD, Q and E to fly. F frames the selection.".into()));
                } else {
                    ui.label(small("Ctrl+F finds, Ctrl+/ comments, Tab accepts a suggestion".into()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let e = self.log.iter().filter(|l| l.level == Level::Error).count();
                    let n = if self.playing() { self.cur.count() } else { self.design().count() };
                    ui.label(small(format!("{n} objects")));
                    if e > 0 {
                        ui.label(RichText::new(format!("{e} error{}", if e == 1 { "" } else { "s" })).size(11.5).color(RED));
                    }
                });
            });
        });
    }

    fn open_publish(&mut self) {
        self.dlg.publish = Some(Publish {
            out: self.folder.join("build").to_string_lossy().into(),
            windows: runtime(true).is_some(),
            linux: runtime(true).is_none() && runtime(false).is_some(),
            how: Bundle::OneFile,
            result: vec![],
        });
    }
    /// Writes the chosen executables. Each result says whether it worked.
    pub fn publish_to(&mut self, out: &std::path::Path, windows: bool, linux: bool, how: Bundle) -> Vec<(bool, String)> {
        if !self.save() {
            return vec![(false, "The project could not be saved".into())];
        }
        let name = file_name(&self.project.settings.name);
        let mut v = vec![];
        for (on, win) in [(windows, true), (linux, false)] {
            if !on {
                continue;
            }
            let to = game_path(out, &name, win, how);
            let r = runtime(win).ok_or_else(|| anyhow::anyhow!("the runtime is missing")).and_then(|rt| crate::project::publish(&self.folder, &rt, &to, how));
            v.push(match r {
                Ok(n) => (true, format!("{} ({:.1} MB)", to.display(), n as f64 / 1e6)),
                Err(e) => (false, format!("{e:#}")),
            });
        }
        v
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.dlg.copy_text.take() {
            ctx.copy_text(t);
            self.toast("Copied");
        }
        // Files from the desktop: import, and use them right away when dropped on the scene.
        let (files, at) = ctx.input(|i| (i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(), i.pointer.latest_pos()));
        if !files.is_empty() && !self.playing() {
            let got = self.import(&files);
            if let (Some(p), [one]) = (at, &got[..]) {
                self.drop_at(p, one);
            }
        }
        let win = |t: &str| egui::Window::new(t.to_string()).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, -30.0));
        if let Some(f) = self.dlg.delete_file.clone() {
            win("Delete file").show(ctx, |ui| {
                ui.label(format!("Delete {f} from the project folder? This cannot be undone."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        if let Ok(p) = crate::project::clean_path(&f) {
                            if let Err(e) = std::fs::remove_file(self.folder.join(p)) {
                                self.say(Level::Error, format!("{f}: {e}"));
                            }
                        }
                        self.assets_dirty();
                        self.dlg.delete_file = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.dlg.delete_file = None;
                    }
                });
            });
        }
        if let Some(a) = self.dlg.leaving.clone() {
            win("Save changes?").show(ctx, |ui| {
                ui.label(format!("{} has changes that are not saved.", self.project.settings.name));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        self.dlg.leaving = None;
                        // Trees are swapped while playing; saving writes the design either way.
                        if self.save() {
                            self.go(a.clone());
                        }
                    }
                    if ui.button("Discard changes").clicked() {
                        self.dlg.leaving = None;
                        self.go(a.clone());
                    }
                    if ui.button("Cancel").clicked() {
                        self.dlg.leaving = None;
                    }
                });
            });
        }
        let mut open = self.dlg.settings;
        win("Project settings").open(&mut open).show(ctx, |ui| self.settings(ui));
        self.dlg.settings = open;
        let mut open = self.dlg.prefs;
        win("Editor settings").open(&mut open).show(ctx, |ui| super::prefs::prefs_ui(ui, &mut self.prefs));
        self.dlg.prefs = open;
        let mut open = self.dlg.mcp;
        win("Connect an AI").open(&mut open).show(ctx, |ui| connect_ui(ui, &mut self.prefs));
        self.dlg.mcp = open;
        if let Some(mut p) = self.dlg.publish.take() {
            let mut open = true;
            win("Publish").open(&mut open).show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label("Makes a program that runs the game without ThreeLua installed.");
                ui.add_space(8.0);
                egui::Grid::new("publish").num_columns(2).spacing(vec2(14.0, 8.0)).show(ui, |ui| {
                    ui.label("Files");
                    ui.vertical(|ui| {
                        ui.radio_value(&mut p.how, Bundle::OneFile, "One file").on_hover_text("Scenes, models and sounds are inside the program. Easiest to send to someone.");
                        ui.radio_value(&mut p.how, Bundle::Separate, "Program and game files").on_hover_text("The program is next to a data folder with the scenes, models and sounds. Better for big games and updates, and players can open the files.");
                    });
                    ui.end_row();
                    ui.label("Systems");
                    ui.vertical(|ui| {
                        for (win, on, t) in [(true, &mut p.windows, "Windows (.exe)"), (false, &mut p.linux, "Linux")] {
                            let has = runtime(win).is_some();
                            *on &= has;
                            let r = ui.add_enabled(has, egui::Checkbox::new(on, t));
                            if !has {
                                r.on_disabled_hover_text("Put the runtime for this system in the runtimes folder next to ThreeLua");
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Folder");
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut p.out).desired_width(250.0));
                        if ui.button("Browse").clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                p.out = d.to_string_lossy().into();
                            }
                        }
                    });
                    ui.end_row();
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled((p.windows || p.linux) && !p.out.is_empty(), Button::new("Publish")).clicked() {
                        p.result = self.publish_to(&PathBuf::from(&p.out), p.windows, p.linux, p.how);
                    }
                    if p.result.iter().any(|r| r.0) && ui.button("Open folder").clicked() {
                        super::bottom::open_path(&PathBuf::from(&p.out));
                    }
                });
                for (ok, t) in &p.result {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t).color(if *ok { GREEN } else { RED }));
                }
            });
            if open {
                self.dlg.publish = Some(p);
            }
        }
        let mut open = self.dlg.keys;
        win("Controls").open(&mut open).show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing(vec2(28.0, 5.0)).show(ui, |ui| {
                for (a, b) in [
                    ("Right mouse + WASD, Q, E", "Fly. Shift is slower"),
                    ("Mouse wheel", "Zoom towards the cursor"),
                    ("Middle mouse", "Pan"),
                    ("Click, Alt+click", "Select a model, or the part inside it"),
                    ("Double click", "Open the script of a selected object"),
                    ("Drag an object", "Slide it over whatever is under the cursor"),
                    ("1 2 3 4", "Select, Move, Rotate, Scale"),
                    ("Alt while dragging", "Ignore the grid and alignment guides"),
                    ("F", "Frame the selection"),
                    ("F2, Del, Ctrl+D, Ctrl+G", "Rename, delete, duplicate, group"),
                    ("F5, F6, F8", "Play or stop, pause, free the mouse"),
                    ("Ctrl+F, Ctrl+/", "Find in script, comment lines"),
                ] {
                    ui.label(RichText::new(a).font(theme::bold(12.5)));
                    ui.label(b);
                    ui.end_row();
                }
            });
        });
        self.dlg.keys = open;
        let mut open = self.dlg.about;
        win("About ThreeLua").open(&mut open).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(l) = &self.dlg.logo {
                    ui.add(egui::Image::new((l.id(), vec2(40.0, 40.0))));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("ThreeLua {}", env!("CARGO_PKG_VERSION"))).font(theme::bold(15.0)));
                    ui.label("A 3D game engine written in Rust and scripted in Lua.");
                });
            });
        });
        self.dlg.about = open;
    }
    fn settings(&mut self, ui: &mut Ui) {
        let mut st = self.project.settings.clone();
        let players = self.design().players;
        let pl = self.design().get(players).unwrap();
        let (auto0, respawn0) = (pl.bool(P::CharacterAutoLoads), pl.num(P::RespawnTime));
        let (mut auto, mut respawn) = (auto0, respawn0);
        let scenes: Vec<String> = self.design().children(self.design().scenes).iter().map(|s| self.design().get(*s).unwrap().name.to_string()).collect();
        let assets: Vec<String> = self.asset_list().into_iter().filter(|a| super::props::has_ext(a, &["png", "jpg", "jpeg", "webp"])).collect();
        ui.horizontal(|ui| {
            for (k, t) in ["Game", "Window", "Graphics", "Sound and input", "Player"].into_iter().enumerate() {
                ui.selectable_value(&mut self.dlg.section, k, t);
            }
        });
        ui.separator();
        let section = self.dlg.section;
        ui.set_min_size(vec2(430.0, 190.0));
        egui::Grid::new(("settings", section)).num_columns(2).spacing(vec2(18.0, 8.0)).show(ui, |ui| {
            let name = |ui: &mut Ui, t: &str, tip: &str| {
                let r = ui.label(t);
                if !tip.is_empty() {
                    r.on_hover_text(tip);
                }
            };
            match section {
                0 => {
                    name(ui, "Name", "Window title and file name of the published game");
                    ui.add(TextEdit::singleline(&mut st.name).desired_width(210.0));
                    ui.end_row();
                    name(ui, "Version", "Your own version number");
                    ui.add(TextEdit::singleline(&mut st.version).desired_width(90.0));
                    ui.end_row();
                    name(ui, "Start scene", "The scene players see first");
                    ComboBox::from_id_salt("start").selected_text(&st.start_scene).width(210.0).show_ui(ui, |ui| {
                        for s in scenes {
                            ui.selectable_value(&mut st.start_scene, s.clone(), s);
                        }
                    });
                    ui.end_row();
                    name(ui, "Window icon", "");
                    ComboBox::from_id_salt("icon").selected_text(if st.icon.is_empty() { "ThreeLua" } else { &st.icon }).width(210.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.icon, String::new(), "ThreeLua");
                        for a in assets {
                            ui.selectable_value(&mut st.icon, a.clone(), a);
                        }
                    });
                    ui.end_row();
                }
                1 => {
                    name(ui, "Size", "Size of the window when it is not fullscreen");
                    ui.horizontal(|ui| {
                        ui.add(DragValue::new(&mut st.width).range(320..=7680));
                        ui.label("x");
                        ui.add(DragValue::new(&mut st.height).range(240..=4320));
                        for (t, w, h) in [("720p", 1280, 720), ("1080p", 1920, 1080), ("4K", 3840, 2160)] {
                            if ui.small_button(t).clicked() {
                                (st.width, st.height) = (w, h);
                            }
                        }
                    });
                    ui.end_row();
                    name(ui, "Window", "");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut st.fullscreen, "Start in fullscreen");
                        ui.checkbox(&mut st.fullscreen_key, "F11 and Alt+Enter switch fullscreen");
                        ui.checkbox(&mut st.resizable, "Players can resize it");
                        ui.checkbox(&mut st.pause_in_background, "Pause while another window is in front");
                    });
                    ui.end_row();
                    name(ui, "Frame rate", "");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut st.vsync, "VSync").on_hover_text("Waits for the screen, which prevents tearing");
                        ui.checkbox(&mut st.show_fps, "Show it in a corner");
                        ui.horizontal(|ui| {
                            let mut limit = st.max_fps > 0;
                            if ui.checkbox(&mut limit, "Limit").changed() {
                                st.max_fps = if limit { 60 } else { 0 };
                            }
                            if limit {
                                ui.add(DragValue::new(&mut st.max_fps).range(10..=1000).suffix(" fps"));
                            }
                        });
                    });
                    ui.end_row();
                }
                2 => {
                    name(ui, "Quality", "Low suits old laptops, Ultra needs a strong graphics card");
                    ComboBox::from_id_salt("quality").selected_text(&st.quality).width(110.0).show_ui(ui, |ui| {
                        for q in ["Low", "Medium", "High", "Ultra"] {
                            ui.selectable_value(&mut st.quality, q.into(), q);
                        }
                    });
                    ui.end_row();
                    name(ui, "Render scale", "Share of the window resolution the 3D scene is drawn at. Above 1 is sharper and slower.");
                    ui.add(egui::Slider::new(&mut st.render_scale, 0.5..=2.0).step_by(0.05));
                    ui.end_row();
                    name(ui, "Effects", "");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut st.shadows, "Shadows");
                        ui.checkbox(&mut st.ambient_occlusion, "Ambient occlusion").on_hover_text("Soft darkening in corners. Always off at Low quality.");
                        ui.checkbox(&mut st.antialiasing, "Antialiasing").on_hover_text("Smooth edges. Always off at Low quality.");
                        ui.checkbox(&mut st.hdr_output, "HDR output on HDR displays");
                    });
                    ui.end_row();
                }
                3 => {
                    name(ui, "Volume", "Loudness of everything in the game");
                    ui.add(egui::Slider::new(&mut st.volume, 0.0..=1.0).step_by(0.01));
                    ui.end_row();
                    name(ui, "", "");
                    ui.checkbox(&mut st.mute_in_background, "Mute while another window is in front");
                    ui.end_row();
                    name(ui, "Mouse speed", "How far the mouse turns the camera");
                    ui.add(egui::Slider::new(&mut st.mouse_speed, 0.1..=4.0).step_by(0.05));
                    ui.end_row();
                    name(ui, "", "");
                    ui.checkbox(&mut st.invert_y, "Invert up and down");
                    ui.end_row();
                }
                _ => {
                    name(ui, "Character", "");
                    ui.checkbox(&mut auto, "Spawn in scenes with a SpawnLocation");
                    ui.end_row();
                    name(ui, "Respawn time", "Seconds between dying and coming back");
                    ui.add(DragValue::new(&mut respawn).range(0.0..=60.0).speed(0.1).suffix(" s"));
                    ui.end_row();
                }
            }
        });
        if section == 2 || section == 3 {
            ui.add_space(4.0);
            ui.label(RichText::new("Scripts can change these in the game through GameSettings.").color(Shades::from(ui).dim));
        }
        if (auto, respawn) != (auto0, respawn0) && !self.playing() {
            self.mark("settings");
            self.set(players, P::CharacterAutoLoads, Value::Bool(auto));
            self.set(players, P::RespawnTime, Value::Num(respawn as f64));
        }
        if st != self.project.settings {
            self.mark("settings");
            self.project.settings = st;
        }
    }
}
fn gap(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(13.0, 22.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), egui::Stroke::new(1.0_f32, Shades::from(ui).line));
}
