use eframe::egui::*;
use quxia_core::ColorScheme;
use std::cell::Cell;
use std::sync::Arc;

// All dimensions use egui points; keep small icons and Chinese text readable at fractional DPI.

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    panel: Color32,
    raised: Color32,
    line: Color32,
    text: Color32,
    sub: Color32,
    dim: Color32,
    mint: Color32,
    on_mint: Color32,
    active: Color32,
    selected: Color32,
    danger: Color32,
    edge: Color32,
}

const DARK: Palette = Palette {
    bg: Color32::from_rgb(16, 20, 22),
    panel: Color32::from_rgb(25, 31, 34),
    raised: Color32::from_rgb(34, 42, 45),
    line: Color32::from_rgb(46, 54, 57),
    text: Color32::from_rgb(241, 243, 238),
    sub: Color32::from_rgb(162, 175, 173),
    dim: Color32::from_rgb(131, 146, 146),
    mint: Color32::from_rgb(114, 226, 186),
    on_mint: Color32::from_rgb(16, 20, 22),
    active: Color32::from_rgb(34, 60, 55),
    selected: Color32::from_rgb(43, 61, 73),
    danger: Color32::from_rgb(255, 142, 132),
    edge: Color32::from_rgba_unmultiplied_const(255, 255, 255, 18),
};

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(236, 240, 238),
    panel: Color32::from_rgb(248, 250, 249),
    raised: Color32::from_rgb(226, 232, 229),
    line: Color32::from_rgb(206, 214, 211),
    text: Color32::from_rgb(28, 36, 34),
    sub: Color32::from_rgb(78, 96, 92),
    dim: Color32::from_rgb(118, 132, 128),
    // 浅底不用青绿色，青色发旧。改成偏嫩的清新绿，色块上的符号用 on_mint。
    mint: Color32::from_rgb(64, 216, 134),
    on_mint: Color32::from_rgb(28, 36, 34),
    active: Color32::from_rgb(222, 251, 236),
    selected: Color32::from_rgb(214, 226, 236),
    danger: Color32::from_rgb(176, 48, 40),
    edge: Color32::from_rgba_unmultiplied_const(0, 0, 0, 36),
};

// 唱片本体保持深色，浅色界面里才仍然看得出是一张唱片。
const DISC: Color32 = Color32::from_rgb(16, 20, 22);

thread_local! {
    static CURRENT: Cell<Palette> = Cell::new(DARK);
}

fn current() -> Palette {
    CURRENT.with(Cell::get)
}

pub fn bg() -> Color32 {
    current().bg
}
pub fn panel() -> Color32 {
    current().panel
}
pub fn raised() -> Color32 {
    current().raised
}
pub fn line() -> Color32 {
    current().line
}
pub fn ink() -> Color32 {
    current().text
}
pub fn muted() -> Color32 {
    current().sub
}
pub fn dim() -> Color32 {
    current().dim
}
pub fn mint() -> Color32 {
    current().mint
}
pub fn on_mint() -> Color32 {
    current().on_mint
}
pub fn active_fill() -> Color32 {
    current().active
}
pub fn selected_fill() -> Color32 {
    current().selected
}
pub fn danger() -> Color32 {
    current().danger
}

pub fn apply(ctx: &Context, scheme: ColorScheme) {
    let palette = match scheme {
        ColorScheme::Dark => DARK,
        ColorScheme::Light => LIGHT,
    };
    CURRENT.with(|cell| cell.set(palette));
    let mut visuals = match scheme {
        ColorScheme::Dark => Visuals::dark(),
        ColorScheme::Light => Visuals::light(),
    };
    visuals.override_text_color = Some(palette.text);
    visuals.panel_fill = palette.bg;
    visuals.window_fill = palette.panel;
    visuals.extreme_bg_color = palette.bg;
    visuals.faint_bg_color = palette.raised;
    visuals.selection.bg_fill = palette.active;
    visuals.selection.stroke = Stroke::new(1_f32, palette.mint);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, palette.text);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1_f32, palette.text);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1_f32, palette.text);
    visuals.widgets.active.fg_stroke = Stroke::new(1_f32, palette.mint);
    visuals.widgets.hovered.weak_bg_fill = palette.line;
    visuals.widgets.inactive.weak_bg_fill = palette.raised;
    visuals.widgets.active.weak_bg_fill = palette.active;
    visuals.widgets.active.bg_stroke = Stroke::new(1_f32, palette.mint);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1_f32, palette.line);
    ctx.set_visuals(visuals);
}

pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    fonts.font_data.insert(
        "phosphor-fill".into(),
        Arc::new(egui_phosphor::Variant::Fill.font_data()),
    );
    fonts.families.insert(
        FontFamily::Name("phosphor-fill".into()),
        vec!["phosphor-fill".into()],
    );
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
    apply(ctx, ColorScheme::Dark);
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

pub fn glyph(ui: &Ui, area: Rect, content: &str, size: f32, color: Color32, fill: bool) {
    let font = if fill {
        FontId::new(size, FontFamily::Name("phosphor-fill".into()))
    } else {
        FontId::proportional(size)
    };
    ui.painter()
        .with_clip_rect(area.intersect(ui.clip_rect()))
        .text(area.center(), Align2::CENTER_CENTER, content, font, color);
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
        ui.painter().rect_filled(r, 8., line());
    }
    let color = if active {
        mint()
    } else if response.hovered() {
        ink()
    } else {
        muted()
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
        p.circle_filled(c, w * 0.41, DISC);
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
        p.circle_filled(c, w * 0.145, mint());
        p.circle_stroke(c, w * 0.109, Stroke::new(1_f32, active_fill()));
        p.circle_filled(c, w * 0.025, on_mint());
    }
    p.rect_stroke(
        r,
        radius,
        Stroke::new(1_f32, current().edge),
        StrokeKind::Inside,
    );
}
