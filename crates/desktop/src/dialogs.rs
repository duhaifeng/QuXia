use crate::{theme::*, Cmd, PlayerApp, Source};
use eframe::egui::*;
use egui_phosphor::regular as ph;
use quxia_core::{files, TagEdit, Track};

// Hold the original targets until confirmation, even if the library changes underneath.
pub enum Dialog {
    Playlist(String),
    Edit(Box<Track>, [String; 5]),
    Rename(Box<Track>, String),
    Delete(Vec<Track>),
}

impl PlayerApp {
    pub(crate) fn set_liked(&mut self, ids: Vec<i64>, liked: bool) {
        if ids.is_empty() {
            return;
        }
        if self.readonly {
            self.notice = Some((
                "只读模式不能修改曲库或补全文件".into(),
                true,
                std::time::Instant::now(),
            ));
            return;
        }
        self.send(Cmd::Like(ids, liked));
    }

    fn chosen(&self) -> Vec<i64> {
        self.view
            .rows
            .iter()
            .map(|&i| self.view.catalog.tracks[i].id)
            .filter(|id| self.view.selected.contains(id))
            .collect()
    }

    pub fn song_menu(&mut self, ui: &mut Ui, id: i64) {
        let Some(track) = self.view.track(id).cloned() else {
            return;
        };
        ui.set_min_width(176.);
        if ui.button(format!("{}   播放", ph::PLAY)).clicked() {
            self.send(Cmd::Play(self.view.ids(), id));
            ui.close();
        }
        if ui.button(format!("{}   喜欢", ph::HEART)).clicked() {
            self.set_liked(self.chosen(), true);
            ui.close();
        }
        if ui
            .button(format!("{}   取消喜欢", ph::HEART_BREAK))
            .clicked()
        {
            self.set_liked(self.chosen(), false);
            ui.close();
        }
        if self.readonly {
            return;
        }
        ui.menu_button(format!("{}   添加到播放列表", ph::LIST_PLUS), |ui| {
            if self.view.catalog.playlists.is_empty() {
                ui.label("请先新建播放列表");
            }
            ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                let mut target = None;
                for p in &self.view.catalog.playlists {
                    if ui.button(&p.name).clicked() {
                        target = Some(p.id);
                    }
                }
                if let Some(list) = target {
                    self.send(Cmd::AddTo(list, self.chosen()));
                    ui.close();
                }
            });
        });
        if let Source::Playlist(list) = self.view.source {
            if ui.button(format!("{}   从列表移除", ph::X)).clicked() {
                self.send(Cmd::RemoveFrom(list, self.chosen()));
                ui.close();
            }
        }
        ui.separator();
        let single = self.view.selected.len() == 1;
        if single && track.cue_index.is_none() {
            if ui.button(format!("{}   编辑标签", ph::TAG)).clicked() {
                let fields = [
                    track.title.clone(),
                    track.artist.clone(),
                    track.album.clone(),
                    track
                        .track_number
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                    track.genre.clone(),
                ];
                self.dialog = Some(Dialog::Edit(Box::new(track.clone()), fields));
                ui.close();
            }
            if ui
                .button(format!("{}   补全歌词和信息", ph::SPARKLE))
                .clicked()
            {
                self.send(Cmd::Enrich(track.clone()));
                ui.close();
            }
            if ui
                .button(format!("{}   重命名", ph::PENCIL_SIMPLE))
                .clicked()
            {
                self.dialog = Some(Dialog::Rename(
                    Box::new(track.clone()),
                    files::suggested_file_name(&track),
                ));
                ui.close();
            }
            if ui
                .button(format!("{}   移动到文件夹", ph::FOLDER_OPEN))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("移动到文件夹")
                    .pick_folder()
                {
                    self.send(Cmd::Move(
                        track.clone(),
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }
        }
        if self
            .view
            .selected
            .iter()
            .any(|id| self.view.track(*id).is_some_and(|t| t.cue_index.is_some()))
        {
            ui.weak("CUE 分轨不能单独修改文件");
        } else if ui
            .button(
                RichText::new(format!("{}   从磁盘删除…", ph::TRASH)).color(crate::theme::danger()),
            )
            .clicked()
        {
            let targets = self
                .chosen()
                .into_iter()
                .filter_map(|id| self.view.track(id).cloned())
                .collect();
            self.dialog = Some(Dialog::Delete(targets));
            ui.close();
        }
    }

    pub fn show_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut confirm = false;
        let mut cancel = false;
        let modal = Modal::new(Id::new("file-action")).show(ctx, |ui| {
            ui.set_width(390.);
            let (heading, label) = match &dialog {
                Dialog::Playlist(_) => ("新建播放列表", "创建"),
                Dialog::Rename(..) => ("重命名文件", "重命名"),
                Dialog::Edit(..) => ("编辑歌曲标签", "写入文件"),
                Dialog::Delete(_) => ("从磁盘删除", "永久删除"),
            };
            ui.heading(heading);
            ui.add_space(10.);
            let valid;
            let mut danger = false;
            match &mut dialog {
                Dialog::Playlist(name) => {
                    ui.add(
                        TextEdit::singleline(name)
                            .hint_text("播放列表名称")
                            .desired_width(f32::INFINITY),
                    );
                    valid = !name.trim().is_empty();
                }
                Dialog::Rename(track, name) => {
                    ui.weak(&track.file_name);
                    ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY));
                    valid = !name.trim().is_empty()
                        && name.trim() != track.file_name
                        && std::path::Path::new(name.trim()).extension()
                            == std::path::Path::new(&track.file_name).extension();
                    ui.weak("请保留原文件扩展名");
                }
                Dialog::Edit(track, fields) => {
                    ui.weak(&track.file_name);
                    Grid::new("tags").spacing([18., 9.]).show(ui, |ui| {
                        for (label, val) in ["标题", "艺人", "专辑", "曲号", "流派"]
                            .into_iter()
                            .zip(fields.iter_mut())
                        {
                            ui.label(label);
                            ui.add(TextEdit::singleline(val).desired_width(310.));
                            ui.end_row();
                        }
                    });
                    valid = !fields[0].trim().is_empty()
                        && ((fields[3].is_empty() && track.track_number.is_none())
                            || fields[3].parse::<u32>().is_ok());
                    if !valid {
                        ui.colored_label(crate::theme::danger(), "标题不能为空，曲号需为非负整数");
                    }
                }
                Dialog::Delete(tracks) => {
                    danger = true;
                    valid = !tracks.is_empty();
                    ui.colored_label(
                        crate::theme::danger(),
                        format!(
                            "将永久删除 {} 个音频文件及其同名歌词，无法撤销。",
                            tracks.len()
                        ),
                    );
                    ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                        for track in tracks {
                            ui.add(Label::new(&track.path).wrap());
                        }
                    });
                }
            }
            ui.add_space(14.);
            ui.horizontal(|ui| {
                cancel = ui.button("取消").clicked();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = Button::new(RichText::new(label).color(if danger {
                        bg()
                    } else {
                        on_mint()
                    }))
                    .fill(if danger {
                        crate::theme::danger()
                    } else {
                        mint()
                    });
                    confirm = ui.add_enabled(valid, button).clicked();
                });
            });
        });
        if cancel || modal.should_close() {
            return;
        }
        if !confirm {
            self.dialog = Some(dialog);
            return;
        }
        self.send(match dialog {
            Dialog::Playlist(name) => Cmd::CreatePlaylist(name),
            Dialog::Rename(track, name) => Cmd::Rename(*track, name),
            Dialog::Delete(tracks) => Cmd::Delete(tracks),
            Dialog::Edit(track, [title, artist, album, number, genre]) => {
                let edit = TagEdit {
                    title: (track.title != title).then_some(title),
                    artist: (track.artist != artist).then_some(artist),
                    album: (track.album != album).then_some(album),
                    genre: (track.genre != genre).then_some(genre),
                    track_number: number
                        .parse()
                        .ok()
                        .filter(|n| Some(*n) != track.track_number),
                    year: None,
                    disc_number: None,
                    album_artist: None,
                };
                Cmd::Edit(*track, edit)
            }
        });
    }
}
