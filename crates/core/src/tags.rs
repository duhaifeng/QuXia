use crate::error::{Error, Result};
use crate::types::{FileVersion, TagEdit};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, FrameFlags, Id3v2Tag, PopularimeterFrame};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use lofty::{aac::AacFile, iff::aiff::AiffFile, iff::wav::WavFile, mpeg::MpegFile};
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
    // 0 是未评分，5 才是喜欢。stars_from_file 为假时（APE、WavPack 等）扫描不覆盖索引里的星级。
    pub stars: u8,
    pub stars_from_file: bool,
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
    let (from_file, stars) = stars_of_file(path, &tagged)?;
    out.stars_from_file = from_file;
    out.stars = stars;
    Ok(out)
}

// 这种扩展名的喜欢写进文件。CUE 分轨和其余格式只留在索引里。
pub fn file_can_store_rating(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("mp3" | "aac" | "wav" | "aiff" | "aif" | "flac" | "ogg" | "opus" | "m4a" | "mp4")
    )
}

// 喜欢写成各格式里 foobar 和 MusicBee 都认的 5 星，取消喜欢则删掉这些评分。
// 写不进评分的格式不改文件。
pub fn write_rating(path: &Path, liked: bool) -> Result<()> {
    let tagged = Probe::open(path)?.read()?;
    match tagged.file_type() {
        FileType::Mpeg | FileType::Aac | FileType::Wav | FileType::Aiff => {
            write_id3_rating(path, tagged.file_type(), liked)
        }
        FileType::Flac | FileType::Opus | FileType::Vorbis | FileType::Speex => {
            write_text_rating(path, tagged, TagType::VorbisComments, liked)
        }
        FileType::Mp4 => write_text_rating(path, tagged, TagType::Mp4Ilst, liked),
        _ => Ok(()),
    }
}

fn write_text_rating(
    path: &Path,
    mut tagged: TaggedFile,
    tag_type: TagType,
    liked: bool,
) -> Result<()> {
    if tagged.tag_mut(tag_type).is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .tag_mut(tag_type)
        .ok_or_else(|| Error::msg("无法写入喜欢"))?;
    tag.remove_key(&ItemKey::Popularimeter);
    tag.retain(|item| {
        !matches!(item.key(), ItemKey::Unknown(name) if name.eq_ignore_ascii_case("FMPS_RATING"))
    });
    if liked {
        if !tag.insert_text(ItemKey::Popularimeter, "100".to_string()) {
            return Err(Error::msg("无法写入喜欢"));
        }
        if tag_type == TagType::VorbisComments {
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown("FMPS_RATING".into()),
                ItemValue::Text("1.0".into()),
            ));
        }
    }
    replace_file(path, |file| {
        tagged.save_to(file, WriteOptions::default())?;
        Ok(())
    })
}

