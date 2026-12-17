use super::*;
use quxia_core::effects::{Effects, Preset, FREQUENCIES};
use quxia_core::AudioInfo;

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
                self.send(Cmd::OutputDevices);
            }
        }
    }

    pub(crate) fn audio_panel(&mut self, ctx: &Context) {
        if !self.audio_open && !self.audio_dirty {
            return;
        }
        let settings = &mut self.settings.audio;
        let before = settings.clone();
        let mut refresh = false;
        Window::new("音质与音效")
            .open(&mut self.audio_open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.)
            .default_pos(ctx.content_rect().center() - vec2(285., 238.))
            .max_height((ctx.content_rect().height() - 100.).max(200.))
            .vscroll(true)
            .show(ctx, |ui| {
                ui.set_width(540.);
                ui.spacing_mut().interact_size.y = 24.;
                if let Some(info) = &self.player.audio {
                    signal_info(ui, info);
                } else {
                    ui.colored_label(muted(), "开始播放后可查看音源和实际输出格式");
                }
                ui.horizontal(|ui| {
                    ui.label("输出");
                    ComboBox::from_id_salt("device")
                        .width(225.)
                        .truncate()
                        .selected_text(settings.device.as_deref().unwrap_or("系统默认设备"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut settings.device, None, "系统默认设备");
                            for name in &self.output_devices {
                                ui.selectable_value(&mut settings.device, Some(name.clone()), name);
                            }
                        });
                    refresh = ui
                        .button(ph::ARROWS_CLOCKWISE)
                        .on_hover_text("刷新设备")
                        .clicked();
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
                        .width(155.)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for (rate, label) in RATES {
                                ui.selectable_value(&mut settings.rate, rate, label);
                            }
                        });
                });
                ui.separator();
                equalizer(ui, &mut settings.effects);
            });
        let changed = before != *settings;
        let save = !ctx.input(|i| i.pointer.primary_down()) || !self.audio_open;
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

fn signal_info(ui: &mut Ui, info: &AudioInfo) {
    let mut source = format!(
        "{}  ·  {} Hz  ·  {} 声道",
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

fn equalizer(ui: &mut Ui, fx: &mut Effects) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut fx.enabled, "启用音效")
            .on_hover_text("取消勾选切回原音，保留当前曲线");
        ui.checkbox(&mut fx.match_level, "等响对比")
            .on_hover_text("按近期信号能量近似匹配原音，切换音效试听");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.colored_label(
                if fx.enabled { mint() } else { muted() },
                if fx.enabled {
                    "音效开启 · 峰值保护"
                } else {
                    "原音 · 峰值保护"
                },
            );
        });
    });
    ui.horizontal(|ui| {
        let widen = ui
            .checkbox(&mut fx.stereo_widen, "声场拓宽")
            .on_hover_text("增强左右声道中高频的差异，保留居中人声");
        let focus = ui
            .checkbox(&mut fx.bass_focus, "低频聚焦")
            .on_hover_text("收窄低频的左右差异，让低音更集中");
        let boost = ui
            .checkbox(&mut fx.bass_boost, "低音增强")
            .on_hover_text("提升 40–90 Hz 的下潜和力度，略收 250 Hz 的闷轰，并预留余量");
        if (widen.changed() && fx.stereo_widen)
            || (focus.changed() && fx.bass_focus)
            || (boost.changed() && fx.bass_boost)
        {
            fx.enabled = true;
        }
        ui.small("拓宽与聚焦仅对双声道生效");
    });
    ui.horizontal(|ui| {
        for preset in Preset::ALL {
            if ui
                .selectable_label(fx.preset == preset, preset.label())
                .clicked()
            {
                fx.preset = preset;
                fx.enabled = true;
            }
        }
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
    let (mut bands, mut preamp) = fx.curve();
    ui.columns(10, |cols| {
        for ((ui, gain), freq) in cols.iter_mut().zip(&mut bands).zip(FREQUENCIES) {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().slider_width = 110.;
                ui.colored_label(
                    if *gain == 0. { muted() } else { mint() },
                    format!("{gain:+.1}"),
                );
                ui.add(
                    Slider::new(gain, -12.0..=12.0)
                        .vertical()
                        .show_value(false)
                        .step_by(0.5),
                )
                .on_hover_text(format!("{freq} Hz · 增益 (dB)"));
                ui.small(if freq >= 1000. {
                    format!("{}k", freq / 1000.)
                } else {
                    freq.to_string()
                });
            });
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().slider_width = 135.;
        ui.label("预放大");
        ui.add(
            Slider::new(&mut preamp, -12.0..=6.0)
                .step_by(0.5)
                .suffix(" dB"),
        );
        ui.label("响度补偿")
            .on_hover_text("应用音量越小，低频和高频补偿越强；0% 关闭");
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
    ui.small("调整频段自动保存为自定义 · 补偿随应用音量变化，不读取系统音量");
}
