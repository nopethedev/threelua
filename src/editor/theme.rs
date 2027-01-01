//! Colours, fonts and the small drawn icons of the editor.
use crate::schema::ClassDef;
use egui::{pos2, vec2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(238, 180, 76);
pub const GREEN: Color32 = Color32::from_rgb(104, 184, 120);
pub const RED: Color32 = Color32::from_rgb(222, 98, 86);
pub const BLUE: Color32 = Color32::from_rgb(96, 158, 210);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
pub fn fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let mut add = |n: &str, b: &'static [u8]| {
        f.font_data.insert(n.into(), Arc::new(FontData::from_static(b)));
    };
    add("inter", include_bytes!("../../assets/fonts/Inter_400Regular.ttf"));
    add("inter-semi", include_bytes!("../../assets/fonts/Inter_600SemiBold.ttf"));
    add("jetbrains", include_bytes!("../../assets/fonts/JetBrainsMono_400Regular.ttf"));
    let fallback = f.families[&FontFamily::Proportional].clone();
    let fam = |first: &str| [vec![first.to_string()], fallback.clone()].concat();
    f.families.insert(FontFamily::Proportional, fam("inter"));
    f.families.insert(FontFamily::Monospace, fam("jetbrains"));
    f.families.insert(FontFamily::Name("bold".into()), fam("inter-semi"));
    ctx.set_fonts(f);
}

/// Shades that egui's style has no slot for.
#[derive(Clone, Copy)]
pub struct Shades {
    pub dark: bool,
    pub header: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub field: Color32,
    pub panel: Color32,
    pub select: Color32,
}
impl Shades {
    pub fn of(dark: bool) -> Shades {
        let g = Color32::from_rgb;
        if dark {
            Shades {
                dark,
                header: g(50, 51, 52),
                line: g(28, 29, 30),
                text: g(219, 219, 216),
                dim: g(146, 147, 146),
                field: g(31, 32, 33),
                panel: g(42, 43, 44),
                select: g(84, 72, 45),
            }
        } else {
            Shades {
                dark,
                header: g(226, 226, 222),
                line: g(200, 200, 195),
                text: g(38, 40, 42),
                dim: g(108, 110, 112),
                field: g(255, 255, 254),
                panel: g(240, 240, 237),
                select: g(250, 224, 170),
            }
        }
    }
    pub fn from(ui: &egui::Ui) -> Shades {
        Self::of(ui.visuals().dark_mode)
    }
}
pub fn apply(ctx: &egui::Context, dark: bool) {
    let s = Shades::of(dark);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = s.panel;
    v.window_fill = s.panel;
    v.extreme_bg_color = s.field;
    v.text_edit_bg_color = Some(s.field);
    v.code_bg_color = s.field;
    v.faint_bg_color = if dark { Color32::from_rgb(46, 47, 48) } else { Color32::from_rgb(232, 232, 228) };
    v.window_stroke = Stroke::new(1.0_f32, s.line);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.selection.bg_fill = s.select;
    v.selection.stroke = Stroke::new(1.0_f32, if dark { ACCENT } else { s.text });
    v.hyperlink_color = if dark { ACCENT } else { Color32::from_rgb(160, 100, 10) };
    v.override_text_color = None;
    v.striped = false;
    v.indent_has_left_vline = false;
    v.warn_fg_color = if dark { ACCENT } else { Color32::from_rgb(160, 100, 10) };
    v.error_fg_color = RED;
    let r = CornerRadius::same(5);
    let (idle, hover, press) = if dark {
        (Color32::from_rgb(58, 59, 60), Color32::from_rgb(70, 71, 72), Color32::from_rgb(82, 83, 84))
    } else {
        (Color32::from_rgb(224, 224, 219), Color32::from_rgb(212, 212, 206), Color32::from_rgb(198, 198, 192))
    };
    for (w, bg, fg) in [
        (&mut v.widgets.noninteractive, s.panel, s.text),
        (&mut v.widgets.inactive, idle, s.text),
        (&mut v.widgets.hovered, hover, s.text),
        (&mut v.widgets.active, press, s.text),
        (&mut v.widgets.open, hover, s.text),
    ] {
        w.corner_radius = r;
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0_f32, fg);
        w.expansion = 0.0;
    }
    // Check boxes and slider rails use bg_fill, buttons weak_bg_fill.
    v.widgets.inactive.bg_fill = if dark { Color32::from_rgb(78, 79, 80) } else { Color32::from_rgb(200, 200, 194) };
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, s.line);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|st| {
        st.visuals = v.clone();
        st.spacing.item_spacing = vec2(6.0, 4.0);
        st.spacing.button_padding = vec2(8.0, 3.0);
        st.spacing.interact_size = vec2(30.0, 22.0);
        st.spacing.scroll = egui::style::ScrollStyle::solid();
        st.spacing.scroll.bar_width = 8.0;
        st.interaction.tooltip_delay = 0.45;
        st.text_styles = [
            (egui::TextStyle::Small, FontId::proportional(11.0)),
            (egui::TextStyle::Body, FontId::proportional(13.0)),
            (egui::TextStyle::Button, FontId::proportional(13.0)),
            (egui::TextStyle::Heading, bold(18.0)),
            (egui::TextStyle::Monospace, mono(13.0)),
        ]
        .into();
    });
}

