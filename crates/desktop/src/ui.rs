use super::{theme::*, Cmd, Column, PlayerApp, Source};
use eframe::egui::*;
use egui_phosphor::regular as ph;
use quxia_core::FolderNode;
use std::time::Instant;

mod audio;
mod settings;
mod transport;

const ROW: f32 = 34.;
const TABS: [(&str, &str); 5] = [
    (ph::MUSIC_NOTES, "全部歌曲"),
    (ph::FOLDER, "文件夹"),
    (ph::VINYL_RECORD, "专辑"),
    (ph::MICROPHONE_STAGE, "艺人"),
    (ph::PLAYLIST, "播放列表"),
];

impl PlayerApp {
    pub fn layout(&mut self, ui: &mut Ui) {
        let bounds = ui.max_rect();
        let (w, h) = (bounds.width(), bounds.height() - 88.);
        let lyrics_on = self.settings.lyrics_visible && w >= 1000.;
        let (side, lyrics) = fit_panes(
            w,
            lyrics_on,
            self.settings.sidebar_width,
            self.settings.lyrics_width,
        );
        self.sidebar(&mut sub(ui, rect(0., 0., side, h), "sidebar"));
        if self.audio_open {
            self.audio_page(&mut sub(ui, rect(side, 0., w - side, h), "audio"));
            self.resize_panes(ui, w, h, side, 0.);
        } else {
            self.table(&mut sub(ui, rect(side, 0., w - side - lyrics, h), "songs"));
            if lyrics > 0. {
                self.details(&mut sub(ui, rect(w - lyrics, 0., lyrics, h), "details"));
            }
            self.resize_panes(ui, w, h, side, lyrics);
        }
        self.transport(&mut sub(ui, rect(0., h, w, 88.), "transport"));
        if self.dialog.is_none() && !ui.ctx().wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(Key::Space)) {
                self.toggle();
            }
            if !self.audio_open && ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(id) = self
                    .view
                    .anchor
                    .filter(|id| self.view.selected.contains(id))
                {
                    self.send(Cmd::Play(self.view.ids(), id));
                }
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let w = r.width();
        ui.painter().rect_filled(r, 0., panel());
        ui.painter()
            .vline(w - 0.5, r.y_range(), Stroke::new(1_f32, line()));
        let c = pos2(36., 38.);
        let p = ui.painter();
        p.circle_filled(c, 16., mint());
        p.circle_stroke(c, 11.75, Stroke::new(1.8_f32, panel()));
        p.circle_stroke(c, 8.75, Stroke::new(1_f32, Color32::from_black_alpha(95)));
        p.circle_stroke(c, 5.75, Stroke::new(1.6_f32, panel()));
        p.circle_filled(c, 1.9, panel());

