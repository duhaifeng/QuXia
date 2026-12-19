use super::*;
use quxia_core::ColorScheme;

impl PlayerApp {
    pub(super) fn toggle_settings(&mut self) {
        if self.settings_open {
            self.settings_open = false;
            return;
        }
        self.settings_open = true;
        self.audio_advanced = false;
        self.send(Cmd::OutputDevices);
    }

    pub(super) fn settings_button(&mut self, ui: &mut Ui, at: Pos2) {
        if icon(ui, at, ph::GEAR, "设置", self.settings_open) {
            self.toggle_settings();
        }
    }

    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        if !self.settings_open {
            return;
        }
        let area = ui.max_rect();
        let compact = area.height() < 520.;
        let padding = if area.width() < 660. { 16. } else { 28. };
        let width = (area.width() - 2. * padding).min(960.);
        let x = area.center().x - width / 2.;
        let header = if compact { 50. } else { 68. };
        let back = rect(x, (header - 32.) / 2., 78., 32.);
        let id = ui.id().with("settings-back");
        // 只在重新进入时回到页首，滚动调音时保持位置。
        let entering = ui.ctx().read_response(id).is_none();
        let response = ui
            .interact(back, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "返回"));
        ui.painter().rect_filled(
            back,
            8.,
            if response.hovered() || response.has_focus() {
                line()
            } else {
                raised()
            },
        );
        center(
            ui,
            rect(x + 8., back.top(), 24., 32.),
            ph::ARROW_LEFT,
            17.,
            ink(),
        );
        center(ui, rect(x + 32., back.top(), 36., 32.), "返回", 14., ink());
        if response.clicked() {
            self.settings_open = false;
        }
        text(ui, rect(x + 96., 0., 80., header), "设置", 22., ink());
        if width > 420. {
            ui.painter().text(
                pos2(x + width, header / 2.),
                Align2::RIGHT_CENTER,
                "调整后自动保存",
                FontId::proportional(13.),
                muted(),
            );
        }

        let body_top = header + if compact { 4. } else { 8. };
        let mut body = sub(
            ui,
            rect(x, body_top, width + 12., area.height() - body_top),
            "settings-body",
        );
        body.spacing_mut().interact_size.y = 28.;
        body.spacing_mut().scroll.dormant_handle_opacity = 0.45;
        body.spacing_mut().item_spacing = vec2(
            if width < 600. { 7. } else { 12. },
            if compact { 3. } else { 7. },
        );
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if entering {
            scroll = scroll.vertical_scroll_offset(0.);
        }

        let before_scheme = self.settings.scheme;
        let before_enrich = self.settings.auto_enrich;
        let before_audio = self.settings.audio.clone();
        let mut export = false;
        let mut import = false;
        let refresh = scroll
            .show(&mut body, |ui| {
                ui.set_width(width);
                appearance_section(ui, &mut self.settings.scheme);
                ui.add_space(if compact { 10. } else { 18. });
                library_section(
                    ui,
                    self.readonly,
                    self.metadata_busy,
                    self.metadata_note.as_deref(),
                    &mut self.settings.auto_enrich,
                    &mut export,
                    &mut import,
                );
                ui.add_space(if compact { 10. } else { 18. });
                ui.label(RichText::new("音质与音效").size(16.).strong());
                ui.colored_label(
                    muted(),
                    "预设、声音增强和输出设备。关闭音效后按原音播放，保留各项设置。",
                );
                ui.add_space(6.);
                super::audio::effects_panel(
                    ui,
                    &mut self.settings.audio.effects,
                    &mut self.audio_advanced,
                    compact,
                );
                ui.add_space(10.);
                let refresh = super::audio::output_panel(
                    ui,
                    &mut self.settings.audio,
                    &self.output_devices,
                    self.player.audio.as_ref(),
                );
                ui.add_space(18.);
                refresh
            })
            .inner;

        if self.settings.scheme != before_scheme {
            crate::theme::apply(&ui.ctx().clone(), self.settings.scheme);
            self.send(Cmd::Settings(self.settings.clone()));
        } else if self.settings.auto_enrich != before_enrich {
            self.send(Cmd::Settings(self.settings.clone()));
        }

        let audio_changed = before_audio != self.settings.audio;
        let save = !ui.input(|i| i.pointer.primary_down()) || !self.settings_open;
        if audio_changed || (self.audio_dirty && save) {
            self.audio_dirty = !save;
            self.send(Cmd::Audio {
                settings: self.settings.audio.clone(),
                save,
            });
        }
        if refresh {
            self.send(Cmd::OutputDevices);
        }
        if export {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("导出歌词、封面和标签")
                .set_file_name("曲匣元数据.zip")
                .add_filter("Zip", &["zip"])
                .save_file()
            {
                self.metadata_busy = true;
                self.send(Cmd::Export(path));
                body.ctx().request_repaint();
            }
        }
        if import {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("导入歌词、封面和标签")
                .add_filter("Zip", &["zip"])
                .pick_file()
            {
                self.metadata_busy = true;
                self.send(Cmd::Import(path));
                body.ctx().request_repaint();
            }
        }
    }
}

