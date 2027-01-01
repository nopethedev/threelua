//! The object tree.
use super::theme::{self, Glyph, Shades};
use super::*;
use crate::schema::schema;
use egui::{pos2, vec2, Align2, CornerRadius, Popup, PopupCloseBehavior, Rect, ScrollArea, Sense, Stroke, TextEdit, Ui};

#[derive(Default)]
pub struct State {
    search: String,
    closed: HashSet<Id>,
    open: HashSet<Id>,
    /// Object, text, whether the box still needs focus.
    pub rename: Option<(Id, String, bool)>,
    /// Scroll to this object and open its ancestors.
    pub reveal: Option<Id>,
    /// Start of a shift-click range.
    anchor: Option<Id>,
    insert_search: String,
}
/// Classes offered when inserting, by purpose.
const GROUPS: &[(&str, &[&str])] = &[
    ("Common", &["Part", "Script", "MeshPart", "PointLight", "ScreenGui", "Decal", "ParticleEmitter", "Sound", "Animation"]),
    ("3D", &["Part", "MeshPart", "SpawnLocation", "Model", "Character", "Folder", "Attachment", "Camera"]),
    ("Looks", &["PointLight", "SpotLight", "Lighting", "Sky", "Decal", "Texture", "SurfaceAppearance", "ParticleEmitter"]),
    ("Scripts", &["Script", "ModuleScript"]),
    ("Interface", &["ScreenGui", "BillboardGui", "Frame", "TextLabel", "TextButton", "TextBox", "ImageLabel", "ImageButton", "ScrollingFrame"]),
    ("Interface layout", &["UICorner", "UIStroke", "UIGradient", "UIPadding", "UIListLayout", "UIGridLayout", "UIScale", "UIAspectRatioConstraint"]),
];
/// Searchable list of classes; returns the one clicked.
pub fn insert_list(ui: &mut Ui, search: &mut String, scene_too: bool) -> Option<&'static str> {
    ui.set_width(222.0);
    let r = ui.add(TextEdit::singleline(search).hint_text("Search objects").desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    let q = search.to_lowercase();
    let mut out = None;
    let s = Shades::from(ui);
    let mut row = |ui: &mut Ui, n: &'static str, first: bool| {
        // Not a class: a whole model, ready to animate.
        let character = n == "Character";
        let Some(c) = class(if character { "Humanoid" } else { n }) else { return };
        let tip = if character { "A figure like the player's, to animate or to use as an enemy or a shopkeeper.".to_string() } else { c.doc.replace('`', "") };
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
        if resp.hovered() || (first && !q.is_empty()) {
            ui.painter().rect_filled(r, 4.0, ui.visuals().widgets.hovered.bg_fill);
        }
        theme::class_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)), c, &s);
        ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, n, egui::FontId::proportional(13.0), s.text);
        if resp.on_hover_text(tip).clicked() || (first && enter && !q.is_empty()) {
            out = Some(n);
        }
    };
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !q.is_empty() {
            let mut v: Vec<&str> = schema().classes.iter().filter(|c| c.creatable && c.name.to_lowercase().contains(&q) && (scene_too || c.name != "Scene")).map(|c| c.name).collect();
            v.extend("character".contains(&q).then_some("Character"));
            v.sort_by_key(|n| (!n.to_lowercase().starts_with(&q), n.len()));
            for (i, n) in v.iter().enumerate() {
                row(ui, n, i == 0);
            }
            if v.is_empty() {
                ui.label("Nothing matches");
            }
            return;
        }
        if scene_too {
            row(ui, "Scene", false);
        }
        for (g, list) in GROUPS {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(*g).font(theme::bold(11.5)).color(s.dim));
            for n in *list {
                row(ui, n, false);
            }
        }
    });
    if out.is_some() {
        search.clear();
    }
    out
}