        let pivot = c + vec2(12., -12.);
        let bend = c + vec2(12., -4.5);
        let head = [c + vec2(10., -2.5), c + vec2(7.75, -0.25)];
        // 先用侧栏底色留出缺口，让唱臂跨过唱片纹路时仍有清晰的轮廓。
        for (color, inset) in [(panel(), 1.4_f32), (mint(), 0.)] {
            p.circle_filled(pivot, 2.8 + inset, color);
            p.add(Shape::line(
                vec![pivot, bend, head[0]],
                Stroke::new(2. + inset * 2., color),
            ));
            p.line_segment(head, Stroke::new(3.6 + inset * 2., color));
        }
        p.circle_filled(pivot, 1.1, panel());
        text(ui, rect(62., 17., 136., 40.), "曲匣", 24., ink());
        text(
            ui,
            rect(22., 74., (w - 96.).max(40.), 24.),
            "我的音乐",
            12.,
            dim(),
        );
        self.settings_button(ui, pos2(w - 60., 86.));
        if icon(
            ui,
            pos2(w - 28., 86.),
            ph::ARROWS_CLOCKWISE,
            "重新扫描曲库",
            false,
        ) && !self.readonly
        {
            self.send(Cmd::Rescan);
        }
        for (i, (glyph, title)) in TABS.iter().enumerate() {
            let row = rect(11., 105. + i as f32 * 40., w - 22., 36.);
            let res = ui.interact(row, ui.id().with(i), Sense::click());
            if res.clicked() {
                self.audio_open = false;
                self.tab = i;
                let catalog = &self.view.catalog;
                let source = match i {
                    1 => catalog
                        .folders
                        .first()
                        .map(|f| Source::Folder(f.root_id, f.path.clone())),
                    2 => self.view.albums.first().map(|a| Source::Album(a.0.clone())),
                    3 => self
                        .view
                        .artists
                        .first()
                        .map(|a| Source::Artist(a.0.clone())),
                    4 => Some(Source::Liked),
                    _ => None,
                };
                self.view.open(source.unwrap_or_default());
            }
            let accent = !self.audio_open && self.tab == i;
            if accent || res.hovered() || res.has_focus() {
                ui.painter()
                    .rect_filled(row, 8., if accent { active_fill() } else { raised() });
            }
            let color = if accent { mint() } else { ink() };
            center(ui, rect(18., row.top(), 30., 36.), glyph, 19., color);
            text(ui, rect(56., row.top(), 110., 36.), title, 14., color);
            let count = match i {
                0 => self.view.catalog.tracks.len(),
                1 => self.view.catalog.folders.len(),
                2 => self.view.albums.len(),
                3 => self.view.artists.len(),
                _ => self.view.catalog.playlists.len(),
            };
            ui.painter().text(
                pos2(w - 23., row.center().y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                FontId::proportional(12.),
                if accent { mint() } else { dim() },
            );
        }
        ui.painter()
            .hline(20. ..=w - 20., 319., Stroke::new(1_f32, line()));
        let tab = self.tab.max(1);
        text(ui, rect(22., 327., 110., 36.), TABS[tab].1, 12., dim());
        if tab == 1
            && icon(
                ui,
                pos2(w - 28., 345.),
                ph::FOLDER_PLUS,
                "添加音乐文件夹",
                false,
            )
        {
            self.add_root();
        }
        if tab == 4
            && !self.readonly
            && icon(ui, pos2(w - 28., 345.), ph::PLUS, "新建播放列表", false)
        {
            self.dialog = Some(crate::dialogs::Dialog::Playlist(String::new()));
        }
        let mut list = sub(ui, rect(10., 365., w - 20., r.height() - 420.), "groups");
        list.spacing_mut().item_spacing.y = 0.;
        let mut choice = None;
        let scroll = ScrollArea::vertical()
            .id_salt(tab)
            .auto_shrink([false, false]);
        if tab == 1 {
            scroll.show(&mut list, |ui| {
                for folder in &self.view.catalog.folders {
                    folder_row(ui, folder, 0, self, &mut choice);
                }
            });
        } else {
            let n = match tab {
                2 => self.view.albums.len(),
                3 => self.view.artists.len(),
                _ => self.view.catalog.playlists.len() + 1,
            };
            scroll.show_rows(&mut list, 32., n, |ui, range| {
                for i in range {
                    let (source, name, n) = match tab {
                        2 | 3 => {
                            let (name, n) = if tab == 2 {
                                &self.view.albums[i]
                            } else {
                                &self.view.artists[i]
                            };
                            let src = if tab == 2 {
                                Source::Album(name.clone())
                            } else {
                                Source::Artist(name.clone())
                            };
                            (
                                src,
                                if name.is_empty() {
                                    if tab == 2 {
                                        "未知专辑"
                                    } else {
                                        "未知艺人"
                                    }
                                } else {
                                    name.as_str()
                                },
                                *n,
                            )
                        }
                        _ => {
                            if i == 0 {
                                let count = self
                                    .view
                                    .catalog
                                    .tracks
                                    .iter()
                                    .filter(|track| track.stars == 5)
                                    .count();
                                (Source::Liked, "我喜欢", count)
                            } else {
                                let p = &self.view.catalog.playlists[i - 1];
                                (Source::Playlist(p.id), p.name.as_str(), p.count as usize)
                            }
                        }
                    };
                    let (row, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
                    let chosen = !self.audio_open && source == self.view.source;
                    if res.hovered() || chosen {
                        ui.painter().rect_filled(
                            row,
                            6.,
                            if chosen { active_fill() } else { raised() },
                        );
                    }
                    let liked_row = matches!(source, Source::Liked);
                    if liked_row {
                        glyph(
                            ui,
                            rect(row.left(), row.top(), 32., 32.),
                            ph::HEART,
                            15.,
                            if chosen { mint() } else { muted() },
                            true,
                        );
                    }
                    text(
                        ui,
                        rect(
                            row.left() + if liked_row { 32. } else { 12. },
                            row.top(),
                            row.width() - if liked_row { 77. } else { 57. },
                            32.,
                        ),
                        name,
                        13.,
                        if chosen { mint() } else { ink() },
                    );
                    ui.painter().text(
                        row.right_center() - vec2(12., 0.),
                        Align2::RIGHT_CENTER,
                        n.to_string(),
                        FontId::proportional(12.),
                        dim(),
                    );
                    if res.on_hover_text(name).clicked() {
                        choice = Some(source);
                    }
                }
            });
        }
        if let Some(source) = choice {
            self.audio_open = false;
            self.tab = tab;
            self.view.open(source);
        }
        let y = r.bottom() - 27.;
        ui.painter()
            .hline(20. ..=w - 20., y - 26., Stroke::new(1_f32, line()));
        let on = self.settings.auto_enrich;
        let toggle = ui
            .interact(
                rect(10., y - 18., w - 20., 36.),
                ui.id().with("enrich"),
                Sense::click(),
            )
            .on_hover_text("播放时联网补全缺失的封面、标签和歌词，并写入文件");
        center(
            ui,
            rect(18., y - 16., 30., 32.),
            ph::SPARKLE,
            17.,
            if on { mint() } else { dim() },
        );
        text(
            ui,
            rect(55., y - 16., 90., 32.),
            if self.readonly {
                "只读模式"
            } else {
                "自动补全"
            },
            13.,
            muted(),
        );
        ui.painter().rect_filled(
            rect(w - 53., y - 8., 30., 16.),
            8.,
            if on { mint() } else { line() },
        );
        ui.painter().circle_filled(
            pos2(w - if on { 31. } else { 45. }, y),
            5.5,
            if on { bg() } else { muted() },
        );
        if toggle.clicked() && !self.readonly {
            self.settings.auto_enrich = !on;
            self.send(Cmd::Settings(self.settings.clone()));
        }
    }

    fn resize_panes(&mut self, ui: &mut Ui, w: f32, h: f32, side: f32, lyrics: f32) {
        let mut dragged = false;
        let mut released = false;
        if let Some((delta, done)) = splitter(ui, side, h, "split-left") {
            self.settings.sidebar_width = side + delta;
            dragged = true;
            released |= done;
        }
        if lyrics > 0. {
            if let Some((delta, done)) = splitter(ui, w - lyrics, h, "split-right") {
                self.settings.lyrics_width = lyrics - delta;
                dragged = true;
                released |= done;
            }
        }
        if dragged {
            let (side, lyrics) = fit_panes(
                w,
                lyrics > 0.,
                self.settings.sidebar_width,
                self.settings.lyrics_width,
            );
            self.settings.sidebar_width = side;
            if lyrics > 0. {
                self.settings.lyrics_width = lyrics;
            }
        }
        if released {
            self.send(Cmd::Settings(self.settings.clone()));
        }
    }

    fn add_root(&mut self) {
        if self.readonly {
            return;
        }
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("添加音乐文件夹")
            .pick_folder()
        {
            self.send(Cmd::AddRoot(dir.to_string_lossy().into_owned()));
        }
    }

    fn table(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let (x, w) = (area.left() + 18., area.width() - 36.);
        let sw = (w * 0.38).clamp(174., 270.);
        let search = rect(x + w - sw, 22., sw, 34.);
        let title = self.view.title();
        text(ui, rect(x + 4., 12., w - sw - 20., 32.), title, 22., ink());
        let caption = if self.loading {
            "正在打开曲库…".into()
        } else {
            format!("{} 首歌曲", self.view.rows.len())
        };
        text(
            ui,
            rect(x + 5., 44., w - sw - 20., 20.),
            &caption,
            12.,
            muted(),
        );
        ui.painter().rect_filled(search, 10., raised());
        center(
            ui,
            rect(search.left() + 6., 22., 26., 34.),
            ph::MAGNIFYING_GLASS,
            17.,
            muted(),
        );
        let edit = ui.put(
            search.shrink2(vec2(34., 4.)),
            TextEdit::singleline(&mut self.view.search)
                .font(FontId::proportional(13.))
                .frame(false)
                .hint_text("搜索歌曲、艺人、专辑")
                .vertical_align(Align::Center),
        );
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            edit.request_focus();
        }
        let clear = !self.view.search.is_empty()
            && icon(
                ui,
                search.right_center() - vec2(17., 0.),
                ph::X,
                "清除搜索",
                false,
            );
        if clear {
            self.view.search.clear();
        }
        if clear || edit.changed() {
            self.view.selected.clear();
            self.view.filter();
            self.view.scroll_top = true;
        }
        let show_file = w > 800.;
        let show_album = w > 450.;
        let col = if show_file {
            0.28
        } else if show_album {
            0.40
        } else {
            0.59
        };
        let mark = 28.;
        let body = w - 104. - mark;
        let origin = mark;
        let mut columns = vec![
            (Column::Number, "#", origin, 44.),
            (Column::Title, "标题", origin + 44., body * col),
            (
                Column::Artist,
                "艺人",
                origin + 44. + body * col,
                body * if show_file {
                    0.18
                } else if show_album {
                    0.26
                } else {
                    0.41
                },
            ),
        ];
        if show_album {
            columns.push((
                Column::Album,
                "专辑",
                origin + 44. + body * if show_file { 0.46 } else { 0.66 },
                body * if show_file { 0.24 } else { 0.34 },
            ));
        }
        if show_file {
            columns.push((
                Column::File,
                "文件",
                origin + 44. + body * 0.70,
                body * 0.30,
            ));
        }
        columns.push((Column::Duration, "时长", w - 60., 60.));
        glyph(ui, rect(x, 73., mark, 34.), ph::HEART, 14., muted(), false);
        for &(key, label, offset, width) in &columns {
            let r = rect(x + offset, 73., width, 34.);
            let res = ui.interact(r, ui.id().with(label), Sense::click());
            if res.clicked() {
                self.view.sort_by(key);
            }
            let color = if res.hovered() { ink() } else { muted() };
            if key == Column::Number {
                center(ui, r, label, 13., color);
            } else if key == Column::Duration {
                center(ui, r, ph::CLOCK, 16., color);
            } else {
                text(ui, r, label, 13., color);
            }
            if self.view.column == key {
                let left = if key == Column::Duration { 38. } else { 30. };
                center(
                    ui,
                    rect(r.left() + left, r.top(), 16., 34.),
                    if self.view.descending {
                        ph::CARET_DOWN
                    } else {
                        ph::CARET_UP
                    },
                    12.,
                    mint(),
                );
            }
        }
        ui.painter()
            .hline(x..=x + w, 108., Stroke::new(1_f32, line()));
        if self.view.rows.is_empty() {
            let c = area.center() + vec2(0., 18.);
            let empty = self.view.catalog.tracks.is_empty();
            center(
                ui,
                Rect::from_center_size(c - vec2(0., 58.), Vec2::splat(68.)),
                ph::VINYL_RECORD,
                50.,
                mint(),
            );
            let liked_empty =
                matches!(self.view.source, Source::Liked) && self.view.search.is_empty() && !empty;
            let msg = if self.loading {
                "正在打开曲库"
            } else if empty {
                "还没有音乐"
            } else if liked_empty {
                "还没有喜欢的歌曲"
            } else {
                "没有匹配的歌曲"
            };
            center(ui, Rect::from_center_size(c, vec2(w, 32.)), msg, 18., ink());
            if !self.loading && !liked_empty {
                let action = if empty {
                    "添加音乐文件夹"
                } else {
                    "查看全部歌曲"
                };
                if ui
                    .put(
                        Rect::from_center_size(c + vec2(0., 47.), vec2(145., 36.)),
                        Button::new(RichText::new(action).color(bg()))
                            .fill(mint())
                            .corner_radius(9.),
                    )
                    .clicked()
                {
                    if empty {
                        self.add_root()
                    } else {
                        self.view.open(Source::All);
                        self.tab = 0;
                    }
                }
            }
        } else {
            let mut list = sub(ui, rect(x, 113., w + 13., area.height() - 118.), "rows");
            list.spacing_mut().item_spacing.y = 0.;
            let mut scroll = ScrollArea::vertical()
                .id_salt("tracks")
                .auto_shrink([false, false]);
            let viewport = area.height() - 118.;
            if let Some(row) = self.view.scroll_to.take() {
                self.view.scroll_top = false;
                scroll =
                    scroll.vertical_scroll_offset(row_offset(row, viewport, self.view.rows.len()));
            } else if std::mem::take(&mut self.view.scroll_top) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            scroll.show_rows(&mut list, ROW, self.view.rows.len(), |ui, range| {
                for index in range {
                    let i = self.view.rows[index];
                    let id = self.view.catalog.tracks[i].id;
                    let (row, _) = ui.allocate_exact_size(vec2(w, ROW), Sense::hover());
                    let res = ui.interact(row, ui.id().with(("song", id)), Sense::click());
                    let heart_rect = rect(x, row.top(), mark, ROW);
                    let track_stars = self.view.catalog.tracks[i].stars;
                    let heart = ui
                        .interact(heart_rect, ui.id().with(("like", id)), Sense::click())
                        .on_hover_text(like_tip(
                            track_stars,
                            self.view.catalog.tracks[i].cue_index.is_some()
                                || !quxia_core::tags::file_can_store_rating(
                                    &self.view.catalog.tracks[i].path,
                                ),
                        ));
                    glyph(
                        ui,
                        heart_rect,
                        ph::HEART,
                        15.,
                        if track_stars == 5 {
                            mint()
                        } else if heart.hovered() {
                            ink()
                        } else {
                            dim()
                        },
                        track_stars == 5,
                    );
                    if heart.clicked() && !heart.double_clicked() {
                        self.set_liked(vec![id], track_stars != 5);
                    } else if res.clicked()
                        || (res.secondary_clicked() && !self.view.selected.contains(&id))
                    {
                        let m = ui.input(|i| i.modifiers);
                        self.view.select(index, m.command, m.shift);
                    }
                    if res.double_clicked() && !heart.hovered() {
                        self.send(Cmd::Play(self.view.ids(), id));
                    }
                    let selected = self.view.selected.contains(&id);
                    let active = self.player.track_id == Some(id);
                    if selected || res.hovered() || active {
                        ui.painter().rect_filled(
                            row.shrink2(vec2(0., 1.)),
                            6.,
                            if selected {
                                selected_fill()
                            } else if active {
                                active_fill()
                            } else {
                                raised()
                            },
                        );
                    }
                    let track = &self.view.catalog.tracks[i];
                    for &(key, _, offset, width) in &columns {
                        let cell = rect(x + offset, row.top(), width - 10., ROW);
                        match key {
                            Column::Number => {
                                let nr = rect(x, row.top(), 44., ROW);
                                if active {
                                    center(
                                        ui,
                                        nr,
                                        if self.player.playing {
                                            ph::EQUALIZER
                                        } else {
                                            ph::PAUSE
                                        },
                                        17.,
                                        mint(),
                                    );
                                } else {
                                    center(
                                        ui,
                                        nr,
                                        &track.track_number.map_or_else(
                                            || (index + 1).to_string(),
                                            |n| n.to_string(),
                                        ),
                                        12.,
                                        dim(),
                                    );
                                }
                            }
                            Column::Title => text(
                                ui,
                                cell,
                                &track.title,
                                14.,
                                if active { mint() } else { ink() },
                            ),
                            Column::Artist => text(ui, cell, &track.artist, 13., muted()),
                            Column::Album => text(
                                ui,
                                cell,
                                if track.album.is_empty() {
                                    "—"
                                } else {
                                    &track.album
                                },
                                13.,
                                dim(),
                            ),
                            Column::Duration => center(
                                ui,
                                rect(x + w - 60., row.top(), 60., ROW),
                                &duration(track.duration_ms),
                                12.,
                                muted(),
                            ),
                            Column::File => text(ui, cell, &track.file_name, 13., dim()),
                            Column::Order => {}
                        }
                    }
                    res.on_hover_text(&track.path)
                        .context_menu(|ui| self.song_menu(ui, id));
                }
            });
        }
        let rows = rect(x, 113., w, (area.height() - 118.).max(0.));
        if rows.width() >= 56. && rows.height() >= 56. {
            self.locate_button(ui, rows);
        }
    }

