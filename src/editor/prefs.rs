//! What the editor remembers between runs, and the dialog to change it.
use super::theme;
use super::*;
use crate::app::player::save_dir;
use egui::{vec2, ComboBox, RichText, Slider, Ui};
use serde_json::{json, Value as J};
use std::path::Path;

#[derive(Clone, PartialEq, Debug)]
pub struct Prefs {
    pub recent: Vec<PathBuf>,
    /// Where the last project was created.
    pub place: Option<PathBuf>,
    pub light: bool,
    /// Size of the whole interface, 1 is normal.
    pub ui_scale: f32,
    /// Minutes between automatic saves, 0 for never.
    pub autosave: u32,
    pub save_on_play: bool,
    pub clear_output: bool,
    pub fly_speed: f32,
    pub look_speed: f32,
    pub script_size: f32,
    /// Let AI tools on this computer work in the open project.
    pub mcp: bool,
    pub grid: bool,
    pub snap: bool,
    pub snap_move: f32,
    pub snap_turn: f32,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            recent: vec![],
            place: None,
            light: false,
            ui_scale: 1.0,
            autosave: 0,
            save_on_play: false,
            clear_output: true,
            fly_speed: 1.0,
            look_speed: 1.0,
            script_size: 13.5,
            mcp: true,
            grid: true,
            snap: true,
            snap_move: 1.0,
            snap_turn: 15.0,
        }
    }
}
/// The folder for the editor's own files.
pub fn data_dir() -> Option<PathBuf> {
    Some(save_dir()?.parent()?.to_path_buf())
}
impl Prefs {
    pub fn load() -> Prefs {
        let j: J = data_dir().and_then(|d| std::fs::read(d.join("editor.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut p = Prefs::from_json(&j);
        p.recent.retain(|p| p.join("project.json").is_file());
        p
    }
    pub fn from_json(j: &J) -> Prefs {
        let d = Prefs::default();
        let num = |k: &str, d: f32, lo: f32, hi: f32| j[k].as_f64().map_or(d, |v| (v as f32).clamp(lo, hi));
        let yes = |k: &str, d: bool| j[k].as_bool().unwrap_or(d);
        Prefs {
            recent: j["recent"].as_array().map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect()).unwrap_or_default(),
            place: j["place"].as_str().map(PathBuf::from),
            light: yes("light", d.light),
            ui_scale: num("uiScale", d.ui_scale, 0.5, 3.0),
            autosave: num("autosave", 0.0, 0.0, 120.0) as u32,
            save_on_play: yes("saveOnPlay", d.save_on_play),
            clear_output: yes("clearOutput", d.clear_output),
            fly_speed: num("flySpeed", d.fly_speed, 0.1, 10.0),
            look_speed: num("lookSpeed", d.look_speed, 0.1, 10.0),
            script_size: num("scriptSize", d.script_size, 9.0, 28.0),
            mcp: yes("mcp", d.mcp),
            grid: yes("grid", d.grid),
            snap: yes("snap", d.snap),
            snap_move: num("snapMove", d.snap_move, 0.05, 64.0),
            snap_turn: num("snapTurn", d.snap_turn, 1.0, 90.0),
        }
    }
    pub fn to_json(&self) -> J {
        let path = |p: &PathBuf| p.to_string_lossy().to_string();
        json!({
            "recent": self.recent.iter().map(path).collect::<Vec<_>>(),
            "place": self.place.as_ref().map(path),
            "light": self.light, "uiScale": self.ui_scale, "autosave": self.autosave, "saveOnPlay": self.save_on_play,
            "clearOutput": self.clear_output, "flySpeed": self.fly_speed, "lookSpeed": self.look_speed,
            "scriptSize": self.script_size, "mcp": self.mcp, "grid": self.grid, "snap": self.snap,
            "snapMove": self.snap_move, "snapTurn": self.snap_turn,
        })
    }
    pub fn save(&self) {
        if let Some(d) = data_dir() {
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join("editor.json"), self.to_json().to_string());
        }
    }
    /// Puts a project at the top of the recent list.
    pub fn used(&mut self, p: &Path) {
        let p = std::fs::canonicalize(p).unwrap_or(p.to_path_buf());
        // Windows canonical paths start with \\?\, which other programs dislike.
        let p = PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(20);
    }
}
/// Where the small picture of a project on the start screen is kept.
pub fn preview_file(project: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let p = std::fs::canonicalize(project).unwrap_or(project.to_path_buf());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.hash(&mut h);
    Some(data_dir()?.join("previews").join(format!("{:016x}.png", h.finish())))
}

/// The preferences themselves, shared by the editor and the start screen.
pub fn prefs_ui(ui: &mut Ui, p: &mut Prefs) {
    let head = |ui: &mut Ui, t: &str| {
        ui.label(RichText::new(t).font(theme::bold(13.0)));
        ui.end_row();
    };
    egui::Grid::new("prefs").num_columns(2).spacing(vec2(22.0, 8.0)).show(ui, |ui| {
        head(ui, "Look");
        ui.label("Theme");
        ui.horizontal(|ui| {
            ui.radio_value(&mut p.light, false, "Dark");
            ui.radio_value(&mut p.light, true, "Light");
        });
        ui.end_row();
        ui.label("Interface size");
        // A list, because a slider would move away from the mouse while it is dragged.
        ComboBox::from_id_salt("ui scale").selected_text(format!("{:.0}%", p.ui_scale * 100.0)).width(90.0).show_ui(ui, |ui| {
            for v in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] {
                ui.selectable_value(&mut p.ui_scale, v, format!("{:.0}%", v * 100.0));
            }
        });
        ui.end_row();
        ui.label("Script text size");
        ui.add(Slider::new(&mut p.script_size, 10.0..=24.0).step_by(0.5));
        ui.end_row();
        head(ui, "View");
        ui.label("Fly speed");
        ui.add(Slider::new(&mut p.fly_speed, 0.25..=5.0).step_by(0.05));
        ui.end_row();
        ui.label("Mouse look speed");
        ui.add(Slider::new(&mut p.look_speed, 0.25..=3.0).step_by(0.05));
        ui.end_row();
        head(ui, "Work");
        ui.label("Save automatically");
        ComboBox::from_id_salt("autosave").selected_text(every(p.autosave)).width(140.0).show_ui(ui, |ui| {
            for m in [0, 1, 2, 5, 10, 20] {
                ui.selectable_value(&mut p.autosave, m, every(m));
            }
        });
        ui.end_row();
        ui.label("Play");
        ui.vertical(|ui| {
            ui.checkbox(&mut p.save_on_play, "Save before playing");
            ui.checkbox(&mut p.clear_output, "Clear the output when playing starts");
        });
        ui.end_row();
        ui.label("AI tools");
        ui.checkbox(&mut p.mcp, "Allow MCP connections").on_hover_text("Lets an AI program on this computer see and change the open project. Help > Connect an AI shows how to set it up.");
        ui.end_row();
    });
    ui.add_space(6.0);
    if ui.button("Reset to defaults").clicked() {
        *p = Prefs { recent: std::mem::take(&mut p.recent), place: p.place.take(), ..Default::default() };
    }
}
fn every(m: u32) -> String {
    match m {
        0 => "Never".into(),
        1 => "Every minute".into(),
        m => format!("Every {m} minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_survive_a_round_trip() {
        let mut p = Prefs { light: true, ui_scale: 1.25, autosave: 5, script_size: 16.0, mcp: false, place: Some("games".into()), ..Default::default() };
        p.recent = vec!["a".into(), "b".into()];
        assert_eq!(Prefs::from_json(&p.to_json()), p);
        assert_eq!(Prefs::from_json(&J::Null), Prefs::default(), "a missing file means defaults");
    }
}
