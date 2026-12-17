use eframe::egui::*;
use std::sync::Arc;

// All dimensions use egui points; keep small icons and Chinese text readable at fractional DPI.
pub const BG: Color32 = Color32::from_rgb(16, 20, 22);
pub const PANEL: Color32 = Color32::from_rgb(25, 31, 34);
pub const RAISED: Color32 = Color32::from_rgb(34, 42, 45);
pub const LINE: Color32 = Color32::from_rgb(46, 54, 57);
pub const TEXT: Color32 = Color32::from_rgb(241, 243, 238);
pub const SUB: Color32 = Color32::from_rgb(162, 175, 173);
pub const DIM: Color32 = Color32::from_rgb(131, 146, 146);
pub const MINT: Color32 = Color32::from_rgb(114, 226, 186);
pub const ACTIVE: Color32 = Color32::from_rgb(34, 60, 55);
pub const SELECT: Color32 = Color32::from_rgb(43, 61, 73);
pub const DANGER: Color32 = Color32::from_rgb(255, 142, 132);

pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let paths = [
        ("/System/Library/Fonts/PingFang.ttc", 0),
        ("/System/Library/Fonts/STHeiti Light.ttc", 0),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 2),
        (
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            2,
        ),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 2),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
    ];
    let system = paths
        .into_iter()
        .find_map(|(path, index)| std::fs::read(path).ok().map(|bytes| (bytes, index)))
        .or_else(|| {
            let found = std::process::Command::new("fc-match")
                .args(["-f", "%{file}\n%{index}", "sans:lang=zh-cn"])
                .output()
                .ok()?;
            let output = String::from_utf8(found.stdout).ok()?;
            let (path, index) = output.split_once('\n')?;
            Some((std::fs::read(path).ok()?, index.parse().ok()?))
        });
    if let Some((bytes, index)) = system {
        let mut font = FontData::from_owned(bytes);
        font.index = index;
        fonts.font_data.insert("cjk".into(), Arc::new(font));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.get_mut(&family).unwrap().push("cjk".into());
        }
    }
    ctx.set_fonts(fonts);
    let mut v = Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = RAISED;
    v.selection.bg_fill = ACTIVE;
    v.selection.stroke = Stroke::new(1.0_f32, MINT);
    v.widgets.hovered.weak_bg_fill = LINE;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.active.weak_bg_fill = ACTIVE;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, MINT);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        s.spacing.interact_size.y = 30.;
        s.spacing.button_padding = vec2(10., 5.);
        s.spacing.item_spacing = vec2(7., 6.);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.scroll.bar_width = 6.;
    });
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w.max(0.), h.max(0.)))
}

pub fn sub(ui: &mut Ui, area: Rect, key: &str) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(key)
            .max_rect(area)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child
}

pub fn text(ui: &Ui, area: Rect, content: &str, size: f32, color: Color32) {
    if !area.is_positive() || !ui.is_rect_visible(area) {
        return;
    }
    let mut job =
        text::LayoutJob::simple_singleline(content.to_owned(), FontId::proportional(size), color);
    job.wrap = text::TextWrapping::truncate_at_width(area.width());
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(area.left(), area.center().y - galley.size().y / 2.),
        galley,
        color,
    );
}

pub fn center(ui: &Ui, area: Rect, content: &str, size: f32, color: Color32) {
    ui.painter()
        .with_clip_rect(area.intersect(ui.clip_rect()))
        .text(
            area.center(),
            Align2::CENTER_CENTER,
            content,
            FontId::proportional(size),
            color,
        );
}

pub fn icon(ui: &mut Ui, at: Pos2, glyph: &str, tip: &str, active: bool) -> bool {
    let (response, color) = icon_button(ui, at, tip, active);
    center(ui, response.rect, glyph, 19., color);
    response.clicked()
}

pub fn icon_button(ui: &mut Ui, at: Pos2, tip: &str, active: bool) -> (Response, Color32) {
    let r = Rect::from_center_size(at, Vec2::splat(32.));
    let response = ui
        .interact(r, ui.id().with(tip), Sense::click())
        .on_hover_text(tip);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 8., LINE);
    }
    let color = if active {
        MINT
    } else if response.hovered() {
        TEXT
    } else {
        SUB
    };
    (response, color)
}

pub fn duration(ms: u64) -> String {
    format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
}

// A procedural record sleeve keeps missing artwork crisp at both thumbnail and full size.
pub fn artwork(ui: &Ui, r: Rect, cover: Option<&TextureHandle>) {
    let p = ui.painter();
    let w = r.width();
    let c = r.center();
    let radius = (w * 0.065).min(14.);
    if let Some(texture) = cover {
        Image::from_texture(texture)
            .corner_radius(radius)
            .paint_at(ui, r);
    } else {
        p.rect_filled(r, radius, Color32::from_rgb(51, 93, 86));
        let clipped = p.with_clip_rect(r.intersect(p.clip_rect()));
        for (i, color) in [
            (0, [73, 126, 109]),
            (1, [93, 162, 135]),
            (2, [128, 193, 157]),
        ] {
            clipped.circle_filled(
                r.left_bottom() + vec2(-w * 0.1, w * 0.06),
                w * (1.04 - i as f32 * 0.2),
                Color32::from_rgb(color[0], color[1], color[2]),
            );
        }
        p.circle_filled(
            c + vec2(0., w * 0.025),
            w * 0.415,
            Color32::from_black_alpha(45),
        );
        p.circle_filled(c, w * 0.41, BG);
        if w > 80. {
            for i in 0..18 {
                p.circle_stroke(
                    c,
                    w * (0.174 + 0.0125 * i as f32),
                    Stroke::new(
                        0.8_f32,
                        Color32::from_white_alpha(if i % 6 == 0 { 36 } else { 18 }),
                    ),
                );
            }
            for angle in [0.45_f32, 0.45 + std::f32::consts::PI] {
                for i in -32_i32..=32 {
                    let dir = Vec2::angled(angle + i as f32 * 0.012);
                    p.line_segment(
                        [c + dir * w * 0.16, c + dir * w * 0.403],
                        Stroke::new(
                            1_f32,
                            Color32::from_white_alpha((32 - i.unsigned_abs()) as u8),
                        ),
                    );
                }
            }
        }
        p.circle_filled(c, w * 0.145, MINT);
        p.circle_stroke(c, w * 0.109, Stroke::new(1_f32, ACTIVE));
        p.circle_filled(c, w * 0.025, BG);
    }
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1_f32, Color32::from_white_alpha(18)),
        StrokeKind::Inside,
    );
}
