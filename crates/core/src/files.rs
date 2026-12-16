use crate::error::{Error, Result};
use crate::tags::{read_tags, write_tags};
use crate::types::{FileVersion, TagEdit, Track};
use std::fs;
use std::path::{Path, PathBuf};

impl FileVersion {
    pub(crate) fn read(path: &str) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            #[cfg(unix)]
            node: (meta.dev(), meta.ino()),
            created: meta.created().ok(),
            modified: meta.modified().ok()?,
            len: meta.len(),
        })
    }

    pub(crate) fn same_file(self, other: Self) -> bool {
        #[cfg(unix)]
        if self.node != other.node {
            return false;
        }
        self.created == other.created
    }
}

pub fn apply_tags(track: &Track, edit: &TagEdit) -> Result<()> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨请改 CUE 文件，第一版不写回整轨标签"));
    }
    write_tags(Path::new(&track.path), edit)
}

pub fn rename_track(track: &Track, new_file_name: &str) -> Result<PathBuf> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独重命名音频文件"));
    }
    let new_file_name = new_file_name.trim();
    if new_file_name.is_empty() || new_file_name.contains('/') || new_file_name.contains('\\') {
        return Err(Error::msg("文件名无效"));
    }
    let src = PathBuf::from(&track.path);
    let dest = src
        .parent()
        .ok_or_else(|| Error::msg("找不到文件目录"))?
        .join(new_file_name);
    if dest.exists() {
        return Err(Error::msg("目标文件已存在"));
    }
    fs::rename(&src, &dest)?;
    rename_sidecar(&src, &dest);
    Ok(dest)
}

pub fn move_track(track: &Track, dest_dir: &Path) -> Result<PathBuf> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独移动音频文件"));
    }
    if !dest_dir.is_dir() {
        return Err(Error::msg("目标文件夹不存在"));
    }
    let src = PathBuf::from(&track.path);
    let dest = dest_dir.join(src.file_name().ok_or_else(|| Error::msg("文件名无效"))?);
    if dest.exists() {
        return Err(Error::msg("目标位置已有同名文件"));
    }
    fs::rename(&src, &dest)?;
    rename_sidecar(&src, &dest);
    Ok(dest)
}

pub fn delete_track_file(track: &Track) -> Result<()> {
    if track.cue_index.is_some() {
        return Err(Error::msg("CUE 分轨不能单独删除整轨文件"));
    }
    let path = Path::new(&track.path);
    if path.exists() {
        fs::remove_file(path)?;
    }
    for sidecar in crate::lyrics::sidecar_candidates(path) {
        if sidecar.exists() {
            let _ = fs::remove_file(sidecar);
        }
    }
    Ok(())
}

pub fn suggested_file_name(track: &Track) -> String {
    let ext = Path::new(&track.path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("flac");
    let artist = sanitize(&track.artist);
    let title = sanitize(&track.title);
    if artist.is_empty() {
        format!("{title}.{ext}")
    } else {
        format!("{artist} - {title}.{ext}")
    }
}

pub fn refresh_track_from_disk(track: &mut Track) -> Result<()> {
    let tags = read_tags(Path::new(&track.path))?;
    if let Some(title) = tags.title.filter(|v| !v.trim().is_empty()) {
        track.title = title;
    }
    if let Some(artist) = tags.artist.filter(|v| !v.trim().is_empty()) {
        track.artist = artist;
    }
    if let Some(album) = tags.album {
        track.album = album;
    }
    track.album_artist = tags.album_artist.unwrap_or_default();
    track.track_number = tags.track_number.or(track.track_number);
    track.disc_number = tags.disc_number.or(track.disc_number);
    track.year = tags.year.or(track.year);
    if let Some(genre) = tags.genre {
        track.genre = genre;
    }
    track.has_cover = tags.cover.is_some() || track.has_cover;
    track.file_name = Path::new(&track.path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&track.file_name)
        .to_string();
    track.folder = Path::new(&track.path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(())
}

fn rename_sidecar(old_audio: &Path, new_audio: &Path) {
    let old_sides = crate::lyrics::sidecar_candidates(old_audio);
    let new_sides = crate::lyrics::sidecar_candidates(new_audio);
    for (from, to) in old_sides.into_iter().zip(new_sides) {
        if from.is_file() && !to.exists() {
            let _ = fs::rename(from, to);
        }
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => ch,
        })
        .collect::<String>()
        .trim()
        .to_string()
}
