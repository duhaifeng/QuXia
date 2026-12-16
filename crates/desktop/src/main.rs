mod browser;
mod dialogs;
mod theme;
mod ui;
mod worker;

use browser::{Browser, Column, Source};
use eframe::egui;
use quxia_core::{Library, LyricsPayload, PlayerSnapshot, Settings, Track};
use std::{
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};
use worker::{Cmd, Event};

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icon.png"))
        .expect("QuXia icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180., 760.])
            .with_min_inner_size([820., 540.])
            .with_icon(icon)
            .with_app_id("quxia"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "QuXia",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            let dir = std::env::var_os("QUXIA_DATA_DIR")
                .map(Into::into)
                .unwrap_or_else(Library::default_data_dir);
            let readonly = std::env::var("QUXIA_READ_ONLY").as_deref() == Ok("1");
            let (tx, rx) = worker::start(cc.egui_ctx.clone(), dir, readonly);
            Ok(Box::new(PlayerApp::new(tx, rx, readonly)))
        }),
    )
}

struct PlayerApp {
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
    view: Browser,
    settings: Settings,
    player: PlayerSnapshot,
    playing_track: Option<Track>,
    cover: Option<egui::TextureHandle>,
    lyrics: Option<LyricsPayload>,
    follow: bool,
    line: Option<usize>,
    loading: bool,
    readonly: bool,
    tab: usize,
    dialog: Option<dialogs::Dialog>,
    notice: Option<(String, bool, Instant)>,
    volume_before_mute: f32,
    seek: Option<f32>,
}

impl PlayerApp {
    fn new(tx: Sender<Cmd>, rx: Receiver<Event>, readonly: bool) -> Self {
        Self {
            tx,
            rx,
            readonly,
            view: Browser::default(),
            settings: Settings::default(),
            player: PlayerSnapshot {
                track_id: None,
                playing: false,
                position_ms: 0,
                duration_ms: 0,
                volume: 0.85,
                queue: Vec::new(),
                queue_index: None,
            },
            playing_track: None,
            cover: None,
            lyrics: None,
            follow: true,
            line: None,
            loading: true,
            tab: 0,
            dialog: None,
            notice: None,
            volume_before_mute: 0.85,
            seek: None,
        }
    }

    fn send(&mut self, cmd: Cmd) {
        if self.tx.send(cmd).is_err() {
            self.notice = Some((
                "曲库服务已停止，请重新打开应用".into(),
                true,
                Instant::now(),
            ));
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Settings(settings) => self.settings = settings,
                Event::Catalog(catalog) => {
                    self.view.replace(catalog);
                    self.loading = false;
                    if let Some(t) = self.player.track_id.and_then(|id| self.view.track(id)) {
                        self.playing_track = Some(t.clone());
                    }
                }
                Event::Player(player) => {
                    if self.player.track_id != player.track_id {
                        self.playing_track =
                            player.track_id.and_then(|id| self.view.track(id)).cloned();
                        self.lyrics = None;
                        self.cover = None;
                        self.line = None;
                        self.follow = true;
                        self.seek = None;
                    }
                    self.player = player;
                }
                Event::Media(id, image, lyrics) => {
                    if Some(id) != self.player.track_id {
                        continue;
                    }
                    self.cover = image
                        .map(|img| ctx.load_texture("cover", img, egui::TextureOptions::LINEAR));
                    self.lyrics = Some(lyrics);
                    self.line = None;
                }
                Event::Info(msg) => self.notice = Some((msg, false, Instant::now())),
                Event::Error(error) => {
                    self.loading = false;
                    self.notice = Some((error, true, Instant::now()));
                }
            }
        }
    }

    fn toggle(&mut self) {
        if self.player.track_id.is_some() {
            self.send(Cmd::Toggle);
        } else if let Some(id) = self
            .view
            .rows
            .iter()
            .map(|&i| self.view.catalog.tracks[i].id)
            .find(|id| self.view.selected.contains(id))
            .or_else(|| {
                self.view
                    .rows
                    .first()
                    .map(|&i| self.view.catalog.tracks[i].id)
            })
        {
            self.send(Cmd::Play(self.view.ids(), id));
        }
    }
}

