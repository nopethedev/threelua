//! The properties panel.
use super::theme::{self, Shades};
use super::*;
use crate::schema::PropDef;
use egui::{pos2, vec2, Color32, ComboBox, DragValue, Popup, PopupCloseBehavior, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use std::sync::Arc;

const LABEL: f32 = 138.0;

pub fn c32(c: Vec3) -> Color32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(b(c.x), b(c.y), b(c.z))
}
fn drag(ui: &mut Ui, v: &mut f64, speed: f64, w: f32, prefix: &str) -> bool {
    let d = DragValue::new(v).speed(speed).max_decimals(3).prefix(prefix);
    ui.add_sized(vec2(w, 21.0), d).changed()
}
fn color_button(ui: &mut Ui, c: &mut Vec3) -> bool {
    let mut a = [c.x, c.y, c.z].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let r = ui.color_edit_button_srgb(&mut a);
    if r.changed() {
        *c = rgb(a[0], a[1], a[2]);
    }
    r.changed()
}
/// What kind of file a text property holds.
fn asset_kind(p: P) -> Option<&'static [&'static str]> {
    Some(match p {
        P::MeshId => &["glb", "gltf", "obj"],
        P::SoundId => &["ogg", "wav", "mp3"],
        P::Image | P::TextureId | P::ColorMap | P::NormalMap | P::RoughnessMap | P::MetalnessMap | P::EmissiveMap => {
            &["png", "jpg", "jpeg", "webp", "bmp", "tga"]
        }
        _ => return None,
    })
}
pub fn has_ext(f: &str, exts: &[&str]) -> bool {
    f.rsplit('.').next().is_some_and(|e| exts.contains(&e.to_lowercase().as_str()))
}

/// Carries a change made on the first selected object over to another one, per component.
fn carry(old: &Value, new: &Value, theirs: &Value) -> Value {
    let f = |o: f32, n: f32, t: f32| if o == n { t } else { n };
    match (old, new, theirs) {
        (Value::Vec3(o), Value::Vec3(n), Value::Vec3(t)) => Value::Vec3(Vec3::new(f(o.x, n.x, t.x), f(o.y, n.y, t.y), f(o.z, n.z, t.z))),
        (Value::Vec2(o), Value::Vec2(n), Value::Vec2(t)) => Value::Vec2(Vec2::new(f(o.x, n.x, t.x), f(o.y, n.y, t.y))),
        (Value::UDim2(o), Value::UDim2(n), Value::UDim2(t)) => Value::UDim2(UDim2::new(
            f(o.x.scale, n.x.scale, t.x.scale),
            f(o.x.offset, n.x.offset, t.x.offset),
            f(o.y.scale, n.y.scale, t.y.scale),
            f(o.y.offset, n.y.offset, t.y.offset),
        )),
        _ => new.clone(),
    }
}

#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    ed: &'a Editor,
    assets: &'a [String],
}