/// A 16 px icon for a class, drawn with lines so it stays sharp at every scale.
pub fn class_icon(p: &Painter, r: Rect, class: &ClassDef, s: &Shades) {
    let c = r.center();
    let u = r.width() / 16.0;
    let at = |x: f32, y: f32| c + vec2(x, y) * u;
    let st = |col: Color32| Stroke::new(1.4 * u, col);
    let line = |pts: &[Pos2], col| {
        p.add(Shape::line(pts.to_vec(), st(col)));
    };
    let n = class.name;
    let gold = if s.dark { ACCENT } else { Color32::from_rgb(190, 122, 20) };
    if class.is_a("LuaSourceContainer") {
        let col = if n == "ModuleScript" { BLUE } else { gold };
        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 13.0) * u), 1.5 * u, st(col), egui::StrokeKind::Middle);
        for (y, w) in [(-3.0, 5.0), (0.0, 3.5), (3.0, 5.0)] {
            line(&[at(-2.5, y), at(-2.5 + w, y)], col);
        }
    } else if class.is_a("BasePart") {
        let col = BLUE;
        line(&[at(0.0, -6.0), at(5.5, -3.0), at(5.5, 3.5), at(0.0, 6.5), at(-5.5, 3.5), at(-5.5, -3.0), at(0.0, -6.0)], col);
        line(&[at(-5.5, -3.0), at(0.0, 0.0), at(5.5, -3.0)], col);
        line(&[at(0.0, 0.0), at(0.0, 6.5)], col);
    } else if class.is_a("Light") || n == "Lighting" {
        p.circle_stroke(c, 3.0 * u, st(gold));
        for i in 0..8 {
            let d = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
            line(&[c + d * 4.8 * u, c + d * 6.6 * u], gold);
        }
    } else if class.is_a("GuiObject") || class.is_a("LayerCollector") {
        let col = GREEN;
        p.rect_stroke(Rect::from_center_size(c, vec2(13.0, 10.0) * u), 1.5 * u, st(col), egui::StrokeKind::Middle);
        if n.contains("Text") {
            line(&[at(-2.5, -2.0), at(2.5, -2.0)], col);
            line(&[at(0.0, -2.0), at(0.0, 2.5)], col);
        } else if n.contains("Image") {
            line(&[at(-4.0, 2.5), at(-1.0, -1.0), at(1.0, 1.0), at(2.5, -0.5), at(4.5, 2.5)], col);
        } else if class.is_a("LayerCollector") {
            line(&[at(-6.0, -2.0), at(6.0, -2.0)], col);
        }
    } else if n.starts_with("UI") {
        line(&[at(-5.0, 5.0), at(-5.0, -1.0)], GREEN);
        p.add(Shape::line((0..=6).map(|i| c + (vec2(-1.0, -1.0) + egui::Vec2::angled(std::f32::consts::PI + i as f32 * 0.2618) * 4.0) * u).collect(), st(GREEN)));
        line(&[at(-1.0, -5.0), at(5.0, -5.0)], GREEN);
    } else if class.is_a("Scene") {
        line(&[at(-6.0, 5.0), at(-2.0, -2.0), at(1.0, 2.0), at(3.0, -0.5), at(6.5, 5.0), at(-6.0, 5.0)], gold);
        p.circle_stroke(at(3.0, -4.5), 1.6 * u, st(gold));
    } else if n == "Folder" || n == "Scenes" || n == "Storage" || n == "Global" || n == "Players" {
        line(&[at(-6.0, 5.0), at(-6.0, -4.0), at(-2.0, -4.0), at(-0.5, -2.0), at(6.0, -2.0), at(6.0, 5.0), at(-6.0, 5.0)], s.dim);
    } else if n == "Model" {
        for (x, y) in [(-3.2, -3.2), (3.2, -3.2), (-3.2, 3.2), (3.2, 3.2)] {
            p.rect_stroke(Rect::from_center_size(at(x, y), vec2(4.6, 4.6) * u), u, st(BLUE), egui::StrokeKind::Middle);
        }
    } else if n == "Camera" {
        p.rect_stroke(Rect::from_min_max(at(-6.5, -3.5), at(2.5, 4.0)), 1.5 * u, st(s.dim), egui::StrokeKind::Middle);
        line(&[at(2.5, -0.5), at(6.5, -3.0), at(6.5, 3.5), at(2.5, 1.0)], s.dim);
    } else if n == "Sound" {
        line(&[at(-5.5, -2.0), at(-2.5, -2.0), at(1.0, -5.0), at(1.0, 5.0), at(-2.5, 2.0), at(-5.5, 2.0), at(-5.5, -2.0)], s.dim);
        line(&[at(4.0, -3.0), at(5.3, 0.0), at(4.0, 3.0)], s.dim);
    } else if n == "Animation" {
        line(&[at(-6.0, 4.5), at(6.0, 4.5)], s.dim);
        for (x, y) in [(-3.5, 0.5), (3.0, -3.0)] {
            p.add(egui::Shape::convex_polygon(vec![at(x, y - 3.2), at(x + 3.2, y), at(x, y + 3.2), at(x - 3.2, y)], gold, egui::Stroke::NONE));
        }
    } else if n == "ParticleEmitter" {
        for (x, y, r) in [(0.0, 4.0, 1.5), (-3.5, 0.0, 1.2), (3.0, -0.5, 1.6), (-0.5, -4.5, 1.1)] {
            p.circle_filled(at(x, y), r * u, gold);
        }
    } else if matches!(n, "Decal" | "Texture" | "SurfaceAppearance" | "Sky") {
        p.rect_stroke(Rect::from_center_size(c, vec2(12.0, 12.0) * u), 1.5 * u, st(BLUE), egui::StrokeKind::Middle);
        line(&[at(-4.5, 4.0), at(-1.0, -0.5), at(1.5, 2.0), at(3.0, 0.5), at(4.8, 3.0)], BLUE);
        p.circle_filled(at(2.5, -3.0), 1.3 * u, BLUE);
    } else if n == "Humanoid" {
        p.circle_stroke(at(0.0, -3.5), 2.4 * u, st(GREEN));
        line(&[at(-4.5, 6.0), at(-3.5, 1.5), at(3.5, 1.5), at(4.5, 6.0)], GREEN);
    } else {
        p.circle_stroke(c, 4.0 * u, st(s.dim));
        p.circle_filled(c, 1.3 * u, s.dim);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Select,
    Move,
    Rotate,
    Scale,
    Play,
    Pause,
    Stop,
    Plus,
    Close,
    Undo,
    Redo,
    Save,
    Magnet,
    Ui,
    Grid,
    Record,
    /// Back to the start.
    Start,
}
pub fn glyph(p: &Painter, r: Rect, g: Glyph, col: Color32) {
    let c = r.center();
    let u = r.width().min(r.height()) / 16.0;
    let at = |x: f32, y: f32| c + vec2(x, y) * u;
    let st = Stroke::new(1.5 * u, col);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), st));
    };
    let fill = |pts: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(pts.iter().map(|(x, y)| at(*x, *y)).collect(), col, Stroke::NONE));
    };
    let arc = |a0: f32, a1: f32, r: f32| {
        p.add(Shape::line((0..=18).map(|i| c + egui::Vec2::angled(a0 + (a1 - a0) * i as f32 / 18.0) * r * u).collect(), st));
    };
    match g {
        Glyph::Select => {
            fill(&[(-4.0, -6.5), (-4.0, 5.0), (-0.6, 2.0)]);
            fill(&[(-4.0, -6.5), (-0.6, 2.0), (4.6, 1.6)]);
            line(&[(-0.6, 1.5), (2.0, 6.5)]);
        }
        Glyph::Move => {
            line(&[(-6.0, 0.0), (6.0, 0.0)]);
            line(&[(0.0, -6.0), (0.0, 6.0)]);
            for (x, y) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                fill(&[(x * 7.5, y * 7.5), (x * 4.5 + y * 2.5, y * 4.5 + x * 2.5), (x * 4.5 - y * 2.5, y * 4.5 - x * 2.5)]);
            }
        }
        Glyph::Rotate => {
            arc(-0.6, 4.6, 5.5);
            fill(&[(7.6, -3.0), (2.2, -3.6), (5.6, 1.0)]);
        }
        Glyph::Scale => {
            line(&[(-6.0, 1.0), (-6.0, 6.0), (-1.0, 6.0)]);
            line(&[(6.0, -1.0), (6.0, -6.0), (1.0, -6.0)]);
            line(&[(-5.5, 5.5), (5.5, -5.5)]);
        }
        Glyph::Record => {
            p.circle_filled(c, 5.5 * u, col);
        }
        Glyph::Start => {
            fill(&[(5.5, -5.5), (5.5, 5.5), (-3.0, 0.0)]);
            line(&[(-5.0, -5.5), (-5.0, 5.5)]);
        }
        Glyph::Play => fill(&[(-4.0, -6.0), (6.0, 0.0), (-4.0, 6.0)]),
        Glyph::Pause => {
            p.rect_filled(Rect::from_min_max(at(-4.5, -5.5), at(-1.2, 5.5)), u, col);
            p.rect_filled(Rect::from_min_max(at(1.2, -5.5), at(4.5, 5.5)), u, col);
        }
        Glyph::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(10.0, 10.0) * u), 1.5 * u, col);
        }
        Glyph::Plus => {
            line(&[(-4.5, 0.0), (4.5, 0.0)]);
            line(&[(0.0, -4.5), (0.0, 4.5)]);
        }
        Glyph::Close => {
            line(&[(-3.2, -3.2), (3.2, 3.2)]);
            line(&[(-3.2, 3.2), (3.2, -3.2)]);
        }
        Glyph::Undo | Glyph::Redo => {
            let m = if g == Glyph::Undo { 1.0 } else { -1.0 };
            line(&[(-5.0 * m, -2.0), (2.5 * m, -2.0), (5.5 * m, 1.0), (5.5 * m, 2.5), (2.5 * m, 5.0), (-2.0 * m, 5.0)]);
            line(&[(-2.0 * m, -5.5), (-5.5 * m, -2.0), (-2.0 * m, 1.5)]);
        }
        Glyph::Save => {
            line(&[(-5.5, -5.5), (3.5, -5.5), (5.5, -3.5), (5.5, 5.5), (-5.5, 5.5), (-5.5, -5.5)]);
            line(&[(-2.5, -5.5), (-2.5, -2.0), (2.5, -2.0), (2.5, -5.5)]);
            line(&[(-3.0, 5.5), (-3.0, 1.5), (3.0, 1.5), (3.0, 5.5)]);
        }
        Glyph::Magnet => {
            arc(0.0, std::f32::consts::PI, 4.5);
            line(&[(-4.5, 0.0), (-4.5, -5.5)]);
            line(&[(4.5, 0.0), (4.5, -5.5)]);
            line(&[(-6.2, -3.2), (-2.8, -3.2)]);
            line(&[(2.8, -3.2), (6.2, -3.2)]);
        }
        Glyph::Ui => {
            p.rect_stroke(Rect::from_center_size(c, vec2(13.0, 10.0) * u), 1.5 * u, st, egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(at(-3.5, 0.5), at(3.5, 3.0)), u, col);
        }
        Glyph::Grid => {
            for v in [-4.0, 0.0, 4.0] {
                line(&[(-6.0, v), (6.0, v)]);
                line(&[(v, -6.0), (v, 6.0)]);
            }
        }
    }
}
/// Square button with a glyph, highlighted while `on`.
pub fn glyph_button(ui: &mut egui::Ui, g: Glyph, on: bool, col: Option<Color32>, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 26.0), egui::Sense::click());
    let s = Shades::from(ui);
    let enabled = ui.is_enabled();
    let bg = if on {
        Some(s.select)
    } else if resp.hovered() && enabled {
        Some(ui.visuals().widgets.hovered.bg_fill)
    } else {
        None
    };
    if let Some(b) = bg {
        ui.painter().rect_filled(r, 5.0, b);
    }
    let c = col.unwrap_or(if on && s.dark { ACCENT } else { s.text });
    let c = if enabled { c } else { c.gamma_multiply(0.35) };
    glyph(ui.painter(), Rect::from_center_size(r.center(), vec2(15.0, 15.0)), g, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
    resp.on_hover_text(tip)
}
/// Title strip of a panel.
pub fn header(ui: &mut egui::Ui, title: &str, right: impl FnOnce(&mut egui::Ui)) {
    let s = Shades::from(ui);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 27.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, s.header);
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), egui::Align2::LEFT_CENTER, title, bold(12.5), s.text);
    let mut ch = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 1.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    right(&mut ch);
}
