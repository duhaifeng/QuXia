mod browser;
mod dialogs;
mod media_keys;
mod theme;
mod ui;
mod worker;

use browser::{Browser, Column, Source};
use eframe::egui;
use media_keys::{transport_for, MediaKeys, Transport};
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
            // 只在没有上次记录时用。记下的大小在数据目录的 app.ron，由 eframe 的 persistence 读写。
            .with_inner_size([1180., 760.])
            .with_min_inner_size([820., 540.])
            .with_title("曲匣")
            .with_icon(icon)
            .with_app_id("quxia"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let mut playback_worker = None;
    let result = eframe::run_native(
        "QuXia",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            let dir = std::env::var_os("QUXIA_DATA_DIR")
                .map(Into::into)
                .unwrap_or_else(Library::default_data_dir);
            let readonly = std::env::var("QUXIA_READ_ONLY").as_deref() == Ok("1");
            let (tx, rx, worker) = worker::start(cc.egui_ctx.clone(), dir, readonly);
            playback_worker = Some(worker);
            let mut app = PlayerApp::new(tx, rx, readonly);
            app.media_keys = MediaKeys::attach(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    );
    // 窗口释放命令发送端后，播放线程才会写入最后的进度。
    if let Some(worker) = playback_worker {
        if worker.join().is_err() {
            eprintln!("[播放] 播放线程异常退出");
        }
    }
    result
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
    seek_pending: bool,
    seek_deadline: Option<Instant>,
    settings_open: bool,
    audio_advanced: bool,
    metadata_note: Option<String>,
    metadata_busy: bool,
    output_devices: Vec<String>,
    audio_dirty: bool,
    revealed: Option<i64>,
    media_keys: Option<MediaKeys>,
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
                audio: None,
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
            seek_pending: false,
            seek_deadline: None,
            settings_open: false,
            audio_advanced: false,
            metadata_note: None,
            metadata_busy: false,
            output_devices: Vec::new(),
            audio_dirty: false,
            revealed: None,
            media_keys: None,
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
                Event::Settings(settings) => {
                    if settings.scheme != self.settings.scheme {
                        theme::apply(ctx, settings.scheme);
                    }
                    self.settings = settings;
                }
                Event::Metadata(text) => {
                    self.metadata_busy = false;
                    self.metadata_note = Some(text.clone());
                    self.notice = Some((text, false, Instant::now()));
                }
                Event::OutputDevices(devices) => self.output_devices = devices,
                Event::Catalog(catalog) => {
                    self.view.replace(catalog);
                    self.loading = false;
                    if let Some(t) = self.player.track_id.and_then(|id| self.view.track(id)) {
                        self.playing_track = Some(t.clone());
                    }
                    // 同一首歌只定位一次，重新扫描时不把正在看的列表拽走。
                    self.reveal_current();
                }
                Event::Player(player) => {
                    let track_changed = self.player.track_id != player.track_id;
                    if track_changed {
                        self.playing_track =
                            player.track_id.and_then(|id| self.view.track(id)).cloned();
                        self.lyrics = None;
                        self.cover = None;
                        self.line = None;
                        self.follow = true;
                        self.seek = None;
                        self.seek_pending = false;
                        self.seek_deadline = None;
                    }
                    self.player = player;
                    if track_changed {
                        self.reveal_current();
                    }
                    if self.seek_pending {
                        let target = self.seek.map_or(0, |fraction| {
                            (fraction * self.player.duration_ms as f32) as u64
                        });
                        let landed = self.player.position_ms.abs_diff(target) <= 1000;
                        let expired = self
                            .seek_deadline
                            .is_some_and(|deadline| Instant::now() >= deadline);
                        if landed || expired {
                            self.seek = None;
                            self.seek_pending = false;
                            self.seek_deadline = None;
                        }
                    }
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

    // 系统媒体键不进窗口，从 MPRIS 收。播放中的 Play、暂停中的 Pause 不再翻一次状态。
    fn handle_media_keys(&mut self) {
        let commands = self
            .media_keys
            .as_ref()
            .map(|keys| std::iter::from_fn(|| keys.poll()).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Some(keys) = &mut self.media_keys {
            keys.sync(&self.player, self.playing_track.as_ref());
        }
        for command in commands {
            match transport_for(command, self.player.playing) {
                Some(Transport::Toggle) => self.toggle(),
                Some(Transport::Next) => self.send(Cmd::Next),
                Some(Transport::Previous) => self.send(Cmd::Prev),
                None => {}
            }
        }
    }

    fn reveal_current(&mut self) {
        let Some(id) = self.player.track_id else {
            return;
        };
        if self.revealed == Some(id) || self.view.track(id).is_none() {
            return;
        }
        self.locate_playing();
        self.revealed = Some(id);
    }
}

impl eframe::App for PlayerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        self.handle_media_keys();
        if self.seek_pending
            && self
                .seek_deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.seek = None;
            self.seek_pending = false;
            self.seek_deadline = None;
        } else if let Some(deadline) = self.seek_deadline {
            ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::bg()))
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
                                    if *error {
                                        theme::danger()
                                    } else {
                                        theme::mint()
                                    },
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
            stars: 0,
        }
    }

    fn audio_panel_test(size: egui::Vec2) -> (impl FnMut(&str) -> egui::FullOutput, Receiver<Cmd>) {
        let (tx, commands) = std::sync::mpsc::channel();
        let (_, events) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, events, false);
        app.settings.audio.device = Some("USB Audio Device ".repeat(12));
        app.loading = false;
        app.view.search = "晴".into();
        app.view.replace(Catalog {
            tracks: vec![song(1, "晴天"), song(2, "秋天")],
            folders: vec![quxia_core::FolderNode {
                name: "本地音乐".into(),
                path: "/music/a".into(),
                root_id: 1,
                children: vec![],
            }],
            ..Default::default()
        });
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut paint = move |pos, pressed, wheel: Option<f32>| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(delta) = wheel {
                input.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., delta),
                    modifiers: Default::default(),
                });
            }
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            })
        };
        let settings_btn = egui::pos2(size.x - 34., size.y - 44.);
        let lyrics_btn = egui::pos2(size.x - 66., size.y - 44.);
        let locate = |out: &egui::FullOutput, label: &str, visible: bool| {
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t)
                    if t.galley.text() == label
                        && (!visible
                            || s.clip_rect.contains(t.visual_bounding_rect().center())) =>
                {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        let click = move |label: &str| {
            let mut out = paint(settings_btn, None, None);
            let at = if label == "设置按钮" {
                settings_btn
            } else if label == "歌词按钮" {
                lyrics_btn
            } else {
                let wheel_at = egui::pos2(size.x * 0.55, size.y * 0.42);
                let mut found = None;
                for pass in 0..2 {
                    let delta = if pass == 0 { -140. } else { 140. };
                    for _ in 0..36 {
                        if let Some(pos) = locate(&out, label, true) {
                            found = Some(pos);
                            break;
                        }
                        out = paint(wheel_at, None, Some(delta));
                    }
                    if found.is_some() {
                        break;
                    }
                }
                found.unwrap_or_else(|| panic!("窗口 {size:?} 应显示{label}"))
            };
            for pressed in [None, Some(true), Some(false)] {
                paint(at, pressed, None);
            }
            paint(settings_btn, None, None)
        };
        (click, commands)
    }

    #[test]
    fn settings_page_replaces_both_panes_and_returns_through_library_navigation() {
        let (mut click, commands) = audio_panel_test(egui::vec2(1180., 760.));
        let shown = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().any(|s| {
                matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == label
                    && s.clip_rect.contains(t.visual_bounding_rect().center()))
            })
        };
        let page = click("设置按钮");
        assert!(matches!(commands.try_recv(), Ok(Cmd::OutputDevices)));
        assert!(!shown(&page, "正在播放") && !shown(&page, "晴天"));
        for title in ["返回", "设置", "外观", "自动补全", "文件夹", "未在播放"] {
            assert!(shown(&page, title), "设置页应保留{title}");
        }
        assert!(shown(&page, "深色") && shown(&page, "浅色"));
        // 单页滚动：音效区在下方，滚到可见后仍在同一页。
        let scrolled = click("启用音效");
        assert!(shown(&scrolled, "启用音效"));
        assert!(!shown(&scrolled, "正在播放"));
        let list = click("返回");
        assert!(shown(&list, "正在播放") && shown(&list, "晴天") && !shown(&list, "秋天"));
        for (entry, title) in [
            ("本地音乐", "a"),
            ("专辑", "Blue"),
            ("艺人", "云"),
            ("播放列表", "我喜欢"),
            ("全部歌曲", "2 首歌曲"),
            ("文件夹", "a"),
        ] {
            click("设置按钮");
            let out = click(entry);
            assert!(
                !shown(&out, "启用音效") && shown(&out, "正在播放"),
                "{entry}"
            );
            assert!(shown(&out, title), "{entry} 应打开 {title}");
        }
        click("歌词按钮");
        click("设置按钮");
        let list = click("返回");
        assert!(shown(&list, "晴天") && !shown(&list, "正在播放"));
    }

    #[test]
    fn quality_controls_work_from_scrolled_settings_page() {
        let (mut click, commands) = audio_panel_test(egui::vec2(900., 1200.));
        let output = click("设置按钮");
        assert!(matches!(commands.try_recv(), Ok(Cmd::OutputDevices)));
        let visible = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t)
                    if t.galley.text().contains(label)
                        && shape.clip_rect.contains(t.visual_bounding_rect().center()))
            })
        };
        assert!(visible(&output, "外观") && visible(&output, "自动补全"));
        assert!(!visible(&output, "归零"), "默认应收起专业调节");
        for (label, enabled, wide, focus) in [
            ("人声", true, false, false),
            ("声场拓宽", true, true, false),
            ("低频聚焦", true, true, true),
            ("启用音效", false, true, true),
            ("声场拓宽", false, false, true),
            ("声场拓宽", true, true, true),
            ("低音增强", true, true, true),
        ] {
            click(label);
            let Ok(Cmd::Audio {
                settings,
                save: true,
            }) = commands.try_recv()
            else {
                panic!("点击{label}后应保存音效");
            };
            let fx = settings.effects;
            assert_eq!(fx.preset, quxia_core::effects::Preset::Vocal);
            assert_eq!(
                (fx.enabled, fx.stereo_widen, fx.bass_focus),
                (enabled, wide, focus),
                "{label}"
            );
            assert_eq!(fx.bass_boost, label == "低音增强");
        }
        click("启用音效");
        assert!(
            matches!(commands.try_recv(), Ok(Cmd::Audio { settings, .. }) if !settings.effects.enabled)
        );
        click("等响对比");
        assert!(
            matches!(commands.try_recv(), Ok(Cmd::Audio { settings, save: true })
            if !settings.effects.enabled && settings.effects.match_level)
        );
        click("自动补全");
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if !settings.auto_enrich
        ));
    }

    #[test]
    fn long_audio_device_does_not_push_rate_out_of_view() {
        let (mut click, _) = audio_panel_test(egui::vec2(900., 1200.));
        click("设置按钮");
        let output = click("自动 · 跟随音源");
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "自动 · 跟随音源"
                && t.visual_bounding_rect().right() < 900.
                && s.clip_rect.contains_rect(t.visual_bounding_rect()))));
    }

    #[test]
    fn audio_details_only_expand_for_manual_tuning() {
        let (mut panel, commands) = audio_panel_test(egui::vec2(1180., 1100.));
        // 「归零」在展开后的均衡器顶部，比页底的「预放大」更不易被裁切。
        let mut click = |label: &str| {
            panel(label).shapes.iter().any(|s| {
                matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == "归零")
            })
        };
        assert!(!click("设置按钮"));
        assert!(matches!(commands.try_recv(), Ok(Cmd::OutputDevices)));
        assert!(click("专业调节"));
        assert!(!click("专业调节"));
        assert!(commands.try_recv().is_err());
        assert!(click("自定义"));
        assert!(
            matches!(commands.try_recv(), Ok(Cmd::Audio { settings, save: true })
            if settings.effects.enabled && settings.effects.preset == quxia_core::effects::Preset::Custom)
        );
        click("设置按钮");
        assert!(!click("设置按钮"));
        assert!(matches!(commands.try_recv(), Ok(Cmd::OutputDevices)));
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
    fn dragging_splitters_resizes_side_panes_and_saves_on_release() {
        use egui::{pos2, vec2, Context, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = Context::default();
        let (tx, commands) = std::sync::mpsc::channel();
        let (_, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        app.view.replace(Catalog {
            tracks: vec![song(1, "sample")],
            ..Default::default()
        });
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.));
        let paint = |app: &mut PlayerApp, input: RawInput| {
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            });
        };
        paint(
            &mut app,
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );
        let start = pos2(208., 240.);
        for (frame, pos, pressed) in [
            (1, start, None),
            (2, start, Some(true)),
            (3, pos2(248., 240.), Some(true)),
            (4, pos2(248., 240.), Some(false)),
        ] {
            let mut input = RawInput {
                screen_rect: Some(screen),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            paint(&mut app, input);
        }
        assert!(
            app.settings.sidebar_width > 230.,
            "侧栏宽度没有跟着拖动变化：{}",
            app.settings.sidebar_width
        );
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(s)) if (s.sidebar_width - app.settings.sidebar_width).abs() < 0.1
        ));

        let start = pos2(1180. - app.settings.lyrics_width, 240.);
        for (frame, pos, pressed) in [
            (5, start, None),
            (6, start, Some(true)),
            (7, pos2(start.x - 40., 240.), Some(true)),
            (8, pos2(start.x - 40., 240.), Some(false)),
        ] {
            let mut input = RawInput {
                screen_rect: Some(screen),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            paint(&mut app, input);
        }
        assert!(
            app.settings.lyrics_width > 310.,
            "歌词栏宽度没有跟着拖动变化：{}",
            app.settings.lyrics_width
        );
    }

    #[test]
    fn dragging_the_seek_bar_keeps_preview_and_plays_from_the_drop_point() {
        use egui::{pos2, vec2, Context, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = Context::default();
        let (tx, commands) = std::sync::mpsc::channel();
        let (events, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        app.view.replace(Catalog {
            tracks: vec![song(1, "sample")],
            ..Default::default()
        });
        app.player.track_id = Some(1);
        app.player.playing = true;
        app.player.duration_ms = 120_000;
        app.player.position_ms = 12_000;
        app.playing_track = Some(song(1, "sample"));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.));
        let paint = |app: &mut PlayerApp, input: RawInput| {
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            });
        };
        paint(
            &mut app,
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );
        let length = (1180. * 0.44_f32).min(620.);
        let start = 1180. / 2. - length / 2.;
        let bar_left = start + 48.;
        let bar_width = length - 96.;
        let y = 760. - 88. + 54. + 11.;
        let at = |fraction: f32| pos2(bar_left + bar_width * fraction, y);
        let step = |frame: i32, pos: egui::Pos2, pressed: Option<bool>| {
            let mut input = RawInput {
                screen_rect: Some(screen),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            input
        };
        paint(&mut app, step(1, at(0.1), None));
        paint(&mut app, step(2, at(0.1), Some(true)));
        paint(&mut app, step(3, at(0.35), None));
        paint(&mut app, step(4, at(0.6), None));
        app.player.position_ms = 12_400;
        paint(&mut app, step(5, at(0.8), None));
        let preview = app.seek.expect("拖动过程中进度条应停在指针位置");
        assert!(
            (preview - 0.8).abs() < 0.05,
            "拖动预览被播放进度拽回去了：{preview}"
        );
        paint(&mut app, step(6, at(0.8), Some(false)));
        match commands.try_recv() {
            Ok(Cmd::Seek(ms)) => assert!(
                ms.abs_diff(96_000) < 4_000,
                "松手后跳到了 {ms}ms，不是拖到的位置"
            ),
            Ok(_) => panic!("松手后发出的不是跳转命令"),
            Err(_) => panic!("松手后没有发出跳转"),
        }
        assert!(commands.try_recv().is_err());
        let mut stale = app.player.clone();
        stale.position_ms = 12_400;
        events.send(Event::Player(stale)).unwrap();
        app.receive(&ctx);
        paint(&mut app, step(7, at(0.8), None));
        let held = app.seek.expect("跳转完成前进度条应停在松手位置");
        assert!(
            (held - 0.8).abs() < 0.05,
            "松手后进度条弹回了播放位置：{held}"
        );
        let mut landed = app.player.clone();
        landed.position_ms = 96_000;
        events.send(Event::Player(landed)).unwrap();
        app.receive(&ctx);
        paint(&mut app, step(8, at(0.8), None));
        assert!(app.seek.is_none(), "跳转到位后预览没有交还给播放进度");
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
        let mut liked = song(3, "心");
        liked.stars = 5;
        let mut four = song(4, "四星");
        four.stars = 4;
        view.replace(Catalog {
            tracks: vec![liked, four, song(5, "无")],
            ..Catalog::default()
        });
        view.open(Source::Liked);
        assert_eq!(view.ids(), vec![3]);
        assert_eq!(view.title(), "我喜欢");
    }

    #[test]
    fn locating_the_playing_song_scrolls_to_its_row() {
        let mut view = Browser::default();
        view.replace(Catalog {
            tracks: vec![song(1, "a"), song(2, "b"), song(3, "c")],
            ..Catalog::default()
        });
        view.open(Source::Album("Blue".into()));
        view.search = "没有".into();
        view.filter();
        assert!(view.rows.is_empty());
        assert_eq!(view.reveal(2), Some(1));
        assert!(matches!(view.source, Source::Album(_)));
        assert!(view.search.is_empty());
        view.open(Source::Folder(1, "/elsewhere".into()));
        assert_eq!(view.reveal(2), Some(1));
        assert!(matches!(view.source, Source::All));
        assert_eq!(view.reveal(99), None);
        assert_eq!(ui::row_offset(0, 200., 10), 0.);
        assert!((ui::row_offset(8, 200., 20) - 189.).abs() < 0.1);
        assert_eq!(ui::row_offset(39, 100., 40), 40. * 34. - 100.);
    }

    #[test]
    fn the_list_follows_the_song_when_playback_moves_on() {
        use quxia_core::PlayerSnapshot;
        let (tx, _commands) = std::sync::mpsc::channel();
        let (events, rx) = std::sync::mpsc::channel();
        let ctx = egui::Context::default();
        let mut app = PlayerApp::new(tx, rx, true);
        app.tab = 1;
        app.view.replace(Catalog {
            tracks: vec![song(1, "a"), song(2, "b"), song(3, "c")],
            ..Catalog::default()
        });
        app.view.open(Source::Folder(1, "/elsewhere".into()));
        let playing = |id| PlayerSnapshot {
            track_id: id,
            playing: true,
            position_ms: 0,
            duration_ms: 120_000,
            volume: 0.85,
            queue: vec![1, 2, 3],
            queue_index: Some(0),
            audio: None,
        };
        events.send(Event::Player(playing(Some(1)))).unwrap();
        app.receive(&ctx);
        assert!(matches!(app.view.source, Source::All));
        assert_eq!(app.tab, 0);
        assert_eq!(app.view.scroll_to, Some(0));
        app.view.open(Source::Folder(1, "/elsewhere".into()));
        app.tab = 1;
        events.send(Event::Player(playing(Some(3)))).unwrap();
        app.receive(&ctx);
        assert!(matches!(app.view.source, Source::All));
        assert_eq!(app.tab, 0);
        assert_eq!(app.view.scroll_to, Some(2));
        app.view.scroll_to = None;
        let mut moved = playing(Some(3));
        moved.position_ms = 4_000;
        events.send(Event::Player(moved)).unwrap();
        app.receive(&ctx);
        assert!(app.view.scroll_to.is_none());

        let (tx, _commands) = std::sync::mpsc::channel();
        let (events, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        let mut paused = playing(Some(2));
        paused.playing = false;
        events.send(Event::Player(paused)).unwrap();
        app.receive(&ctx);
        assert!(app.view.scroll_to.is_none());
        events
            .send(Event::Catalog(Catalog {
                tracks: vec![song(1, "a"), song(2, "b"), song(3, "c")],
                ..Catalog::default()
            }))
            .unwrap();
        app.receive(&ctx);
        assert!(matches!(app.view.source, Source::All));
        assert_eq!(app.tab, 0);
        assert_eq!(app.view.scroll_to, Some(1));
        assert!(!app.player.playing);
    }

    #[test]
    fn locate_button_jumps_to_the_list_that_contains_the_playing_song() {
        use egui::{pos2, vec2, Context, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = Context::default();
        let (tx, _commands) = std::sync::mpsc::channel();
        let (_events, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        app.loading = false;
        app.tab = 1;
        app.view.replace(Catalog {
            tracks: vec![song(1, "a"), song(2, "b"), song(3, "c")],
            ..Catalog::default()
        });
        app.view.open(Source::Folder(1, "/elsewhere".into()));
        app.player.track_id = Some(2);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.));
        let paint = |app: &mut PlayerApp, input: RawInput| {
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            });
        };
        let at = pos2(845., 631.);
        paint(
            &mut app,
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );
        for (frame, pressed) in [(1, None), (2, Some(true)), (3, Some(false))] {
            let mut input = RawInput {
                screen_rect: Some(screen),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(at));
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            paint(&mut app, input);
        }
        assert!(matches!(app.view.source, Source::All));
        assert_eq!(app.tab, 0);
        assert!(app.view.ids().contains(&2));
    }

    #[test]
    fn repeat_button_cycles_order_list_and_one_song() {
        use egui::{pos2, vec2, Context, Modifiers, PointerButton, Pos2, RawInput, Rect};
        use quxia_core::Repeat;
        let ctx = Context::default();
        let (tx, commands) = std::sync::mpsc::channel();
        let (_events, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.));
        let paint = |app: &mut PlayerApp, input: RawInput| {
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            });
        };
        let at = pos2(488., 702.);
        let click = |app: &mut PlayerApp, frame: i32| {
            for (step, pressed) in [(0, None), (1, Some(true)), (2, Some(false))] {
                let mut input = RawInput {
                    screen_rect: Some(screen),
                    time: Some((frame + step) as f64 * 0.05),
                    ..Default::default()
                };
                input.events.push(egui::Event::PointerMoved(at));
                if let Some(pressed) = pressed {
                    input.events.push(egui::Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::default(),
                    });
                }
                paint(app, input);
            }
        };
        click(&mut app, 0);
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if settings.repeat == Repeat::All
        ));
        click(&mut app, 3);
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if settings.repeat == Repeat::One
        ));
        click(&mut app, 6);
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if settings.repeat == Repeat::Shuffle
        ));
        click(&mut app, 9);
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if settings.repeat == Repeat::Off
        ));
    }

    #[test]
    fn settings_button_opens_scrolled_page_and_switches_color_scheme() {
        let (mut click, commands) = audio_panel_test(egui::vec2(820., 540.));
        let page = click("设置按钮");
        let shown = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t)
                    if t.galley.text() == label
                        && s.clip_rect.contains(t.visual_bounding_rect().center()))
            })
        };
        assert!(matches!(commands.try_recv(), Ok(Cmd::OutputDevices)));
        assert!(shown(&page, "设置") && shown(&page, "深色") && shown(&page, "浅色"));
        assert!(shown(&page, "自动补全") && !shown(&page, "正在播放"));
        click("浅色");
        assert!(matches!(
            commands.try_recv(),
            Ok(Cmd::Settings(settings)) if settings.scheme == quxia_core::ColorScheme::Light
        ));
        let list = click("返回");
        assert!(shown(&list, "晴天") && !shown(&list, "启用音效"));
    }

    #[test]
    fn track_number_sits_beside_the_like_icon() {
        use egui::{vec2, Context, Pos2, RawInput, Rect};
        let ctx = Context::default();
        theme::install(&ctx);
        let (tx, _commands) = std::sync::mpsc::channel();
        let (_events, rx) = std::sync::mpsc::channel();
        let mut app = PlayerApp::new(tx, rx, true);
        app.loading = false;
        let mut track = song(1, "绽放");
        track.track_number = Some(45);
        app.view.replace(Catalog {
            tracks: vec![track],
            ..Default::default()
        });
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 760.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.layout(ui));
            },
        );
        let texts: Vec<(String, Rect)> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => {
                    Some((text.galley.text().to_string(), text.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect();
        let number = texts
            .iter()
            .find(|(label, _)| label == "45")
            .expect("歌曲行应画出曲号")
            .1;
        let hearts: Vec<Rect> = texts
            .iter()
            .filter(|(label, rect)| {
                label == egui_phosphor::regular::HEART
                    && rect.center().y >= number.top()
                    && rect.center().y <= number.bottom()
            })
            .map(|(_, rect)| *rect)
            .collect();
        assert_eq!(hearts.len(), 1, "曲号这一行应只有一颗喜欢图标");
        let heart = hearts[0];
        assert!(
            number.left() >= heart.right() - 1.,
            "曲号画进了喜欢图标：曲号 {number:?}，图标 {heart:?}"
        );
    }
}
