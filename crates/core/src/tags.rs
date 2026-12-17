use crate::error::{Error, Result};
use crate::types::{FileVersion, TagEdit};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct ReadTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_ms: u64,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub lyrics: Option<String>,
    pub cover: Option<Vec<u8>>,
}

pub fn read_tags(path: &Path) -> Result<ReadTags> {
    let tagged = Probe::open(path)
        .map_err(|e| Error::msg(format!("无法打开音频：{e}")))?
        .read()
        .map_err(|e| Error::msg(format!("无法读取标签：{e}")))?;
    let duration_ms = tagged.properties().duration().as_millis() as u64;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let mut out = ReadTags {
        duration_ms,
        ..ReadTags::default()
    };
    if let Some(tag) = tag {
        out.title = tag.title().map(|v| v.to_string());
        out.artist = tag.artist().map(|v| v.to_string());
        out.album = tag.album().map(|v| v.to_string());
        out.album_artist = tag.get_string(&ItemKey::AlbumArtist).map(|v| v.to_string());
        out.track_number = tag.track();
        out.disc_number = tag.disk();
        out.year = tag.year();
        out.genre = tag.genre().map(|v| v.to_string());
        out.lyrics = tag
            .get_string(&ItemKey::Lyrics)
            .map(|v| v.to_string())
            .filter(|v| !v.trim().is_empty());
        out.cover = tag.pictures().first().map(|pic| pic.data().to_vec());
        let mut fields = [
            out.title.take(),
            out.artist.take(),
            out.album.take(),
            out.album_artist.take(),
            out.genre.take(),
            out.lyrics.take(),
        ];
        crate::encoding::repair_tag_texts(&mut fields);
        let [title, artist, album, album_artist, genre, lyrics] = fields;
        out.title = title;
        out.artist = artist;
        out.album = album;
        out.album_artist = album_artist;
        out.genre = genre;
        out.lyrics = lyrics.filter(|v| !v.trim().is_empty());
    }
    Ok(out)
}

pub fn write_tags(path: &Path, edit: &TagEdit) -> Result<()> {
    let mut tagged = Probe::open(path)?.read()?;
    if tagged.primary_tag_mut().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| Error::msg("无法写入标签"))?;
    if let Some(title) = &edit.title {
        tag.set_title(title.clone());
    }
    if let Some(artist) = &edit.artist {
        tag.set_artist(artist.clone());
    }
    if let Some(album) = &edit.album {
        tag.set_album(album.clone());
    }
    if let Some(album_artist) = &edit.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
    }
    if let Some(track) = edit.track_number {
        tag.set_track(track);
    }
    if let Some(disc) = edit.disc_number {
        tag.set_disk(disc);
    }
    if let Some(year) = edit.year {
        tag.set_year(year);
    }
    if let Some(genre) = &edit.genre {
        tag.set_genre(genre.clone());
    }
    save_replacing_open_readers(path, &tagged)
}

pub fn write_cover(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tagged = Probe::open(path)?.read()?;
    if tagged.primary_tag_mut().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| Error::msg("无法写入封面"))?;
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        MimeType::Png
    } else {
        MimeType::Jpeg
    };
    let picture = Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes.to_vec());
    tag.set_picture(0, picture);
    save_replacing_open_readers(path, &tagged)
}

pub fn write_lyrics_tag(path: &Path, lyrics: &str) -> Result<()> {
    let mut tagged = Probe::open(path)?.read()?;
    if tagged.primary_tag_mut().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| Error::msg("无法写入歌词"))?;
    tag.insert_text(ItemKey::Lyrics, lyrics.to_string());
    save_replacing_open_readers(path, &tagged)
}

// 解码器拿着原文件。原地截断会让读位置落到新标签或空洞上，播放闪一下。
// 先写入同目录临时文件再改名，已打开的句柄仍指向改名前的内容。
fn save_replacing_open_readers(path: &Path, tagged: &TaggedFile) -> Result<()> {
    // 打开符号链接时解码器拿到的是目标文件。改名必须落在目标上，不能把链接本身换成副本。
    let path = if fs::symlink_metadata(path)?.file_type().is_symlink() {
        fs::canonicalize(path)?
    } else {
        path.to_path_buf()
    };
    let origin = FileVersion::predecessor(&path);
    let tmp_path = temp_beside(&path)?;
    if let Err(err) = fs::copy(&path, &tmp_path) {
        return Err(err.into());
    }
    let written = (|| -> Result<()> {
        let mut file = OpenOptions::new().read(true).write(true).open(&tmp_path)?;
        tagged.save_to(&mut file, WriteOptions::default())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, &path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    if let Some(origin) = origin {
        FileVersion::remember(&path, origin);
    }
    Ok(())
}

fn temp_beside(path: &Path) -> Result<PathBuf> {
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or_else(|| Error::msg("无法写入标签"))?;
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".{}.{n}.quxia-tmp", std::process::id()));
    Ok(parent.join(tmp_name))
}

pub fn folder_cover(dir: &Path) -> Option<Vec<u8>> {
    for name in [
        "cover.jpg",
        "cover.jpeg",
        "cover.png",
        "Cover.jpg",
        "Cover.png",
    ] {
        let path = dir.join(name);
        if path.is_file() {
            if let Ok(bytes) = fs::read(path) {
                return Some(bytes);
            }
        }
    }
    None
}

pub fn duration_of(path: &Path) -> Duration {
    read_tags(path)
        .map(|tags| Duration::from_millis(tags.duration_ms))
        .unwrap_or_default()
}
