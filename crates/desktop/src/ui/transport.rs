use super::*;
use quxia_core::lyrics::current_line_index;
use quxia_core::Repeat;

impl PlayerApp {
    pub(super) fn transport(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let (y, w, c) = (r.top(), r.width(), r.center().x);
        ui.painter().rect_filled(r, 0., panel());
        ui.painter()
            .hline(r.x_range(), y, Stroke::new(1_f32, line()));
        artwork(ui, rect(20., y + 16., 56., 56.), self.cover.as_ref());
        let track = self.playing_track.as_ref();
        let like = track.map(|track| {
            (
                track.id,
                track.stars,
                track.cue_index.is_some() || !quxia_core::tags::file_can_store_rating(&track.path),
            )
        });
        let length = (w * 0.44).min(620.);
        let start = c - length / 2.;
        text(
            ui,
            rect(90., y + 19., (start - 103.).max(0.), 25.),
            track.map_or("未在播放", |t| &t.title),
            15.,
            ink(),
        );
        text(
            ui,
            rect(90., y + 45., (start - 103.).max(0.), 21.),
            track.map_or("双击歌曲开始播放", |t| &t.artist),
            13.,
            muted(),
        );
        let repeat = self.settings.repeat;
        let (order, tip, on) = match repeat {
            Repeat::One => (ph::REPEAT_ONCE, "单曲循环", true),
            Repeat::All => (ph::REPEAT, "列表循环", true),
            Repeat::Shuffle => (ph::SHUFFLE, "随机播放", true),
            Repeat::Off => (ph::REPEAT, "顺序播放", false),
        };
        if icon(ui, pos2(c - 102., y + 30.), order, tip, on) {
            self.settings.repeat = match repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Shuffle,
                Repeat::Shuffle => Repeat::Off,
            };
            self.send(Cmd::Settings(self.settings.clone()));
        }
        if icon(ui, pos2(c - 59., y + 30.), ph::SKIP_BACK, "上一首", false) {
            self.send(Cmd::Prev);
        }
        if icon(
            ui,
            pos2(c + 59., y + 30.),
            ph::SKIP_FORWARD,
            "下一首",
            false,
        ) {
            self.send(Cmd::Next);
        }
        if let Some((id, stars, local)) = like {
            let liked = stars == 5;
            let (response, color) =
                icon_button(ui, pos2(c + 102., y + 30.), like_tip(stars, local), liked);
            crate::theme::glyph(ui, response.rect, ph::HEART, 19., color, liked);
            if response.clicked() {
                self.set_liked(vec![id], !liked);
            }
        }
        let circle = pos2(c, y + 30.);
        let play = ui
            .interact(
                Rect::from_center_size(circle, Vec2::splat(42.)),
                ui.id().with("play"),
                Sense::click(),
            )
            .on_hover_text(if self.player.playing {
                "暂停  Space"
            } else {
                "播放  Space"
            });
        ui.painter().circle_filled(
            circle,
            21.,
            if play.hovered() || play.has_focus() {
                ink()
            } else {
                mint()
            },
        );
        if self.player.playing {
            for x in [-4.5, 4.5] {
                ui.painter().rect_filled(
                    Rect::from_center_size(circle + vec2(x, 0.), vec2(4.5, 16.)),
                    1.5,
                    bg(),
                );
            }
        } else {
            ui.painter().add(Shape::convex_polygon(
                vec![
                    circle + vec2(-5., -9.),
                    circle + vec2(10., 0.),
                    circle + vec2(-5., 9.),
                ],
                bg(),
                Stroke::NONE,
            ));
        }
        if play.clicked() {
            self.toggle();
        }
        let total = self.player.duration_ms;
        let fraction = self
            .seek
            .unwrap_or(self.player.position_ms as f32 / total.max(1) as f32);
        let bar = rect(start + 48., y + 54., length - 96., 22.);
        let (action, value) = scrubber(ui, bar, "seek", fraction, mint());
        let ms = (value * total as f32) as u64;
        if total > 0 {
            if action.dragged() {
                self.seek = Some(value);
                self.seek_pending = false;
                self.seek_deadline = None;
            }
            if action.drag_stopped() || action.clicked() {
                self.seek = Some(value);
                self.seek_pending = true;
                self.seek_deadline =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                self.send(Cmd::Seek(ms));
            }
        }
        center(
            ui,
            rect(start, y + 54., 40., 22.),
            &duration(ms),
            12.,
            muted(),
        );
        center(
            ui,
            rect(start + length - 40., y + 54., 40., 22.),
            &duration(total),
            12.,
            muted(),
        );
        let volume = self.player.volume;
        // 歌词按钮在 w - 66。窗口够宽、歌词按钮会显示时，把音量条左移，拉开间距。
        let lyrics_gap = if w >= 1000. { 24. } else { 0. };
        if icon(
            ui,
            pos2(w - 182. - lyrics_gap, y + 44.),
            if volume <= 0. {
                ph::SPEAKER_SLASH
            } else {
                ph::SPEAKER_HIGH
            },
            "静音 / 恢复音量",
            false,
        ) {
            let next = if volume > 0. {
                self.volume_before_mute = volume;
                0.
            } else {
                self.volume_before_mute
            };
            self.send(Cmd::Volume(next));
        }
        let (res, value) = scrubber(
            ui,
            rect(w - 158. - lyrics_gap, y + 32., 82., 24.),
            "volume",
            volume,
            muted(),
        );
        if res.dragged() || res.clicked() {
            self.player.volume = value;
            if res.clicked() {
                self.send(Cmd::Volume(value));
            }
        }
        if res.drag_stopped() {
            self.send(Cmd::Volume(value));
        }
        let can_show = w >= 1000.;
        let tip = if !can_show {
            "加宽窗口以显示歌词"
        } else if self.settings.lyrics_visible {
            "隐藏歌词"
        } else {
            "显示歌词"
        };
        let at = pos2(w - 66., y + 44.);
        let (lyrics, color) = icon_button(ui, at, tip, can_show && self.settings.lyrics_visible);
        let p = ui.painter();
        let stroke = Stroke::new(1.5_f32, color);
        p.circle_filled(at + vec2(-6., 4.5), 2.75, color);
        p.line_segment([at + vec2(-4., 4.5), at + vec2(-4., -7.)], stroke);
        p.line_segment([at + vec2(-4., -7.), at + vec2(0., -5.)], stroke);
        p.line_segment([at + vec2(0., -1.), at + vec2(8.5, -1.)], stroke);
        p.line_segment([at + vec2(0., 4.), at + vec2(6., 4.)], stroke);
        if lyrics.clicked() && can_show {
            self.settings.lyrics_visible = !self.settings.lyrics_visible;
            self.send(Cmd::Settings(self.settings.clone()));
        }
        self.settings_button(ui, pos2(w - 34., y + 44.));
    }

    pub(super) fn details(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let (x, w, c) = (r.left(), r.width(), r.center().x);
        ui.painter().rect_filled(r, 0., panel());
        ui.painter()
            .vline(x, r.y_range(), Stroke::new(1_f32, line()));
        center(ui, rect(x + 17., 14., 28., 32.), ph::WAVEFORM, 19., mint());
        text(ui, rect(x + 51., 14., 120., 32.), "正在播放", 14., ink());
        if icon(ui, pos2(r.right() - 31., 30.), ph::X, "收起正在播放", false) {
            self.settings.lyrics_visible = false;
            self.send(Cmd::Settings(self.settings.clone()));
        }
        let size = (w - 54.).min(r.height() * 0.37);
        let image = rect(c - size * 0.5, 59., size, size);
        artwork(ui, image, self.cover.as_ref());
        let y = image.bottom() + 16.;
        let track = self.playing_track.as_ref();
        text(
            ui,
            rect(x + 26., y, w - 52., 28.),
            track.map_or("选择一首歌", |t| &t.title),
            18.,
            ink(),
        );
        text(
            ui,
            rect(x + 26., y + 30., w - 52., 22.),
            track.map_or("从本地曲库开始", |t| {
                if t.artist.is_empty() {
                    "未知艺人"
                } else {
                    &t.artist
                }
            }),
            13.,
            muted(),
        );
        ui.painter().hline(
            (x + 25.)..=r.right() - 25.,
            y + 69.,
            Stroke::new(1_f32, line()),
        );
        let body = rect(x + 15., y + 84., w - 30., r.height() - y - 100.);
        let Some(lyrics) = self
            .lyrics
            .as_ref()
            .filter(|l| !l.lines.is_empty() || !l.plain.is_empty())
        else {
            center(
                ui,
                rect(x, body.center().y - 42., w, 38.),
                ph::TEXT_ALIGN_CENTER,
                25.,
                dim(),
            );
            center(
                ui,
                rect(x, body.center().y - 2., w, 28.),
                if track.is_some() {
                    "暂无歌词"
                } else {
                    "播放时在这里显示歌词"
                },
                13.,
                dim(),
            );
            return;
        };
        if ui.rect_contains_pointer(body) && ui.input(|i| i.raw_scroll_delta.y != 0.) {
            self.follow = false;
        }
        if !self.follow
            && icon(
                ui,
                pos2(r.right() - 34., y + 54.),
                ph::CROSSHAIR,
                "回到当前歌词",
                true,
            )
        {
            self.follow = true;
            self.line = None;
        }
        let current = current_line_index(&lyrics.lines, self.player.position_ms);
        let mut content = sub(ui, body, "lyrics");
        ScrollArea::vertical()
            .id_salt(self.player.track_id)
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_width(body.width() - 5.);
                    if lyrics.lines.is_empty() {
                        ui.label(RichText::new(&lyrics.plain).size(14.).color(muted()));
                    }
                    for (i, line) in lyrics.lines.iter().enumerate() {
                        let active = Some(i) == current;
                        let row = ui.add(
                            Label::new(
                                RichText::new(&line.text)
                                    .size(if active { 16. } else { 14. })
                                    .color(if active { mint() } else { muted() }),
                            )
                            .wrap()
                            .sense(Sense::click()),
                        );
                        if active && self.follow && self.line != current {
                            row.scroll_to_me(Some(Align::Center));
                        }
                        if row.clicked() {
                            let _ = self.tx.send(Cmd::Seek(line.time_ms));
                            self.follow = true;
                        }
                        ui.add_space(6.);
                    }
                });
            });
        self.line = current;
    }
}

fn scrubber(ui: &mut Ui, r: Rect, key: &str, initial: f32, color: Color32) -> (Response, f32) {
    let res = ui.interact(r, ui.id().with(key), Sense::click_and_drag());
    let value = if res.clicked() || res.dragged() || res.drag_stopped() {
        ui.input(|i| i.pointer.latest_pos())
            .map_or(initial, |p| (p.x - r.left()) / r.width())
    } else {
        initial
    }
    .clamp(0., 1.);
    let line = rect(r.left(), r.center().y - 2., r.width(), 4.);
    ui.painter()
        .rect_filled(line, 2., Color32::from_rgb(57, 69, 71));
    let end = r.left() + value * r.width();
    ui.painter().rect_filled(
        Rect::from_min_max(line.min, pos2(end, line.bottom())),
        2.,
        color,
    );
    if res.hovered() || res.dragged() || res.has_focus() {
        ui.painter()
            .circle_filled(pos2(end, r.center().y), 5., ink());
    }
    (res, value)
}
