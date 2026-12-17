use super::*;
use quxia_core::effects::{Effects, Preset, FREQUENCIES};
use quxia_core::{AudioInfo, AudioSettings};

impl PlayerApp {
    pub(super) fn audio_button(&mut self, ui: &mut Ui, at: Pos2) {
        let fx = self.settings.audio.effects;
        let mode = if fx.enabled {
            fx.preset.label()
        } else {
            "原音"
        };
        let tip = self.player.audio.as_ref().map_or_else(
            || format!("音质与音效 · {mode}"),
            |info| {
                format!(
                    "音质与音效 · {}  {}k · {mode}",
                    info.format,
                    info.source_rate as f32 / 1000.
                )
            },
        );
        if icon(ui, at, ph::EQUALIZER, &tip, fx.enabled || self.audio_open) {
            self.audio_open = !self.audio_open;
            if self.audio_open {
                self.audio_advanced = false;
                self.send(Cmd::OutputDevices);
            }
        }
    }

    pub(super) fn audio_page(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let compact = area.height() < 520.;
        let padding = if area.width() < 660. { 16. } else { 28. };
        let width = (area.width() - 2. * padding).min(960.);
        let x = area.center().x - width / 2.;
        let header = if compact { 50. } else { 68. };
        let back = rect(x, (header - 32.) / 2., 78., 32.);
        let id = ui.id().with("back");
        // 只在重新进入时回到页首，不干扰调音过程中的滚动位置。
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
            self.audio_open = false;
        }
        text(
            ui,
            rect(x + 96., 0., 160., header),
            "音质与音效",
            22.,
            ink(),
        );
        if width > 500. {
            ui.painter().text(
                pos2(x + width, header / 2.),
                Align2::RIGHT_CENTER,
                "调整后自动保存",
                FontId::proportional(13.),
                muted(),
            );
        }

        let mut body = sub(
            ui,
            rect(x, header, width + 12., area.height() - header),
            "audio-settings",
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
        let settings = &mut self.settings.audio;
        let before = settings.clone();
        let refresh = scroll
            .show(&mut body, |ui| {
                ui.set_width(width);
                effects_panel(ui, &mut settings.effects, &mut self.audio_advanced, compact);
                ui.add_space(10.);
                let refresh = output_panel(
                    ui,
                    settings,
                    &self.output_devices,
                    self.player.audio.as_ref(),
                );
                ui.add_space(18.);
                refresh
            })
            .inner;
        let changed = before != *settings;
        let save = !ui.input(|i| i.pointer.primary_down()) || !self.audio_open;
        if changed || (self.audio_dirty && save) {
            self.audio_dirty = !save;
            self.send(Cmd::Audio {
                settings: self.settings.audio.clone(),
                save,
            });
        }
        if refresh {
            self.send(Cmd::OutputDevices);
        }
    }
}

fn output_panel(
    ui: &mut Ui,
    settings: &mut AudioSettings,
    devices: &[String],
    info: Option<&AudioInfo>,
) -> bool {
    ui.label(RichText::new("音质与输出").size(16.).strong());
    let width = ui.available_width();
    let stacked = width < 560.;
    let device_width = if stacked { width - 120. } else { width - 350. };
    let refresh = ui
        .horizontal_wrapped(|ui| {
            ui.label("输出设备");
            let device = settings
                .device
                .as_deref()
                .unwrap_or("系统默认设备")
                .to_owned();
            // ComboBox 的 width 只是最小宽度，截断还要限定可用空间。
            ui.allocate_ui(vec2(device_width, 28.), |ui| {
                ComboBox::from_id_salt("device")
                    .width(device_width)
                    .truncate()
                    .selected_text(&device)
                    .show_ui(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                        ui.selectable_value(&mut settings.device, None, "系统默认设备");
                        for name in devices {
                            ui.selectable_value(&mut settings.device, Some(name.clone()), name);
                        }
                    })
                    .response
                    .on_hover_text(device);
            });
            let refresh = ui
                .button(ph::ARROWS_CLOCKWISE)
                .on_hover_text("刷新设备")
                .clicked();
            if stacked {
                ui.end_row();
            }
            ui.label("采样率");
            const RATES: [(Option<u32>, &str); 4] = [
                (None, "自动 · 跟随音源"),
                (Some(44100), "44.1 kHz"),
                (Some(48000), "48 kHz"),
                (Some(96000), "96 kHz"),
            ];
            let label = RATES
                .iter()
                .find(|(r, _)| *r == settings.rate)
                .unwrap_or(&RATES[0])
                .1;
            ComboBox::from_id_salt("rate")
                .width(if stacked { width - 64. } else { 160. })
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (rate, label) in RATES {
                        ui.selectable_value(&mut settings.rate, rate, label);
                    }
                });
            refresh
        })
        .inner;
    if let Some(info) = info {
        signal_info(ui, info);
    } else {
        ui.colored_label(muted(), "播放后可查看音源格式和实际输出。");
    }
    refresh
}