    fn locate_button(&mut self, ui: &mut Ui, rows: Rect) {
        let at = rows.right_bottom() - vec2(36., 36.);
        let hit = Rect::from_center_size(at, Vec2::splat(40.));
        let response = ui
            .interact(hit, ui.id().with("定位到当前播放"), Sense::click())
            .on_hover_text("定位到当前播放");
        let fill = if response.hovered() || response.has_focus() {
            raised()
        } else {
            panel()
        };
        ui.painter().circle_filled(at, 20., fill);
        ui.painter()
            .circle_stroke(at, 20., Stroke::new(1_f32, line()));
        center(
            ui,
            hit,
            ph::CROSSHAIR,
            18.,
            if self.player.track_id.is_some() {
                mint()
            } else if response.hovered() {
                ink()
            } else {
                muted()
            },
        );
        if response.clicked() {
            self.locate_playing();
        }
    }

    pub(crate) fn locate_playing(&mut self) {
        let Some(id) = self.player.track_id else {
            self.notice = Some(("当前没有正在播放的歌曲".into(), false, Instant::now()));
            return;
        };
        if let Some(row) = self.view.reveal(id) {
            if matches!(self.view.source, Source::All) {
                self.tab = 0;
            }
            self.view.scroll_to = Some(row);
        } else {
            self.notice = Some(("这首歌已经不在曲库里".into(), true, Instant::now()));
        }
    }
}