fn number_step(p: P) -> f64 {
    match p {
        P::Rotation | P::Angle | P::SunAngle | P::LowerAngle | P::UpperAngle => 1.0,
        P::FogDensity => 0.0001,
        P::Gravity | P::ShadowDistance | P::MaxDistance | P::Health | P::MaxHealth | P::TextSize | P::FieldOfView => 0.5,
        P::ZIndex | P::LayoutOrder | P::DisplayOrder => 0.1,
        _ => 0.05,
    }
}
fn widget(ui: &mut Ui, x: Ctx, d: &PropDef, v: &Value) -> Option<Value> {
    let w = ui.available_width();
    let sp = ui.spacing().item_spacing.x;
    let step = number_step(d.id);
    match v {
        Value::Bool(b) => {
            let mut b = *b;
            ui.checkbox(&mut b, "").changed().then_some(Value::Bool(b))
        }
        Value::Nil => {
            let mut out = None;
            ui.label(RichText::new("Automatic").color(Shades::from(ui).dim));
            if ui.small_button("Set").clicked() {
                let start = if d.id == P::Metallic { 0.0 } else { 0.5 };
                out = Some(Value::Num(start));
            }
            out
        }
        Value::Num(n) => {
            let mut n = *n;
            let opt = d.ty == PType::OptNum;
            let whole = matches!(d.id, P::ZIndex | P::LayoutOrder | P::DisplayOrder);
            let w = w - if opt { 30.0 + sp } else { 0.0 };
            let mut ch = false;
            if let Some((a, b)) = d.range() {
                ui.spacing_mut().slider_width = (w - 62.0 - sp).max(30.0);
                ch |= ui.add(egui::Slider::new(&mut n, a..=b).show_value(false).clamping(egui::SliderClamping::Never)).changed();
                if ch {
                    n = (n * 1000.0).round() / 1000.0;
                }
                ch |= drag(ui, &mut n, (b - a) / 200.0, 60.0, "");
            } else if whole {
                ch |= ui.add_sized(vec2(w.min(110.0), 21.0), DragValue::new(&mut n).speed(step).max_decimals(0)).changed();
            } else {
                ch |= drag(ui, &mut n, step, w.min(110.0), "");
            }
            if whole {
                n = n.round();
            }
            if opt && ui.small_button("Auto").on_hover_text("Use the material's own value").clicked() {
                return Some(Value::Nil);
            }
            ch.then_some(Value::Num(n))
        }
        Value::Str(t) => {
            let mut t = t.to_string();
            let mut ch = false;
            let Some(kind) = asset_kind(d.id) else {
                let e = if d.id == P::Text { TextEdit::multiline(&mut t).desired_rows(1) } else { TextEdit::singleline(&mut t) };
                return ui.add(e.desired_width(w - 8.0)).changed().then(|| Value::str(&t));
            };
            let r = ui.add(TextEdit::singleline(&mut t).desired_width(w - 40.0 - sp).hint_text("drop a file here"));
            ch |= r.changed();
            if let Some(a) = r.dnd_release_payload::<DragAsset>().filter(|a| has_ext(&a.0, kind)) {
                return Some(Value::str(&a.0));
            }
            let b = ui.small_button("...").on_hover_text("Choose a file");
            Popup::menu(&b).show(|ui| {
                ui.set_width(230.0);
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    let mut pick = |ui: &mut Ui, s: String, label: &str| {
                        if ui.add(egui::Button::new(label).frame(false)).clicked() {
                            t = s;
                            ch = true;
                            ui.close();
                        }
                    };
                    let mine: Vec<&String> = x.assets.iter().filter(|a| has_ext(a, kind)).collect();
                    for a in &mine {
                        pick(ui, a.to_string(), a);
                    }
                    if mine.is_empty() {
                        ui.label("No matching files in assets yet.");
                    }
                    let built: &[&str] = if d.id == P::SoundId {
                        crate::audio::BUILTIN
                    } else if kind[0] == "png" {
                        crate::art::BUILTIN
                    } else {
                        &[]
                    };
                    if !built.is_empty() {
                        ui.separator();
                        ui.label(RichText::new("Built in").color(Shades::from(ui).dim));
                        for b in built {
                            pick(ui, format!("threelua://{b}"), b);
                        }
                    }
                });
            });
            ch.then(|| Value::str(&t))
        }
        Value::Vec3(a) => {
            let mut c = a.to_array().map(|v| v as f64);
            let f = (w - sp * 2.0) / 3.0;
            let mut ch = false;
            for (i, n) in ["x ", "y ", "z "].iter().enumerate() {
                ch |= drag(ui, &mut c[i], step, f, n);
            }
            if d.id == P::Size {
                c = c.map(|v| v.max(0.05));
            }
            ch.then(|| Value::Vec3(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32)))
        }
        Value::Vec2(a) => {
            let (mut p, mut q) = (a.x as f64, a.y as f64);
            let f = (w - sp) / 2.0;
            let ch = drag(ui, &mut p, if d.id == P::AnchorPoint { 0.01 } else { step }, f, "x ") | drag(ui, &mut q, if d.id == P::AnchorPoint { 0.01 } else { step }, f, "y ");
            ch.then(|| Value::Vec2(Vec2::new(p as f32, q as f32)))
        }
        Value::Color(c) => {
            let mut c = *c;
            let mut ch = color_button(ui, &mut c);
            // While typing, keep the text as typed.
            let id = ui.id().with(("hex", d.id as u16));
            let mut t = ui.data(|m| m.get_temp::<String>(id)).unwrap_or_else(|| hex(c));
            let r = ui.add(TextEdit::singleline(&mut t).desired_width(70.0));
            if r.changed() {
                if let Some(n) = parse_hex(&t) {
                    c = n;
                    ch = true;
                }
            }
            if r.has_focus() {
                ui.data_mut(|m| m.insert_temp(id, t));
            } else {
                ui.data_mut(|m| m.remove::<String>(id));
            }
            ch.then_some(Value::Color(c))
        }
        Value::UDim(u) => {
            let (mut a, mut b) = (u.scale as f64, u.offset as f64);
            let f = (w - sp) / 2.0;
            let ch = drag(ui, &mut a, 0.005, f, "scale ") | drag(ui, &mut b, 1.0, f, "px ");
            ch.then(|| Value::UDim(UDim::new(a as f32, b as f32)))
        }
        Value::UDim2(u) => {
            let mut c = [u.x.scale, u.x.offset, u.y.scale, u.y.offset].map(|v| v as f64);
            let mut ch = false;
            ui.vertical(|ui| {
                for (k, n) in ["x", "y"].iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(*n).color(Shades::from(ui).dim));
                        let f = (ui.available_width() - sp) / 2.0;
                        ch |= drag(ui, &mut c[k * 2], 0.005, f, "scale ");
                        ch |= drag(ui, &mut c[k * 2 + 1], 1.0, f, "px ");
                    });
                }
            });
            ch.then(|| Value::UDim2(UDim2::new(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32)))
        }
        Value::Range(a, b) => {
            let (mut p, mut q) = (*a as f64, *b as f64);
            let f = (w - sp) / 2.0;
            let (c1, c2) = (drag(ui, &mut p, 0.05, f, "min "), drag(ui, &mut q, 0.05, f, "max "));
            if c1 {
                q = q.max(p);
            }
            if c2 {
                p = p.min(q);
            }
            (c1 || c2).then_some(Value::Range(p as f32, q as f32))
        }
        Value::Enum(e) => {
            let mut item = e.item;
            ComboBox::from_id_salt(d.id as u16).selected_text(e.name()).width(w - 8.0).height(360.0).show_ui(ui, |ui| {
                for (k, n) in ENUMS[e.ty as usize].1.iter().enumerate() {
                    ui.selectable_value(&mut item, k as u8, *n);
                }
            });
            (item != e.item).then_some(Value::Enum(EnumVal { ty: e.ty, item }))
        }
        Value::Ref(r) => {
            let t = r.filter(|r| x.ed.cur.exists(*r)).map(|r| x.ed.name(r)).unwrap_or_else(|| "nil".into());
            let b = ui.add_sized(vec2(w - 34.0 - sp, 21.0), egui::Button::new(t)).on_hover_text("Click to choose, or drop an object from the Explorer");
            if let Some(n) = b.dnd_release_payload::<DragNodes>() {
                return Some(Value::Ref(n.0.first().copied()));
            }
            let mut out = None;
            Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_width(240.0);
                let id = ui.id().with("find");
                let mut q = ui.data(|m| m.get_temp::<String>(id)).unwrap_or_default();
                ui.add(TextEdit::singleline(&mut q).hint_text("Search").desired_width(f32::INFINITY));
                let l = q.to_lowercase();
                ui.data_mut(|m| m.insert_temp(id, q));
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    let mut left = 60;
                    x.ed.cur.walk(x.ed.scene, &mut |id, i| {
                        if left > 0 && i.name.to_lowercase().contains(&l) && !i.class.name.starts_with("UI") {
                            left -= 1;
                            if ui.add(egui::Button::new(format!("{}  ({})", i.name, i.class.name)).frame(false)).clicked() {
                                out = Some(Value::Ref(Some(id)));
                                ui.close();
                            }
                        }
                    });
                });
            });
            if r.is_some() && ui.small_button("x").on_hover_text("Clear").clicked() {
                return Some(Value::Ref(None));
            }
            out
        }
        Value::NumSeq(s) => {
            let mut keys: Vec<(f32, f32)> = s.to_vec();
            let (r, resp) = ui.allocate_exact_size(vec2(w - 8.0, 26.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, 4.0, ui.visuals().extreme_bg_color);
            let top = keys.iter().map(|k| k.1).fold(0.001, f32::max);
            let q = r.shrink(4.0);
            p.line(
                (0..=32).map(|i| { let t = i as f32 / 32.0; pos2(q.left() + t * q.width(), q.bottom() - sample_num(&keys, t) / top * q.height()) }).collect(),
                Stroke::new(1.5_f32, theme::ACCENT),
            );
            let mut ch = false;
            Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ch = keys_editor(ui, &mut keys, 0.0, |ui, v| {
                    let mut n = *v as f64;
                    let c = drag(ui, &mut n, 0.02, 70.0, "");
                    *v = n as f32;
                    c
                });
            });
            resp.on_hover_text("Click to edit the curve");
            ch.then(|| Value::NumSeq(Arc::new(keys)))
        }
        Value::ColorSeq(s) => {
            let mut keys: Vec<(f32, Vec3)> = s.to_vec();
            let (r, resp) = ui.allocate_exact_size(vec2(w - 8.0, 20.0), Sense::click());
            let mut m = egui::Mesh::default();
            for i in 0..=24 {
                let t = i as f32 / 24.0;
                let c = c32(sample_color(&keys, t));
                m.colored_vertex(pos2(r.left() + t * r.width(), r.top()), c);
                m.colored_vertex(pos2(r.left() + t * r.width(), r.bottom()), c);
                if i > 0 {
                    let b = i * 2;
                    m.add_triangle(b - 2, b - 1, b);
                    m.add_triangle(b - 1, b, b + 1);
                }
            }
            ui.painter().add(m);
            let mut ch = false;
            Popup::menu(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ch = keys_editor(ui, &mut keys, Vec3::ONE, color_button);
            });
            resp.on_hover_text("Click to edit the colours");
            ch.then(|| Value::ColorSeq(Arc::new(keys)))
        }
        Value::CFrame(_) => None,
    }
}
fn keys_editor<T: Copy>(ui: &mut Ui, keys: &mut Vec<(f32, T)>, new: T, mut edit: impl FnMut(&mut Ui, &mut T) -> bool) -> bool {
    ui.set_width(210.0);
    let mut ch = false;
    let n = keys.len();
    let mut del = None;
    for i in 0..n {
        ui.horizontal(|ui| {
            let (lo, hi) = (if i == 0 { 0.0 } else { keys[i - 1].0 }, if i + 1 == n { 1.0 } else { keys[i + 1].0 });
            let ends = i == 0 || i + 1 == n;
            ui.add_enabled_ui(!ends, |ui| {
                ch |= ui.add_sized(vec2(70.0, 21.0), DragValue::new(&mut keys[i].0).speed(0.005).range(lo..=hi).prefix("at ").max_decimals(2)).changed();
            });
            ch |= edit(ui, &mut keys[i].1);
            if !ends && ui.small_button("x").clicked() {
                del = Some(i);
            }
        });
    }
    if let Some(d) = del {
        keys.remove(d);
        ch = true;
    }
    if n < 12 && ui.button("Add key").clicked() {
        let (a, b) = (keys[n - 2].0, keys[n - 1].0);
        keys.insert(n - 1, ((a + b) * 0.5, new));
        ch = true;
    }
    ch
}