fn signal_info(ui: &mut Ui, info: &AudioInfo) {
    let mut source = format!(
        "音源格式  ·  {}  ·  {} Hz  ·  {} 声道",
        info.format, info.source_rate, info.source_channels
    );
    if let Some(bits) = info.bit_depth {
        source.push_str(&format!("  ·  {bits} bit"));
    }
    if let Some(kbps) = info.bitrate {
        source.push_str(&format!("  ·  {kbps} kbps"));
    }
    ui.colored_label(mint(), source);
    let conversion = if info.source_rate == info.output_rate {
        "同采样率"
    } else {
        "Sinc 重采样"
    };
    ui.add(
        Label::new(format!(
            "应用输出  ·  {} Hz  ·  {}  ·  {} 声道  ·  {conversion}  ·  {}",
            info.output_rate, info.output_format, info.output_channels, info.device
        ))
        .truncate(),
    )
    .on_hover_text(format!(
        "{}\n系统混音器或声卡可能再次转换采样率。",
        info.device
    ));
    if info.fallback {
        ui.colored_label(danger(), "所选设备或采样率不可用，已回退到上方实际输出。");
    }
}

// 整行共用一个点击区域，点击说明和开关本身的行为一致。
fn switch_row(ui: &mut Ui, label: &str, hint: &str, value: &mut bool, master: bool) -> bool {
    let height = if master {
        60.
    } else {
        ui.spacing().interact_size.y
    };
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *value = !*value;
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    let p = ui.painter();
    let hover = response.hovered() || response.has_focus();
    let x = r.left() + 14.;
    let y = r.center().y;
    if master {
        p.rect_filled(r, 10., if *value { active_fill() } else { raised() });
        glyph(
            ui,
            rect(x, y - 15., 30., 30.),
            ph::HEADPHONES,
            26.,
            mint(),
            false,
        );
        text(ui, rect(x + 44., y - 23., 100., 24.), label, 16., ink());
        text(
            ui,
            rect(x + 44., y + 1., r.width() - 122., 22.),
            hint,
            13.,
            muted(),
        );
        text(
            ui,
            rect(x + 126., y - 22., 200., 22.),
            if *value {
                "音效开启 · 峰值保护"
            } else {
                "原音 · 峰值保护"
            },
            13.,
            mint(),
        );
        if hover {
            p.rect_stroke(r, 10., Stroke::new(1_f32, mint()), StrokeKind::Inside);
        }
    } else {
        if hover {
            p.rect_filled(r, 7., raised());
        }
        let offset = if r.width() < 500. { 72. } else { 106. };
        text(ui, rect(x, r.top(), offset, height), label, 14., ink());
        text(
            ui,
            rect(x + offset, r.top(), r.width() - offset - 76., height),
            hint,
            13.,
            muted(),
        );
    }
    let track = rect(r.right() - 52., y - 10., 38., 20.);
    p.rect_filled(track, 10., if *value { mint() } else { dim() });
    let t = ui.ctx().animate_bool(response.id, *value);
    p.circle_filled(pos2(track.left() + 10. + t * 18., y), 7., panel());
    response.clicked() && *value
}