fn appearance_section(ui: &mut Ui, scheme: &mut ColorScheme) {
    ui.label(RichText::new("外观").size(16.).strong());
    ui.colored_label(muted(), "深色适合夜间聆听，浅色适合明亮环境。");
    ui.add_space(8.);
    ui.horizontal(|ui| {
        for (value, label, hint) in [
            (ColorScheme::Dark, "深色", "深底配薄荷绿，适合夜间"),
            (ColorScheme::Light, "浅色", "浅底配清新绿，适合白天"),
        ] {
            let selected = *scheme == value;
            let (r, response) = ui.allocate_exact_size(vec2(160., 56.), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() {
                *scheme = value;
            }
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, label)
            });
            ui.painter()
                .rect_filled(r, 9., if selected { active_fill() } else { raised() });
            if selected || response.hovered() || response.has_focus() {
                ui.painter()
                    .rect_stroke(r, 9., Stroke::new(1_f32, mint()), StrokeKind::Inside);
            }
            text(
                ui,
                rect(r.left() + 14., r.top() + 8., 120., 22.),
                label,
                15.,
                if selected { mint() } else { ink() },
            );
            text(
                ui,
                rect(r.left() + 14., r.top() + 30., 132., 20.),
                hint,
                12.,
                muted(),
            );
        }
    });
}

fn icon_button(ui: &mut Ui, glyph: &str, label: &str, enabled: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(
        vec2(32., 32.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let response = response.on_hover_text(label);
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 8., line());
    }
    let color = if !enabled {
        dim()
    } else if response.hovered() || response.has_focus() {
        ink()
    } else {
        muted()
    };
    center(ui, r, glyph, 18., color);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    enabled && response.clicked()
}

fn library_section(
    ui: &mut Ui,
    readonly: bool,
    busy: bool,
    note: Option<&str>,
    auto_enrich: &mut bool,
    export: &mut bool,
    import: &mut bool,
) {
    ui.label(RichText::new("歌词与封面").size(16.).strong());
    ui.colored_label(
        muted(),
        "导出当前曲库里的歌词、封面和标签。导入时按艺人、标题匹配，时长相差 3 秒以内算同一首，已有内容保持不变。",
    );
    ui.add_space(10.);
    ui.horizontal(|ui| {
        let waiting = "正在导出或导入";
        *export = icon_button(
            ui,
            ph::EXPORT,
            if busy {
                waiting
            } else {
                "导出歌词、封面和标签"
            },
            !busy,
        );
        *import = icon_button(
            ui,
            ph::DOWNLOAD_SIMPLE,
            if busy {
                waiting
            } else if readonly {
                "只读模式不能写回文件"
            } else {
                "按艺人、标题和时长对上曲目，只补空缺"
            },
            !busy && !readonly,
        );
    });
    if let Some(note) = note {
        ui.add_space(8.);
        ui.label(note);
    }
    ui.add_space(12.);
    let height = 40.;
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() && !readonly {
        *auto_enrich = !*auto_enrich;
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, !readonly, *auto_enrich, "自动补全")
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 7., raised());
    }
    let x = r.left() + 14.;
    text(ui, rect(x, r.top(), 86., height), "自动补全", 14., ink());
    text(
        ui,
        rect(x + 94., r.top(), r.width() - 180., height),
        if readonly {
            "只读模式不能写回文件"
        } else {
            "播放时联网补全缺失的封面、标签和歌词"
        },
        13.,
        muted(),
    );
    let track = rect(r.right() - 52., r.center().y - 10., 38., 20.);
    let on = *auto_enrich && !readonly;
    ui.painter()
        .rect_filled(track, 10., if on { mint() } else { dim() });
    let t = ui.ctx().animate_bool(response.id, on);
    ui.painter().circle_filled(
        pos2(track.left() + 10. + t * 18., r.center().y),
        7.,
        if on { on_mint() } else { panel() },
    );
}