struct Row {
    id: Id,
    depth: usize,
    kids: bool,
}
enum Do {
    Insert(&'static str, Id),
    Drop(Vec<Id>, Id, Option<usize>),
    Asset(String, Id),
    Cmd(&'static str, Id),
}

impl Editor {
    fn is_open(&self, id: Id, depth: usize) -> bool {
        if depth == 0 || id == self.scene {
            !self.ex.closed.contains(&id)
        } else {
            self.ex.open.contains(&id)
        }
    }
    fn set_open(&mut self, id: Id, on: bool) {
        if on {
            self.ex.open.insert(id);
            self.ex.closed.remove(&id);
        } else {
            self.ex.open.remove(&id);
            self.ex.closed.insert(id);
        }
    }
    fn rows(&self) -> Vec<Row> {
        let d = &self.cur;
        let q = self.ex.search.trim().to_lowercase();
        let mut keep = HashSet::new();
        if !q.is_empty() {
            d.walk(d.root, &mut |id, i| {
                if i.name.to_lowercase().contains(&q) || i.class.name.to_lowercase() == q {
                    let mut at = Some(id);
                    while let Some(a) = at.filter(|a| keep.insert(*a)) {
                        at = d.get(a).and_then(|i| i.parent);
                    }
                }
            });
        }
        let mut out = vec![];
        let mut stack: Vec<(Id, usize)> = d.children(d.root).iter().rev().map(|i| (*i, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            if (!q.is_empty() && !keep.contains(&id)) || (id == d.players && !self.playing()) {
                continue;
            }
            let k = d.children(id);
            out.push(Row { id, depth, kids: !k.is_empty() });
            if !k.is_empty() && (!q.is_empty() || self.is_open(id, depth)) {
                stack.extend(k.iter().rev().map(|i| (*i, depth + 1)));
            }
        }
        out
    }

    pub(super) fn explorer(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut todo = vec![];
        theme::header(ui, "Explorer", |ui| {
            let b = theme::glyph_button(ui, Glyph::Plus, false, None, "Insert an object into the selection");
            Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                if let Some(c) = insert_list(ui, &mut self.ex.insert_search, true) {
                    todo.push(Do::Insert(c, self.insert_parent(c)));
                    ui.close();
                }
            });
        });
        egui::Frame::new().inner_margin(6.0).show(ui, |ui| {
            ui.add(TextEdit::singleline(&mut self.ex.search).hint_text("Search by name or class").desired_width(f32::INFINITY));
        });
        if let Some(r) = self.ex.reveal {
            let mut at = self.cur.get(r).and_then(|i| i.parent);
            while let Some(a) = at {
                self.set_open(a, true);
                at = self.cur.get(a).and_then(|i| i.parent);
            }
        }
        let rows = self.rows();
        let h = 22.0;
        let mut area = ScrollArea::both().auto_shrink(false).id_salt("tree");
        if let Some(n) = self.ex.reveal.take().and_then(|r| rows.iter().position(|x| x.id == r)) {
            let y = n as f32 * h;
            let id = ui.make_persistent_id("tree");
            let cur = egui::scroll_area::State::load(ui.ctx(), id).map(|s| s.offset.y).unwrap_or(0.0);
            let seen = ui.available_height();
            if y < cur || y + h > cur + seen {
                area = area.vertical_scroll_offset((y - seen * 0.4).max(0.0));
            }
        }
        area.show_rows(ui, h, rows.len(), |ui, range| {
            for r in &rows[range] {
                self.row(ui, r, h, &rows, &mut todo);
            }
            // The space below the tree deselects.
            let left = ui.available_size();
            if left.y > 4.0 && ui.allocate_response(left, Sense::click()).clicked() {
                self.sel.clear();
            }
        });
        for t in todo {
            match t {
                Do::Insert(c, p) => {
                    self.insert(c, Some(p));
                }
                Do::Drop(ids, p, at) => self.move_into(&ids, p, at),
                Do::Asset(a, p) => self.drop_asset(&a, Some(p), None),
                Do::Cmd(c, id) => self.command(c, id),
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, r: &Row, h: f32, rows: &[Row], todo: &mut Vec<Do>) {
        let Some(i) = self.cur.get(r.id) else { return };
        let (cls, name, parent) = (i.class, i.name.clone(), i.parent);
        let s = Shades::from(ui);
        let x0 = r.depth as f32 * 14.0;
        let w = ui.available_width().max(x0 + 190.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let p = ui.painter().clone();
        let sel = self.sel.contains(&r.id);
        if sel {
            p.rect_filled(rect, CornerRadius::ZERO, s.select);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::ZERO, ui.visuals().faint_bg_color);
        }
        let x = rect.left() + 6.0 + x0;
        let cy = rect.center().y;
        if r.kids {
            let a = Rect::from_center_size(pos2(x + 6.0, cy), vec2(16.0, h));
            let open = self.is_open(r.id, r.depth) || !self.ex.search.is_empty();
            let c = ui.interact(a, resp.id.with("arrow"), Sense::click());
            let t = if open { [vec2(-3.5, -2.0), vec2(0.0, 2.0), vec2(3.5, -2.0)] } else { [vec2(-2.0, -3.5), vec2(2.0, 0.0), vec2(-2.0, 3.5)] };
            p.line(t.iter().map(|o| a.center() + *o).collect(), Stroke::new(1.5_f32, if c.hovered() { s.text } else { s.dim }));
            if c.clicked() {
                self.set_open(r.id, !open);
            }
        }
        theme::class_icon(&p, Rect::from_center_size(pos2(x + 22.0, cy), vec2(14.0, 14.0)), cls, &s);
        let tx = x + 35.0;
        if self.ex.rename.as_ref().is_some_and(|n| n.0 == r.id) {
            let (_, text, fresh) = self.ex.rename.as_mut().unwrap();
            let t = ui.put(Rect::from_min_max(pos2(tx - 3.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom())), TextEdit::singleline(text).margin(vec2(3.0, 2.0)));
            if std::mem::take(fresh) {
                t.request_focus();
                if let Some(mut st) = TextEdit::load_state(ui.ctx(), t.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                    st.store(ui.ctx(), t.id);
                }
            } else if t.lost_focus() {
                let (id, text, _) = self.ex.rename.take().unwrap();
                if !ui.input(|i| i.key_pressed(Key::Escape)) && !text.trim().is_empty() && text.trim() != &*name {
                    self.mark("");
                    self.set(id, P::Name, Value::str(text.trim()));
                }
            }
            return;
        }
        let active = r.id == self.scene;
        p.text(pos2(tx, cy), Align2::LEFT_CENTER, &name, if active { theme::bold(13.0) } else { egui::FontId::proportional(13.0) }, s.text);

        // Quick insert at the right edge.
        let can_hold = r.id != self.cur.players;
        let vis = ui.clip_rect().right().min(rect.right());
        let b = Rect::from_center_size(pos2(vis - 14.0, cy), vec2(18.0, 18.0));
        let over = ui.rect_contains_pointer(rect);
        let pid = resp.id.with("plus");
        if can_hold && (over || sel || Popup::is_id_open(ui.ctx(), pid)) {
            let pr = ui.interact(b, resp.id.with("plusbtn"), Sense::click()).on_hover_text("Insert inside");
            p.rect_filled(b, 4.0, if pr.hovered() { ui.visuals().widgets.active.bg_fill } else { ui.visuals().widgets.inactive.bg_fill });
            theme::glyph(&p, b.shrink(4.0), Glyph::Plus, s.text);
            Popup::menu(&pr).id(pid).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                if r.id == self.cur.scenes {
                    if ui.button("New scene").clicked() {
                        todo.push(Do::Insert("Scene", r.id));
                        ui.close();
                    }
                } else if let Some(c) = insert_list(ui, &mut self.ex.insert_search, false) {
                    todo.push(Do::Insert(c, r.id));
                    ui.close();
                }
            });
        }

        if resp.clicked() {
            ui.memory_mut(|m| m.stop_text_input());
            let m = ui.input(|i| i.modifiers);
            if m.command {
                if sel {
                    self.sel.retain(|x| *x != r.id);
                } else {
                    self.sel.push(r.id);
                }
            } else if let (true, Some(a)) = (m.shift, self.ex.anchor.and_then(|a| rows.iter().position(|x| x.id == a))) {
                let b = rows.iter().position(|x| x.id == r.id).unwrap();
                self.sel = rows[a.min(b)..=a.max(b)].iter().map(|x| x.id).collect();
                return;
            } else {
                self.sel = vec![r.id];
            }
            self.ex.anchor = Some(r.id);
        }
        if resp.double_clicked() {
            if cls.is_a("LuaSourceContainer") {
                self.open_script(r.id, None);
            } else if cls.is_a("Animation") && !self.playing() {
                self.open_animation(r.id);
            } else if cls.is_a("Scene") && r.id != self.scene {
                self.open_scene(r.id);
                self.sel = vec![r.id];
            } else if cls.is_a("BasePart") || cls.name == "Model" {
                self.tab = Tab::Scene;
                self.frame_selection();
            } else if r.kids {
                let o = self.is_open(r.id, r.depth);
                self.set_open(r.id, !o);
            }
        }
        if resp.secondary_clicked() && !sel {
            self.sel = vec![r.id];
        }
        resp.context_menu(|ui| self.row_menu(ui, r.id, todo));

        // Dragging: the top and bottom edge of a row mean "before" and "after", its middle means "inside".
        if resp.drag_started() {
            if !sel {
                self.sel = vec![r.id];
            }
            let v = self.roots();
            if !v.is_empty() {
                resp.dnd_set_drag_payload(DragNodes(v));
            }
        }
        if resp.dragged() {
            if let Some(m) = ui.ctx().pointer_latest_pos() {
                let d = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("dragged")));
                let n = self.roots().len();
                let t = if n > 1 { format!("{n} objects") } else { name.to_string() };
                let g = d.layout_no_wrap(t, egui::FontId::proportional(12.5), s.text);
                let bg = Rect::from_min_size(m + vec2(14.0, 4.0), g.size() + vec2(14.0, 8.0));
                d.rect_filled(bg, 4.0, s.header);
                d.rect_stroke(bg, 4.0, Stroke::new(1.0_f32, theme::ACCENT), egui::StrokeKind::Inside);
                d.galley(bg.min + vec2(7.0, 4.0), g, s.text);
            }
        }
        if let Some(m) = ui.ctx().pointer_hover_pos().filter(|m| rect.contains(*m) && ui.clip_rect().contains(*m)) {
            let f = (m.y - rect.top()) / h;
            let fixed = r.depth == 0 || self.is_fixed(r.id);
            let edge = if fixed { 0 } else if f < 0.25 { -1 } else if f > 0.75 && !(r.kids && self.is_open(r.id, r.depth)) { 1 } else { 0 };
            if resp.dnd_hover_payload::<DragNodes>().is_some() {
                match edge {
                    0 => p.rect_stroke(rect, 3.0, Stroke::new(1.5_f32, theme::ACCENT), egui::StrokeKind::Inside),
                    e => p.hline(x..=rect.right(), if e < 0 { rect.top() } else { rect.bottom() }, Stroke::new(2.0_f32, theme::ACCENT)),
                };
            }
            if let Some(d) = resp.dnd_release_payload::<DragNodes>() {
                if edge == 0 {
                    todo.push(Do::Drop(d.0.clone(), r.id, None));
                } else if let Some(pa) = parent {
                    let at = self.cur.children(pa).iter().position(|c| *c == r.id).unwrap_or(0) + (edge > 0) as usize;
                    todo.push(Do::Drop(d.0.clone(), pa, Some(at)));
                }
            }
            if resp.dnd_hover_payload::<DragAsset>().is_some() {
                p.rect_stroke(rect, 3.0, Stroke::new(1.5_f32, theme::ACCENT), egui::StrokeKind::Inside);
            }
            if let Some(a) = resp.dnd_release_payload::<DragAsset>() {
                todo.push(Do::Asset(a.0.clone(), r.id));
            }
        }
    }

    fn row_menu(&mut self, ui: &mut Ui, id: Id, todo: &mut Vec<Do>) {
        ui.set_min_width(190.0);
        let Some(i) = self.cur.get(id) else { return };
        let cls = i.class;
        let fixed = self.is_fixed(id);
        ui.menu_button("Insert", |ui| {
            if let Some(c) = insert_list(ui, &mut self.ex.insert_search, id == self.cur.scenes) {
                todo.push(Do::Insert(c, id));
                ui.close();
            }
        });
        let mut item = |ui: &mut Ui, label: &'static str, key: &str, on: bool| {
            if ui.add_enabled(on, egui::Button::new(label).shortcut_text(key)).clicked() {
                todo.push(Do::Cmd(label, id));
                ui.close();
            }
        };
        if cls.is_a("LuaSourceContainer") {
            item(ui, "Edit script", "", true);
        }
        if cls.is_a("Scene") {
            item(ui, "Open scene", "", id != self.scene && !self.playing());
            item(ui, "Use as start scene", "", self.project.settings.start_scene != self.name(id));
        }
        ui.separator();
        item(ui, "Rename", "F2", !fixed);
        item(ui, "Duplicate", "Ctrl+D", !fixed);
        item(ui, "Copy", "Ctrl+C", !fixed);
        item(ui, "Paste into", "", !self.clip.is_empty());
        item(ui, "Delete", "Del", !fixed);
        ui.separator();
        item(ui, "Group", "Ctrl+G", !fixed && !cls.is_a("Scene"));
        item(ui, "Ungroup", "Ctrl+Shift+G", matches!(cls.name, "Model" | "Folder"));
        item(ui, "Move to Storage", "", !fixed && !cls.is_a("Scene"));
        ui.separator();
        item(ui, "Copy Lua path", "", true);
    }
    fn command(&mut self, c: &str, id: Id) {
        match c {
            "Edit script" => self.open_script(id, None),
            "Open scene" => self.open_scene(id),
            "Use as start scene" => {
                self.mark("");
                self.project.settings.start_scene = self.name(id);
                let t = format!("The game now starts in {}", self.name(id));
                self.toast(t);
            }
            "Rename" => self.ex.rename = Some((id, self.name(id), true)),
            "Duplicate" => self.duplicate(),
            "Copy" => self.copy(),
            "Paste into" => {
                self.paste(Some(id));
            }
            "Delete" => self.delete(),
            "Group" => self.group(),
            "Ungroup" => self.ungroup(),
            "Move to Storage" => {
                let r = self.roots();
                let s = self.cur.storage;
                self.move_into(&r, s, None);
            }
            "Copy Lua path" => self.dlg.copy_text = Some(self.cur.path(id)),
            _ => {}
        }
    }
}