fn effects_panel(ui: &mut Ui, fx: &mut Effects, advanced: &mut bool, compact: bool) {
    let narrow = ui.available_width() < 500.;
    let gap = if compact { 0. } else { 8. };
    switch_row(
        ui,
        "启用音效",
        if narrow {
            "关闭后恢复原音，保留预设和设置。"
        } else {
            "开启后应用下方音效；关闭后恢复原音，保留预设和增强设置。"
        },
        &mut fx.enabled,
        true,
    );
    ui.add_space(gap);
    ui.label(RichText::new("音效预设").size(16.).strong());
    let mut reveal = false;
    for row in Preset::ALL.chunks(if ui.available_width() < 540. { 2 } else { 3 }) {
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let width = (ui.available_width() + gap) / row.len() as f32 - gap;
            for &preset in row {
                let hint = match preset {
                    Preset::Signature => "均衡耐听，适合日常聆听",
                    Preset::Vocal => "突出歌声，让人声更清晰",
                    Preset::Bass => "加重鼓点，增强节奏感",
                    Preset::Clear => "提亮高频，突出细节",
                    Preset::Warm => "柔和高频，增加厚度",
                    Preset::Custom => "手动调节十段均衡器",
                };
                let (r, response) = ui.allocate_exact_size(vec2(width, 56.), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                if response.clicked() {
                    fx.preset = preset;
                    fx.enabled = true;
                    if preset == Preset::Custom {
                        *advanced = true;
                        reveal = true;
                    }
                }
                let selected = fx.enabled && fx.preset == preset;
                response.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::RadioButton,
                        ui.is_enabled(),
                        selected,
                        preset.label(),
                    )
                });
                ui.painter()
                    .rect_filled(r, 9., if selected { active_fill() } else { raised() });
                if selected || response.hovered() || response.has_focus() {
                    ui.painter()
                        .rect_stroke(r, 9., Stroke::new(1_f32, mint()), StrokeKind::Inside);
                }
                if selected {
                    glyph(
                        ui,
                        rect(r.right() - 33., r.top() + 6., 24., 22.),
                        ph::CHECK_CIRCLE,
                        18.,
                        mint(),
                        false,
                    );
                }
                text(
                    ui,
                    rect(r.left() + 13., r.top() + 5., width - 48., 23.),
                    preset.label(),
                    15.,
                    if selected { mint() } else { ink() },
                );
                text(
                    ui,
                    rect(r.left() + 13., r.top() + 28., width - 22., 21.),
                    hint,
                    13.,
                    muted(),
                );
            }
        });
    }
    ui.add_space(gap);
    ui.label(RichText::new("声音增强").size(16.).strong());
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().interact_size.y = if compact { 32. } else { 40. };
        for (label, hint, value) in [
            (
                "声场拓宽",
                "让左右声场更开阔（仅双声道）",
                &mut fx.stereo_widen,
            ),
            (
                "低频聚焦",
                "让低音集中在中央（仅双声道）",
                &mut fx.bass_focus,
            ),
            ("低音增强", "增强鼓点力度，音量可能降低", &mut fx.bass_boost),
        ] {
            if switch_row(ui, label, hint, value, false) {
                fx.enabled = true;
            }
        }
        switch_row(
            ui,
            "等响对比",
            "让音量接近原音，方便切换试听",
            &mut fx.match_level,
            false,
        );
    });
    ui.add_space(gap);
    let (r, header) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
    let header = header.on_hover_cursor(CursorIcon::PointingHand);
    if header.clicked() {
        *advanced = !*advanced;
        reveal = *advanced;
    }
    header.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::CollapsingHeader,
            ui.is_enabled(),
            *advanced,
            "专业调节",
        )
    });
    ui.painter().rect_filled(
        r,
        9.,
        if header.hovered() || header.has_focus() {
            line()
        } else {
            raised()
        },
    );
    glyph(
        ui,
        rect(r.left() + 12., r.top(), 24., r.height()),
        ph::FADERS,
        19.,
        mint(),
        false,
    );
    text(
        ui,
        rect(r.left() + 44., r.top(), 84., r.height()),
        "专业调节",
        15.,
        ink(),
    );
    text(
        ui,
        rect(r.left() + 124., r.top(), r.width() - 172., r.height()),
        if narrow {
            "均衡器与响度调节"
        } else {
            "十段均衡器、预放大与响度补偿"
        },
        13.,
        muted(),
    );
    glyph(
        ui,
        rect(r.right() - 42., r.top(), 24., r.height()),
        if *advanced {
            ph::CARET_UP
        } else {
            ph::CARET_DOWN
        },
        16.,
        ink(),
        false,
    );
    if *advanced {
        ui.scope(|ui| equalizer(ui, fx));
        if reveal {
            header.scroll_to_me(Some(Align::Min));
        }
    }
}