fn like_tip(stars: u8, local_only: bool) -> &'static str {
    match (stars == 5, local_only) {
        (true, true) => "取消喜欢，只记在曲匣里",
        (true, false) => "取消喜欢",
        (false, true) => "喜欢，只记在曲匣里",
        (false, false) => "喜欢",
    }
}

pub(crate) fn row_offset(row: usize, viewport: f32, rows: usize) -> f32 {
    let content = rows as f32 * ROW;
    let max_offset = (content - viewport).max(0.);
    (row as f32 * ROW - (viewport - ROW) * 0.5).clamp(0., max_offset)
}

const SIDE_MIN: f32 = 168.;
const SIDE_MAX: f32 = 420.;
const LYRICS_MIN: f32 = 220.;
const LYRICS_MAX: f32 = 480.;
const CENTER_MIN: f32 = 360.;

// 窄窗口先收起歌词，再压缩侧栏，保证中间列表仍可操作。
fn fit_panes(w: f32, lyrics_on: bool, side: f32, lyrics: f32) -> (f32, f32) {
    let mut side = side.clamp(SIDE_MIN, SIDE_MAX);
    let mut lyrics = if lyrics_on {
        lyrics.clamp(LYRICS_MIN, LYRICS_MAX)
    } else {
        0.
    };
    if lyrics > 0. && w - side - lyrics < CENTER_MIN {
        lyrics = (w - side - CENTER_MIN).max(0.);
        if lyrics < LYRICS_MIN {
            lyrics = 0.;
        }
    }
    let max_side = (w - CENTER_MIN - lyrics).clamp(SIDE_MIN, SIDE_MAX);
    side = side.min(max_side);
    (side, lyrics)
}

