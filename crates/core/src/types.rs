use serde::{Deserialize, Serialize};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryRoot {
    pub id: i64,
    pub path: String,
}

// 文件身份只用于校验尚未执行的操作，不能把索引里的旧路径当作身份凭据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileVersion {
    #[cfg(unix)]
    pub(crate) node: (u64, u64),
    // 标签改写会换成新 inode。origin 记下最初那一个，尚未执行的补全仍能认出同一首。
    #[cfg(unix)]
    pub(crate) origin: Option<(u64, u64)>,
    pub(crate) created: Option<SystemTime>,
    pub(crate) modified: SystemTime,
    pub(crate) len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub root_id: i64,
    pub path: String,
    #[serde(skip)]
    pub file_version: Option<FileVersion>,
    pub cue_path: Option<String>,
    pub cue_index: Option<u32>,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_ms: u64,
    pub year: Option<u32>,
    pub genre: String,
    pub has_cover: bool,
    pub has_lyrics: bool,
    pub file_name: String,
    pub folder: String,
    // 0 未评分，1–4 星心是空的，5 星才进入「我喜欢」。
    #[serde(default)]
    pub stars: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedCount {
    pub name: String,
    pub extra: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    pub root_id: i64,
    pub children: Vec<FolderNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsPayload {
    pub source: String,
    pub lines: Vec<LyricLine>,
    pub plain: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub device: Option<String>,
    pub rate: Option<u32>,
    pub effects: crate::effects::Effects,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AudioInfo {
    pub format: String,
    pub bit_depth: Option<u8>,
    pub bitrate: Option<u32>,
    pub source_rate: u32,
    pub source_channels: u16,
    pub device: String,
    pub output_rate: u32,
    pub output_channels: u16,
    pub output_format: String,
    pub fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub track_id: Option<i64>,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub queue: Vec<i64>,
    pub queue_index: Option<usize>,
    #[serde(default)]
    pub audio: Option<AudioInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagEdit {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackQuery {
    pub view: String,
    pub root_id: Option<i64>,
    pub folder: Option<String>,
    pub album: Option<String>,
    pub artist: Option<String>,
    pub playlist_id: Option<i64>,
    pub search: Option<String>,
    pub sort: Option<String>,
    pub desc: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScheme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
    Shuffle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub auto_enrich: bool,
    pub lyrics_visible: bool,
    pub volume: f32,
    pub sidebar_width: f32,
    pub lyrics_width: f32,
    #[serde(default)]
    pub audio: AudioSettings,
    #[serde(default)]
    pub repeat: Repeat,
    #[serde(default)]
    pub scheme: ColorScheme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_enrich: true,
            lyrics_visible: true,
            volume: 0.85,
            sidebar_width: 208.,
            lyrics_width: 281.,
            audio: AudioSettings::default(),
            repeat: Repeat::Off,
            scheme: ColorScheme::Dark,
        }
    }
}