fn equalizer(ui: &mut Ui, fx: &mut Effects) {
    let narrow = ui.available_width() < 500.;
    ui.horizontal(|ui| {
        ui.colored_label(
            muted(),
            if narrow {
                "调节后自动保存为自定义"
            } else {
                "从低音到高音（Hz）· 调整频段或预放大后自动保存为自定义"
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button("归零")
                .on_hover_text("重置自定义均衡器和预放大")
                .clicked()
            {
                fx.preset = Preset::Custom;
                fx.bands = [0.; 10];
                fx.preamp = 0.;
            }
        });
    });
    let (mut bands, mut preamp) = fx.curve();
    ui.spacing_mut().item_spacing.x = if narrow { 2. } else { 7. };
    ui.columns(10, |cols| {
        for ((ui, gain), freq) in cols.iter_mut().zip(&mut bands).zip(FREQUENCIES) {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().slider_width = 110.;
                ui.colored_label(
                    if *gain == 0. { muted() } else { mint() },
                    format!("{gain:+.1}"),
                );
                ui.add_sized(
                    vec2(28., 110.),
                    Slider::new(gain, -12.0..=12.0)
                        .vertical()
                        .show_value(false)
                        .step_by(0.5),
                )
                .on_hover_text(format!("{freq} Hz · 增益 (dB)"));
                ui.label(
                    RichText::new(if freq >= 1000. {
                        format!("{}k", freq / 1000.)
                    } else {
                        freq.to_string()
                    })
                    .size(13.),
                );
            });
        }
    });
    ui.add_space(6.);
    ui.spacing_mut().item_spacing.x = 18.;
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        ui.spacing_mut().slider_width = (ui.available_width() - 84.).min(260.);
        ui.label("预放大");
        ui.colored_label(muted(), "调整整体音量，降低增益可减少失真。");
        ui.add(
            Slider::new(&mut preamp, -12.0..=6.0)
                .step_by(0.5)
                .suffix(" dB"),
        );
        let ui = &mut cols[1];
        ui.spacing_mut().slider_width = (ui.available_width() - 84.).min(260.);
        ui.label("响度补偿");
        ui.colored_label(muted(), "曲匣音量较小时补充低音和高音，0% 关闭。");
        let mut amount = (fx.loudness * 100.).round();
        if ui
            .add(
                Slider::new(&mut amount, 0.0..=100.0)
                    .step_by(1.)
                    .suffix("%"),
            )
            .changed()
        {
            fx.loudness = amount / 100.;
            fx.enabled = true;
        }
    });
    if (bands, preamp) != fx.curve() {
        fx.bands = bands;
        fx.preamp = preamp;
        fx.preset = Preset::Custom;
        fx.enabled = true;
    }
}
