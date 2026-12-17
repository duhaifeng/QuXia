use crate::cue::parse_cue;
use crate::error::{Error, Result};
use crate::lyrics::sidecar_candidates;
use crate::names::{guess_from_filename, is_audio_file, is_cue_file};
use crate::tags::{folder_cover, read_tags};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct ScannedTrack {
    pub path: PathBuf,
    pub cue_path: Option<PathBuf>,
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
    pub embedded_lyrics: Option<String>,
    // None：CUE 或这种格式写不进评分，重扫时保留索引里的星级。
    pub stars: Option<u8>,
}

pub fn scan_root(root: &Path) -> Result<Vec<ScannedTrack>> {
    if !fs::metadata(root)?.is_dir() {
        return Err(Error::msg(format!("不是音乐文件夹：{}", root.display())));
    }
    let mut audio_files = Vec::new();
    let mut cue_files = Vec::new();
    // 只有完整遍历才能判断哪些曲目被删除；局部失败时保留上次索引和关联。
    for entry in WalkDir::new(root) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let path_str = path.to_string_lossy();
        if is_audio_file(&path_str) {
            audio_files.push(path.to_path_buf());
        } else if is_cue_file(&path_str) {
            cue_files.push(path.to_path_buf());
        }
    }

    let mut consumed = HashSet::new();
    let mut tracks = Vec::new();

    for cue_path in cue_files {
        let bytes = fs::read(&cue_path)?;
        let text = crate::encoding::decode_text_bytes(&bytes);
        let Ok(sheet) = parse_cue(&text) else {
            continue;
        };
        let audio_path = cue_path.parent().unwrap_or(root).join(&sheet.file_name);
        if !audio_path.try_exists()? || !fs::metadata(&audio_path)?.is_file() {
            continue;
        }
        consumed.insert(audio_path.clone());
        let tags = read_tags(&audio_path).unwrap_or_default();
        let file_duration = tags.duration_ms;
        for cue_track in sheet.tracks {
            let end_ms = cue_track.end_ms.or(Some(file_duration));
            let duration_ms = end_ms
                .unwrap_or(file_duration)
                .saturating_sub(cue_track.start_ms);
            let title = cue_track
                .title
                .clone()
                .or(tags.title.clone())
                .unwrap_or_else(|| format!("Track {}", cue_track.index));
            let artist = cue_track
                .artist
                .clone()
                .or(sheet.album_artist.clone())
                .or(tags.artist.clone())
                .unwrap_or_default();
            tracks.push(ScannedTrack {
                path: audio_path.clone(),
                cue_path: Some(cue_path.clone()),
                cue_index: Some(cue_track.index),
                start_ms: cue_track.start_ms,
                end_ms,
                title,
                artist,
                album: sheet
                    .album
                    .clone()
                    .or(tags.album.clone())
                    .unwrap_or_default(),
                album_artist: sheet
                    .album_artist
                    .clone()
                    .or(tags.album_artist.clone())
                    .unwrap_or_default(),
                track_number: Some(cue_track.index),
                disc_number: tags.disc_number,
                duration_ms,
                year: tags.year,
                genre: tags.genre.clone().unwrap_or_default(),
                has_cover: tags.cover.is_some()
                    || folder_cover(audio_path.parent().unwrap_or(root)).is_some(),
                has_lyrics: sidecar_candidates(&audio_path).iter().any(|p| p.is_file())
                    || tags.lyrics.is_some(),
                embedded_lyrics: tags.lyrics.clone(),
                stars: None,
            });
        }
    }

    for path in audio_files {
        if consumed.contains(&path) {
            continue;
        }
        tracks.push(scan_file(&path)?);
    }

    Ok(tracks)
}

pub fn scan_file(path: &Path) -> Result<ScannedTrack> {
    let tags = read_tags(path).unwrap_or_default();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let guess = guess_from_filename(file_name);
    let title = tags
        .title
        .clone()
        .filter(|v| crate::encoding::usable_tag_text(v))
        .or(guess.title)
        .unwrap_or_else(|| file_name.to_string());
    let artist = tags
        .artist
        .clone()
        .filter(|v| !v.trim().is_empty())
        .or(guess.artist)
        .unwrap_or_default();
    Ok(ScannedTrack {
        path: path.to_path_buf(),
        cue_path: None,
        cue_index: None,
        start_ms: 0,
        end_ms: None,
        title,
        artist,
        album: tags.album.unwrap_or_default(),
        album_artist: tags.album_artist.unwrap_or_default(),
        track_number: tags.track_number.or(guess.track_number),
        disc_number: tags.disc_number,
        duration_ms: tags.duration_ms,
        year: tags.year,
        genre: tags.genre.unwrap_or_default(),
        has_cover: tags.cover.is_some() || path.parent().and_then(folder_cover).is_some(),
        has_lyrics: sidecar_candidates(path).iter().any(|p| p.is_file()) || tags.lyrics.is_some(),
        embedded_lyrics: tags.lyrics,
        stars: tags.stars_from_file.then_some(tags.stars),
    })
}