fn splitter(ui: &mut Ui, x: f32, h: f32, id: &str) -> Option<(f32, bool)> {
    let hit = rect(x - 4., 0., 8., h);
    let res = ui.interact(hit, ui.id().with(id), Sense::drag());
    if res.hovered() || res.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        ui.painter().vline(x, 0.0..=h, Stroke::new(2_f32, mint()));
    }
    if res.dragged() || res.drag_stopped() {
        Some((res.drag_delta().x, res.drag_stopped()))
    } else {
        None
    }
}

fn folder_row(
    ui: &mut Ui,
    node: &FolderNode,
    level: usize,
    app: &PlayerApp,
    choice: &mut Option<Source>,
) {
    let (row, res) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let x = row.left() + 8. + (level.min(6) as f32) * 12.;
    let active = !app.audio_open
        && matches!(&app.view.source,Source::Folder(id,path) if *id==node.root_id && *path==node.path);
    let open = ui.data(|d| d.get_temp::<bool>(res.id)).unwrap_or(true);
    if active || res.hovered() {
        ui.painter()
            .rect_filled(row, 6., if active { active_fill() } else { raised() });
    }
    if !node.children.is_empty() {
        center(
            ui,
            rect(x - 6., row.top(), 18., 32.),
            if open {
                ph::CARET_DOWN
            } else {
                ph::CARET_RIGHT
            },
            12.,
            muted(),
        );
    }
    center(
        ui,
        rect(x + 10., row.top(), 22., 32.),
        if active { ph::FOLDER_OPEN } else { ph::FOLDER },
        16.,
        if active { mint() } else { dim() },
    );
    text(
        ui,
        rect(x + 36., row.top(), row.right() - x - 41., 32.),
        &node.name,
        13.,
        if active { mint() } else { muted() },
    );
    if res.clicked() {
        if res.interact_pointer_pos().is_some_and(|p| p.x < x + 14.) && !node.children.is_empty() {
            ui.data_mut(|d| d.insert_temp(res.id, !open));
        } else {
            *choice = Some(Source::Folder(node.root_id, node.path.clone()));
        }
    }
    res.on_hover_text(&node.path);
    if open {
        for child in &node.children {
            folder_row(ui, child, level + 1, app, choice);
        }
    }
}