impl Editor {
    pub(super) fn properties(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::header(ui, "Properties", |_| {});
        let sel = self.sel.clone();
        let Some(first) = sel.last().copied().filter(|f| self.cur.exists(*f)) else {
            ui.add_space(26.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Select an object to see its properties").color(Shades::from(ui).dim));
            });
            return;
        };
        let inst = self.cur.get(first).unwrap().clone();
        let c = inst.class;
        let s = Shades::from(ui);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                theme::class_icon(ui.painter(), r.shrink(1.0), c, &s);
                let t = if sel.len() > 1 { format!("{} objects", sel.len()) } else { c.name.to_string() };
                ui.label(RichText::new(t).font(theme::bold(14.0))).on_hover_text(c.doc.replace('`', ""));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if c.is_a("Animation") && !self.playing() && ui.button("Edit keyframes").clicked() {
                        self.open_animation(first);
                    }
                    if c.is_a("LuaSourceContainer") && ui.button("Edit script").clicked() {
                        self.open_script(first, None);
                    }
                });
            });
            ui.add(TextEdit::singleline(&mut self.vp.prop_filter).hint_text("Filter properties").desired_width(f32::INFINITY));
        });
        let assets = if c.props.iter().any(|p| asset_kind(p.id).is_some()) { self.asset_list() } else { vec![] };
        let mut change: Option<(P, Value, Value)> = None;
        let filter = self.vp.prop_filter.to_lowercase();
        ScrollArea::vertical().auto_shrink(false).id_salt(("props", c.name)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            if sel.len() == 1 && filter.is_empty() {
                self.name_row(ui, first, &inst.name);
            }
            if inst.is_a("GuiObject") && filter.is_empty() {
                self.ui_tools(ui);
            }
            let mut cats: Vec<&str> = vec![];
            for p in &c.props {
                if !cats.contains(&p.category) {
                    cats.push(p.category);
                }
            }
            for cat in cats {
                let list: Vec<&PropDef> = c
                    .props
                    .iter()
                    .map(|p| &**p)
                    .filter(|p| p.category == cat && !matches!(p.id, P::Source | P::Tracks | P::ActiveScene | P::LocalPlayer))
                    .filter(|p| p.id.name().to_lowercase().contains(&filter))
                    .filter(|p| sel.iter().all(|i| self.cur.get(*i).is_some_and(|i| i.class.slot(p.id).is_some())))
                    .collect();
                if list.is_empty() {
                    continue;
                }
                section(ui, cat, |ui| {
                    for d in list {
                        let v = inst.get(d.id).clone();
                        let x = Ctx { ed: self, assets: &assets };
                        prop_row(ui, d.id.name(), d.doc, |ui| {
                            let r = ui.scope(|ui| widget(ui, x, d, &v));
                            if let Some(n) = r.inner {
                                change = Some((d.id, v.clone(), n));
                            }
                        })
                        .context_menu(|ui| {
                            if ui.button("Reset to default").clicked() {
                                change = Some((d.id, Value::Nil, d.default.clone()));
                                ui.close();
                            }
                        });
                    }
                });
            }
            if sel.len() == 1 && filter.is_empty() {
                self.attributes(ui, first);
                self.tag_list(ui, first);
            }
            ui.add_space(20.0);
        });
        if let Some((p, old, new)) = change {
            self.mark(&format!("prop {}", p.name()));
            for i in sel {
                let Some(t) = self.cur.get(i).and_then(|x| x.try_get(p)).cloned() else { continue };
                let v = if i == first { new.clone() } else { carry(&old, &new, &t) };
                self.set(i, p, v);
            }
        }
    }
    fn name_row(&mut self, ui: &mut Ui, id: Id, name: &str) {
        ui.add_space(2.0);
        prop_row(ui, "Name", "How scripts and paths refer to this object.", |ui| {
            let key = ui.id().with(("name", id.to_u64()));
            let mut t = ui.data(|m| m.get_temp::<String>(key)).unwrap_or_else(|| name.to_string());
            let e = TextEdit::singleline(&mut t).desired_width(ui.available_width() - 8.0);
            let r = ui.add_enabled(!self.is_fixed(id), e);
            if r.has_focus() {
                ui.data_mut(|m| m.insert_temp(key, t));
            } else if r.lost_focus() {
                ui.data_mut(|m| m.remove::<String>(key));
                if !t.trim().is_empty() && t.trim() != name {
                    self.mark("");
                    self.set(id, P::Name, Value::str(t.trim()));
                }
            }
        });
    }

    /// Roblox-Studio-style helpers for interface layout.
    fn ui_tools(&mut self, ui: &mut Ui) {
        section(ui, "Layout tools", |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 2, bottom: 4 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    // A nine-dot pad: pins the object to that corner, edge or the centre.
                    let (r, resp) = ui.allocate_exact_size(vec2(78.0, 54.0), Sense::click());
                    let s = Shades::from(ui);
                    ui.painter().rect_filled(r, 4.0, s.field);
                    let hover = resp.hover_pos();
                    for k in 0..9 {
                        let a = vec2((k % 3) as f32 * 0.5, (k / 3) as f32 * 0.5);
                        let c = r.min + vec2(11.0, 10.0) + a * vec2(56.0, 34.0);
                        let over = hover.is_some_and(|h| (h - c).length() < 9.0);
                        ui.painter().rect_filled(Rect::from_center_size(c, vec2(12.0, 8.0)), 2.0, if over { theme::ACCENT } else { s.dim.gamma_multiply(0.6) });
                        if over && resp.clicked() {
                            self.pin(Vec2::new(a.x, a.y));
                        }
                    }
                    resp.on_hover_text("Pin to a corner, an edge or the centre. Anchor and position are set together.");
                    ui.vertical(|ui| {
                        let w = (ui.available_width() - 6.0) * 0.5;
                        let b = |ui: &mut Ui, t: &str, tip: &str| ui.add_sized(vec2(w, 24.0), egui::Button::new(t)).on_hover_text(tip).clicked();
                        ui.horizontal(|ui| {
                            if b(ui, "To Scale", "Turns pixels into a share of the parent, so it fits every screen") {
                                self.convert(true);
                            }
                            if b(ui, "To Offset", "Turns shares into fixed pixels") {
                                self.convert(false);
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if b(ui, "Keep ratio", "Adds a UIAspectRatioConstraint with the current proportions") {
                                self.keep_ratio();
                            }
                            if b(ui, "Fill parent", "Stretches it over the whole parent") {
                                self.mark("");
                                for i in self.sel.clone() {
                                    self.set(i, P::AnchorPoint, Value::Vec2(Vec2::ZERO));
                                    self.set(i, P::Position, Value::UDim2(UDim2::default()));
                                    self.set(i, P::Size, Value::UDim2(UDim2::new(1.0, 0.0, 1.0, 0.0)));
                                }
                            }
                        });
                    });
                });
            });
        });
    }
    fn gui_sel(&self) -> Vec<Id> {
        self.sel.iter().copied().filter(|i| self.cur.get(*i).is_some_and(|i| i.is_a("GuiObject"))).collect()
    }
    /// Parent size in the units Offset uses.
    fn parent_px(&self, id: Id) -> Option<Vec2> {
        let n = self.vp.nodes.iter().find(|n| n.id == id)?;
        Some(n.parent_rect.size / n.scale.max(1e-4))
    }
    pub fn convert(&mut self, to_scale: bool) {
        self.mark("");
        let mut missed = false;
        for i in self.gui_sel() {
            let Some(pp) = self.parent_px(i).filter(|p| p.x > 0.0 && p.y > 0.0) else {
                missed = true;
                continue;
            };
            for p in [P::Position, P::Size] {
                let u = self.cur.get(i).unwrap().udim2(p);
                let one = |u: UDim, s: f32| {
                    if to_scale {
                        UDim::new(((u.scale + u.offset / s) * 10000.0).round() / 10000.0, 0.0)
                    } else {
                        UDim::new(0.0, (u.offset + u.scale * s).round())
                    }
                };
                self.set(i, p, Value::UDim2(UDim2 { x: one(u.x, pp.x), y: one(u.y, pp.y) }));
            }
        }
        if missed {
            self.toast("Only interface that is visible in the open scene can be converted");
        }
    }
    pub fn pin(&mut self, a: Vec2) {
        self.mark("");
        for i in self.gui_sel() {
            self.set(i, P::AnchorPoint, Value::Vec2(a));
            self.set(i, P::Position, Value::UDim2(UDim2::new(a.x, 0.0, a.y, 0.0)));
        }
    }
    pub fn keep_ratio(&mut self) {
        self.mark("");
        for i in self.gui_sel() {
            let Some(r) = self.vp.nodes.iter().find(|n| n.id == i).map(|n| n.rect.size) else { continue };
            let c = self.cur.find_class(i, "UIAspectRatioConstraint").unwrap_or_else(|| self.cur.add("UIAspectRatioConstraint", "UIAspectRatioConstraint", i));
            self.set(c, P::AspectRatio, Value::Num(((r.x / r.y.max(1.0)) as f64 * 1000.0).round() / 1000.0));
        }
    }

    fn attributes(&mut self, ui: &mut Ui, id: Id) {
        let attrs: Vec<(String, Value)> = self.cur.get(id).unwrap().attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut set: Option<(String, Value)> = None;
        section(ui, "Attributes", |ui| {
            for (k, v) in &attrs {
                let ty = match v {
                    Value::Bool(_) => PType::Bool,
                    Value::Num(_) => PType::Num,
                    Value::Vec3(_) => PType::Vec3,
                    Value::Color(_) => PType::Color,
                    _ => PType::Str,
                };
                let d = PropDef { id: P::Value, ty, default: Value::Nil, category: "", doc: "" };
                let r = prop_row(ui, k, "Read it in Lua with :GetAttribute(). Right-click to remove.", |ui| {
                    ui.push_id(k, |ui| {
                        if let Some(n) = widget(ui, Ctx { ed: self, assets: &[] }, &d, v) {
                            set = Some((k.clone(), n));
                        }
                    });
                });
                r.context_menu(|ui| {
                    if ui.button("Remove attribute").clicked() {
                        set = Some((k.clone(), Value::Nil));
                        ui.close();
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let b = ui.button("Add attribute");
                Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    let key = ui.id().with("new attr");
                    let mut n = ui.data(|m| m.get_temp::<String>(key)).unwrap_or_default();
                    ui.add(TextEdit::singleline(&mut n).hint_text("Name").desired_width(150.0));
                    let ok = !n.trim().is_empty() && !attrs.iter().any(|a| a.0 == n.trim());
                    ui.add_enabled_ui(ok, |ui| {
                        for (t, v) in [
                            ("Number", Value::Num(0.0)),
                            ("Text", Value::str("")),
                            ("True or false", Value::Bool(false)),
                            ("Vector3", Value::Vec3(Vec3::ZERO)),
                            ("Color3", Value::Color(Vec3::ONE)),
                        ] {
                            if ui.button(t).clicked() {
                                set = Some((n.trim().to_string(), v));
                                n.clear();
                                ui.close();
                            }
                        }
                    });
                    ui.data_mut(|m| m.insert_temp(key, n));
                });
            });
        });
        if let Some((k, v)) = set {
            self.mark(&format!("attr {k}"));
            self.cur.set_attr(id, &k, v);
        }
    }
    fn tag_list(&mut self, ui: &mut Ui, id: Id) {
        let mut tags = self.cur.get(id).unwrap().tags.clone();
        let before = tags.len();
        section(ui, "Tags", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                let mut del = None;
                for (k, t) in tags.iter().enumerate() {
                    if ui.button(format!("{t}  x")).on_hover_text("Click to remove").clicked() {
                        del = Some(k);
                    }
                }
                if let Some(d) = del {
                    tags.remove(d);
                }
                let key = ui.id().with("new tag");
                let mut n = ui.data(|m| m.get_temp::<String>(key)).unwrap_or_default();
                let r = ui.add(TextEdit::singleline(&mut n).hint_text("Add tag, press Enter").desired_width(140.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !n.trim().is_empty() {
                    if !tags.iter().any(|t| t == n.trim()) {
                        tags.push(n.trim().to_string());
                    }
                    n.clear();
                }
                ui.data_mut(|m| m.insert_temp(key, n));
            });
        });
        if tags.len() != before {
            self.mark("");
            if let Some(i) = self.cur.get_mut(id) {
                i.tags = tags;
            }
        }
    }
}
fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let s = Shades::from(ui);
    let id = ui.make_persistent_id(("section", title));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, true));
    ui.add_space(3.0);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
    ui.painter().rect_filled(r, 0.0, s.header);
    let c = pos2(r.left() + 13.0, r.center().y);
    let t = if open { [vec2(-3.5, -2.0), vec2(0.0, 2.0), vec2(3.5, -2.0)] } else { [vec2(-2.0, -3.5), vec2(2.0, 0.0), vec2(-2.0, 3.5)] };
    ui.painter().line(t.iter().map(|o| c + *o).collect(), Stroke::new(1.5_f32, s.dim));
    ui.painter().text(pos2(r.left() + 24.0, r.center().y), egui::Align2::LEFT_CENTER, title, theme::bold(12.0), s.text);
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if open {
        ui.add_space(3.0);
        body(ui);
    }
}
fn prop_row(ui: &mut Ui, name: &str, doc: &str, add: impl FnOnce(&mut Ui)) -> egui::Response {
    ui.horizontal_top(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(LABEL, 22.0), Sense::click());
        let s = Shades::from(ui);
        let font = egui::FontId::proportional(12.5);
        let g = egui::WidgetText::from(RichText::new(name).font(font).color(s.text)).into_galley(ui, Some(egui::TextWrapMode::Truncate), LABEL - 12.0, egui::TextStyle::Body);
        ui.painter().galley(pos2(r.left() + 12.0, r.center().y - g.size().y * 0.5), g, s.text);
        ui.add_space(-2.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width() - 6.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            add(ui);
        });
        if doc.is_empty() {
            resp
        } else {
            resp.on_hover_text(doc.replace('`', ""))
        }
    })
    .inner
}