fn write_id3_rating(path: &Path, file_type: FileType, liked: bool) -> Result<()> {
    let options = ParseOptions::new();
    match file_type {
        FileType::Mpeg => {
            let mut audio = MpegFile::read_from(&mut fs::File::open(path)?, options)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Aac => {
            let mut audio = AacFile::read_from(&mut fs::File::open(path)?, options)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Wav => {
            let mut audio = WavFile::read_from(&mut fs::File::open(path)?, options)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Aiff => {
            let mut audio = AiffFile::read_from(&mut fs::File::open(path)?, options)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        _ => Ok(()),
    }
}

fn popped(existing: Option<&Id3v2Tag>, liked: bool) -> Id3v2Tag {
    let mut tag = existing.cloned().unwrap_or_else(Id3v2Tag::new);
    tag.retain(|frame| !matches!(frame, Frame::Popularimeter(_)));
    if liked {
        tag.insert(Frame::Popularimeter(PopularimeterFrame::new(
            String::new(),
            255,
            0,
        )));
    }
    tag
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
    replace_file(path, |file| {
        tagged.save_to(file, WriteOptions::default())?;
        Ok(())
    })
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
    replace_file(path, |file| {
        tagged.save_to(file, WriteOptions::default())?;
        Ok(())
    })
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
    replace_file(path, |file| {
        tagged.save_to(file, WriteOptions::default())?;
        Ok(())
    })
}

// 解码器拿着原文件。原地截断会让读位置落到新标签或空洞上，播放闪一下。
// 先写入同目录临时文件再改名，已打开的句柄仍指向改名前的内容。
fn replace_file(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    // 打开符号链接时解码器拿到的是目标文件。改名必须落在目标上，不能把链接本身换成副本。
    let path = if fs::symlink_metadata(path)?.file_type().is_symlink() {
        fs::canonicalize(path)?
    } else {
        path.to_path_buf()
    };
    let origin = FileVersion::predecessor(&path);
    let tmp_path = temp_beside(&path)?;
    if let Err(err) = fs::copy(&path, &tmp_path) {
        // copy 会先创建目标再写入。中途失败时半成品还在，否则重试会一直占磁盘。
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    let written = (|| -> Result<()> {
        let mut file = OpenOptions::new().read(true).write(true).open(&tmp_path)?;
        write(&mut file)?;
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

fn rating_tag_type(file_type: FileType) -> Option<TagType> {
    match file_type {
        FileType::Mpeg | FileType::Aac | FileType::Wav | FileType::Aiff => Some(TagType::Id3v2),
        FileType::Flac | FileType::Opus | FileType::Vorbis | FileType::Speex => {
            Some(TagType::VorbisComments)
        }
        FileType::Mp4 => Some(TagType::Mp4Ilst),
        _ => None,
    }
}

fn stars_of_file(path: &Path, tagged: &TaggedFile) -> Result<(bool, u8)> {
    let file_type = tagged.file_type();
    if rating_tag_type(file_type).is_none() {
        return Ok((false, 0));
    }
    let mut best = tagged.tags().iter().map(stars_in_tag).max().unwrap_or(0);
    if let Some(stars) = id3_stars(path, file_type)? {
        best = best.max(stars);
    }
    Ok((true, best))
}

fn id3_stars(path: &Path, file_type: FileType) -> Result<Option<u8>> {
    let options = ParseOptions::new();
    let mut input = fs::File::open(path)?;
    let stars = match file_type {
        FileType::Mpeg => MpegFile::read_from(&mut input, options)?
            .id3v2()
            .map(stars_in_id3),
        FileType::Aac => AacFile::read_from(&mut input, options)?
            .id3v2()
            .map(stars_in_id3),
        FileType::Wav => WavFile::read_from(&mut input, options)?
            .id3v2()
            .map(stars_in_id3),
        FileType::Aiff => AiffFile::read_from(&mut input, options)?
            .id3v2()
            .map(stars_in_id3),
        _ => None,
    };
    Ok(stars)
}

fn stars_in_id3(tag: &Id3v2Tag) -> u8 {
    let mut best = 0;
    for frame in tag.clone() {
        if let Frame::Popularimeter(popm) = frame {
            best = best.max(stars_from_popm(popm.rating));
        }
    }
    best
}

fn stars_in_tag(tag: &Tag) -> u8 {
    let mut best = 0u8;
    for item in tag.get_items(&ItemKey::Popularimeter) {
        let stars = match item.value() {
            ItemValue::Binary(bytes) => {
                PopularimeterFrame::parse(&mut &bytes[..], FrameFlags::default())
                    .ok()
                    .map(|frame| stars_from_popm(frame.rating))
            }
            ItemValue::Text(text) => stars_from_rating_text(text),
            ItemValue::Locator(_) => None,
        };
        if let Some(stars) = stars {
            best = best.max(stars);
        }
    }
    for item in tag.items() {
        let ItemKey::Unknown(name) = item.key() else {
            continue;
        };
        if !name.eq_ignore_ascii_case("FMPS_RATING") {
            continue;
        }
        let ItemValue::Text(text) = item.value() else {
            continue;
        };
        if let Some(stars) = stars_from_fmps(text) {
            best = best.max(stars);
        }
    }
    best
}

// Windows / foobar / MusicBee 的 POPM：1、64、128、196、255 分别是 1 到 5 星。
fn stars_from_popm(rating: u8) -> u8 {
    match rating {
        0 => 0,
        1..=31 => 1,
        32..=95 => 2,
        96..=159 => 3,
        160..=223 => 4,
        224..=255 => 5,
    }
}

// RATING / rate：0–5 是 foobar 的星，20 的倍数到 100 是 MusicBee 和 iTunes 的星。
fn stars_from_rating_text(raw: &str) -> Option<u8> {
    let value: f64 = raw.trim().parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value.fract() == 0.0 && value <= 5.0 {
        return Some(value as u8);
    }
    if matches!(value, 20.0 | 40.0 | 60.0 | 80.0 | 100.0) {
        return Some((value / 20.0) as u8);
    }
    if value == 255.0 {
        return Some(5);
    }
    None
}

fn stars_from_fmps(raw: &str) -> Option<u8> {
    let value: f64 = raw.trim().parse().ok()?;
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return None;
    }
    Some((value * 5.0).round() as u8)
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

#[cfg(test)]
mod rating_scale {
    use super::*;

    #[test]
    fn vorbis_and_fmps_text_map_onto_stars() {
        let mut musicbee = Tag::new(TagType::VorbisComments);
        assert!(musicbee.insert_text(ItemKey::Popularimeter, "100".to_string()));
        assert_eq!(stars_in_tag(&musicbee), 5);

        let mut foobar = Tag::new(TagType::VorbisComments);
        assert!(foobar.insert_text(ItemKey::Popularimeter, "4".to_string()));
        assert_eq!(stars_in_tag(&foobar), 4);

        let mut fmps = Tag::new(TagType::VorbisComments);
        fmps.insert_unchecked(TagItem::new(
            ItemKey::Unknown("FMPS_RATING".into()),
            ItemValue::Text("1.0".into()),
        ));
        assert_eq!(stars_in_tag(&fmps), 5);

        let mut lower = Tag::new(TagType::VorbisComments);
        lower.insert_unchecked(TagItem::new(
            ItemKey::Unknown("FMPS_RATING".into()),
            ItemValue::Text("0.8".into()),
        ));
        assert_eq!(stars_in_tag(&lower), 4);
        assert_eq!(stars_from_popm(255), 5);
        assert_eq!(stars_from_popm(196), 4);
        assert_eq!(stars_from_popm(128), 3);
        assert_eq!(stars_from_popm(64), 2);
        assert_eq!(stars_from_popm(1), 1);
        assert_eq!(stars_from_popm(0), 0);
    }
}