impl eframe::App for PlayerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG))
            .show(ctx, |ui| {
                self.layout(ui);
            });
        self.show_dialog(ctx);
        if let Some((msg, error, start)) = &self.notice {
            let timeout = Duration::from_secs(if *error { 8 } else { 3 });
            if start.elapsed() >= timeout {
                self.notice = None;
            } else {
                ctx.request_repaint_after(timeout.saturating_sub(start.elapsed()));
                egui::Area::new("notice".into())
                    .anchor(egui::Align2::CENTER_BOTTOM, [0., -102.])
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style())
                            .inner_margin(12.)
                            .show(ui, |ui| {
                                ui.set_max_width(470.);
                                ui.colored_label(
                                    if *error { theme::DANGER } else { theme::MINT },
                                    msg,
                                );
                            });
                    });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::Catalog;
    use quxia_core::Track;

    fn song(id: i64, title: &str) -> Track {
        Track {
            id,
            title: title.into(),
            artist: "云".into(),
            album: "Blue".into(),
            folder: "/music/a".into(),
            root_id: 1,
            path: format!("/music/a/{title}.wav"),
            file_version: None,
            cue_path: None,
            cue_index: None,
            start_ms: 0,
            end_ms: None,
            album_artist: String::new(),
            track_number: None,
            disc_number: None,
            duration_ms: 120000,
            year: None,
            genre: String::new(),
            has_cover: false,
            has_lyrics: false,
            file_name: format!("{title}.wav"),
        }
    }

    #[test]
    fn cancelling_delete_never_sends_a_disk_command() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (_, events) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, events, false);
        app.dialog = Some(dialogs::Dialog::Delete(vec![song(1, "原曲")]));
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.show_dialog(ctx));
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        });
        let _ = ctx.run(input, |ctx| app.show_dialog(ctx));
        assert!(app.dialog.is_none());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn large_catalog_only_paints_visible_rows_and_double_clicks_once() {
        use egui::{pos2, vec2, Context, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = Context::default();
        let (tx, commands) = std::sync::mpsc::channel();
        let (_, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        app.view.replace(Catalog {
            tracks: (1..=100_000).map(|id| song(id, "sample")).collect(),
            ..Default::default()
        });
        let pos = pos2(341., 130.);
        for frame in 0..5 {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.))),
                time: Some(frame as f64 * 0.045),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if frame > 0 {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: frame % 2 == 1,
                    modifiers: Modifiers::default(),
                });
            }
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            });
            assert!(out.shapes.len() < 600);
            if frame == 2 {
                assert!(app.view.selected.contains(&1));
                assert!(commands.try_recv().is_err());
            }
        }
        assert!(matches!(commands.try_recv(),Ok(Cmd::Play(ids,1)) if ids.len()==100_000));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn queue_follows_sort_and_search_without_losing_playing_song() {
        let mut view = Browser::default();
        view.replace(Catalog {
            tracks: vec![song(3, "春天"), song(7, "久"), song(1, "秋天")],
            ..Catalog::default()
        });
        view.search = "天".into();
        view.filter();
        assert_eq!(view.ids(), vec![3, 1]);
        view.sort_by(Column::Title);
        assert_eq!(view.ids(), vec![1, 3]);
        assert_eq!(view.track(7).unwrap().title, "久");
        view.search = "blUE".into();
        view.filter();
        assert_eq!(view.rows.len(), 3);
    }

    #[test]
    fn folder_filter_observes_directory_boundaries_and_playlist_order() {
        let mut view = Browser::default();
        let mut catalog = Catalog::default();
        let mut other = song(1, "A");
        other.folder = "/music/ab".into();
        catalog.tracks = vec![other, song(2, "B")];
        catalog.members.insert(9, vec![2, 1]);
        view.replace(catalog);
        view.open(Source::Folder(1, "/music/a".into()));
        assert_eq!(view.ids(), vec![2]);
        view.open(Source::Playlist(9));
        assert_eq!(view.ids(), vec![2, 1]);
    }
}
