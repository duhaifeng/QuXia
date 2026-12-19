// 键盘上的播放、上一首、下一首由桌面交给 MPRIS（GNOME 的 gsd-media-keys），
// 不会作为按键送到窗口。这里登记 org.mpris.MediaPlayer2.quxia 来接它们。

use eframe::egui;
use quxia_core::{PlayerSnapshot, Track};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transport {
    Toggle,
    Next,
    Previous,
}

/// 已在播放时忽略 Play，已暂停时忽略 Pause，避免媒体键把状态又翻回去。
pub(crate) fn transport_for(command: MediaCommand, playing: bool) -> Option<Transport> {
    match command {
        MediaCommand::Toggle => Some(Transport::Toggle),
        MediaCommand::Play if !playing => Some(Transport::Toggle),
        MediaCommand::Pause if playing => Some(Transport::Toggle),
        MediaCommand::Next => Some(Transport::Next),
        MediaCommand::Previous => Some(Transport::Previous),
        MediaCommand::Play | MediaCommand::Pause => None,
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct MediaKeys {
    controls: souvlaki::MediaControls,
    rx: Receiver<MediaCommand>,
    shown: Shown,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct Shown {
    track_id: Option<i64>,
    title: String,
    artist: String,
    album: String,
    duration_ms: u64,
    playing: bool,
    position_ms: u64,
}

#[cfg(target_os = "linux")]
impl MediaKeys {
    pub(crate) fn attach(ctx: egui::Context) -> Option<Self> {
        match Self::connect("quxia", ctx) {
            Ok(keys) => Some(keys),
            Err(err) => {
                eprintln!("[媒体键] 无法登记 MPRIS：{err}");
                None
            }
        }
    }

    fn connect(dbus_name: &str, ctx: egui::Context) -> Result<Self, souvlaki::Error> {
        let mut controls = souvlaki::MediaControls::new(souvlaki::PlatformConfig {
            dbus_name,
            display_name: "曲匣",
            hwnd: None,
        })?;
        let (tx, rx) = mpsc::channel();
        controls.attach(move |event| {
            let Some(command) = command_of(&event) else {
                return;
            };
            let _ = tx.send(command);
            ctx.request_repaint();
        })?;
        Ok(Self {
            controls,
            rx,
            shown: Shown::default(),
        })
    }

    pub(crate) fn poll(&self) -> Option<MediaCommand> {
        self.rx.try_recv().ok()
    }

    pub(crate) fn sync(&mut self, player: &PlayerSnapshot, track: Option<&Track>) {
        let track = track.filter(|track| Some(track.id) == player.track_id);
        let title = track.map(|track| track.title.clone()).unwrap_or_default();
        let artist = track.map(|track| track.artist.clone()).unwrap_or_default();
        let album = track.map(|track| track.album.clone()).unwrap_or_default();
        let duration_ms = if player.duration_ms > 0 {
            player.duration_ms
        } else {
            track.map(|track| track.duration_ms).unwrap_or(0)
        };
        let playing = player.playing && track.is_some();
        let same_track = self.shown.track_id == player.track_id
            && self.shown.title == title
            && self.shown.artist == artist
            && self.shown.album == album
            && self.shown.duration_ms == duration_ms;
        let position_due = if playing {
            player.position_ms.abs_diff(self.shown.position_ms) >= 1000
        } else {
            player.position_ms != self.shown.position_ms
        };
        if same_track && self.shown.playing == playing && !position_due {
            return;
        }
        if !same_track
            && self
                .controls
                .set_metadata(souvlaki::MediaMetadata {
                    title: (!title.is_empty()).then_some(title.as_str()),
                    artist: (!artist.is_empty()).then_some(artist.as_str()),
                    album: (!album.is_empty()).then_some(album.as_str()),
                    cover_url: None,
                    duration: (duration_ms > 0).then(|| Duration::from_millis(duration_ms)),
                })
                .is_err()
        {
            return;
        }
        let progress = Some(souvlaki::MediaPosition(Duration::from_millis(
            player.position_ms,
        )));
        let playback = if track.is_none() {
            souvlaki::MediaPlayback::Stopped
        } else if playing {
            souvlaki::MediaPlayback::Playing { progress }
        } else {
            souvlaki::MediaPlayback::Paused { progress }
        };
        if self.controls.set_playback(playback).is_err() {
            return;
        }
        self.shown = Shown {
            track_id: player.track_id,
            title,
            artist,
            album,
            duration_ms,
            playing,
            position_ms: player.position_ms,
        };
    }
}

#[cfg(target_os = "linux")]
fn command_of(event: &souvlaki::MediaControlEvent) -> Option<MediaCommand> {
    Some(match event {
        souvlaki::MediaControlEvent::Play => MediaCommand::Play,
        souvlaki::MediaControlEvent::Pause | souvlaki::MediaControlEvent::Stop => {
            MediaCommand::Pause
        }
        souvlaki::MediaControlEvent::Toggle => MediaCommand::Toggle,
        souvlaki::MediaControlEvent::Next => MediaCommand::Next,
        souvlaki::MediaControlEvent::Previous => MediaCommand::Previous,
        _ => return None,
    })
}

#[cfg(not(target_os = "linux"))]
pub(crate) struct MediaKeys;

#[cfg(not(target_os = "linux"))]
impl MediaKeys {
    pub(crate) fn attach(_ctx: egui::Context) -> Option<Self> {
        None
    }

    pub(crate) fn poll(&self) -> Option<MediaCommand> {
        None
    }

    pub(crate) fn sync(&mut self, _player: &PlayerSnapshot, _track: Option<&Track>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_and_pause_do_not_flip_an_already_matching_state() {
        assert_eq!(
            transport_for(MediaCommand::Toggle, true),
            Some(Transport::Toggle)
        );
        assert_eq!(
            transport_for(MediaCommand::Play, false),
            Some(Transport::Toggle)
        );
        assert_eq!(transport_for(MediaCommand::Play, true), None);
        assert_eq!(
            transport_for(MediaCommand::Pause, true),
            Some(Transport::Toggle)
        );
        assert_eq!(transport_for(MediaCommand::Pause, false), None);
        assert_eq!(
            transport_for(MediaCommand::Next, false),
            Some(Transport::Next)
        );
        assert_eq!(
            transport_for(MediaCommand::Previous, true),
            Some(Transport::Previous)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mpris_play_pause_next_and_previous_reach_the_player() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return;
        }
        let name = format!("quxia_test_{}", std::process::id());
        let mut keys = MediaKeys::connect(&name, egui::Context::default()).expect("session bus");
        let dest = format!("org.mpris.MediaPlayer2.{name}");
        let player = "org.mpris.MediaPlayer2.Player";
        let path = "/org/mpris/MediaPlayer2";
        assert!(
            call_ready(&dest, path, player, "PlayPause"),
            "PlayPause was not accepted"
        );
        assert!(call(&dest, path, player, "Next"));
        assert!(call(&dest, path, player, "Previous"));
        assert!(call(&dest, path, player, "Play"));
        assert!(call(&dest, path, player, "Pause"));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut got = Vec::new();
        while got.len() < 5 && std::time::Instant::now() < deadline {
            match keys.poll() {
                Some(command) => got.push(command),
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(
            got,
            vec![
                MediaCommand::Toggle,
                MediaCommand::Next,
                MediaCommand::Previous,
                MediaCommand::Play,
                MediaCommand::Pause,
            ]
        );

        keys.sync(
            &PlayerSnapshot {
                track_id: Some(1),
                playing: true,
                position_ms: 1_500,
                duration_ms: 180_000,
                volume: 1.,
                queue: vec![1],
                queue_index: Some(0),
                audio: None,
            },
            Some(&sample_track()),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut text = String::new();
        while std::time::Instant::now() < deadline {
            let status = std::process::Command::new("busctl")
                .args([
                    "--user",
                    "get-property",
                    &dest,
                    path,
                    player,
                    "PlaybackStatus",
                ])
                .output()
                .expect("busctl");
            text = String::from_utf8_lossy(&status.stdout).into_owned();
            if status.status.success() && text.contains("Playing") {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("PlaybackStatus stayed {text:?}");
    }

    #[cfg(target_os = "linux")]
    fn call(dest: &str, path: &str, interface: &str, method: &str) -> bool {
        std::process::Command::new("busctl")
            .args(["--user", "call", dest, path, interface, method])
            .status()
            .is_ok_and(|status| status.success())
    }

    #[cfg(target_os = "linux")]
    fn call_ready(dest: &str, path: &str, interface: &str, method: &str) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if call(dest, path, interface, method) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        false
    }

    #[cfg(target_os = "linux")]
    fn sample_track() -> Track {
        Track {
            id: 1,
            root_id: 1,
            path: String::new(),
            file_version: None,
            cue_path: None,
            cue_index: None,
            start_ms: 0,
            end_ms: None,
            title: "歌".into(),
            artist: "人".into(),
            album: "辑".into(),
            album_artist: String::new(),
            track_number: None,
            disc_number: None,
            duration_ms: 180_000,
            year: None,
            genre: String::new(),
            has_cover: false,
            has_lyrics: false,
            file_name: String::new(),
            folder: String::new(),
            stars: 0,
        }
    }
}
