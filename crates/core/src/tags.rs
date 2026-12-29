use crate::error::{Error, Result};
use crate::types::{FileVersion, TagEdit};
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, FrameFlags, Id3v2Tag, PopularimeterFrame};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use lofty::{aac::AacFile, iff::aiff::AiffFile, iff::wav::WavFile, mpeg::MpegFile};
use std::fs::{self, OpenOptions};
use std::io::Cursor;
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

// 日期写成 2020/01/01、2020.01.01 时，默认解析会因为时间戳里有非数字而整份失败。
// UTF-16 缺字节序，或标成 UTF-8 的字节不是合法 UTF-8 时，也会整份失败。
// 这两种都改读内存里的副本：能补的补上，不能判断的那一帧丢掉，其余标签仍在。
fn read_tagged(path: &Path) -> Result<TaggedFile> {
    match Probe::open(path) {
        Ok(probe) => match probe.read() {
            Ok(tagged) => Ok(tagged),
            Err(err) if bad_timestamp(&err) => read_probe(path, relaxed_options()),
            Err(err) if undecodable_text(&err) => read_patched(path, err),
            Err(err) => Err(tag_err(err)),
        },
        Err(err) => Err(Error::msg(format!("无法打开音频：{err}"))),
    }
}

fn read_probe(path: &Path, options: ParseOptions) -> Result<TaggedFile> {
    Probe::open(path)
        .map_err(|e| Error::msg(format!("无法打开音频：{e}")))?
        .options(options)
        .read()
        .map_err(tag_err)
}

fn read_patched(path: &Path, err: lofty::error::LoftyError) -> Result<TaggedFile> {
    let bytes = fs::read(path).map_err(|e| Error::msg(format!("无法打开音频：{e}")))?;
    let Some(patched) = patch_undecodable_text(&bytes) else {
        return Err(tag_err(err));
    };
    let mut probe = Probe::new(Cursor::new(patched)).options(ParseOptions::new());
    if let Some(kind) = FileType::from_path(path) {
        probe = probe.set_file_type(kind);
    }
    match probe.read() {
        Ok(tagged) => Ok(tagged),
        Err(err) if bad_timestamp(&err) => {
            let bytes = fs::read(path).map_err(|e| Error::msg(format!("无法打开音频：{e}")))?;
            let patched = patch_undecodable_text(&bytes).unwrap_or(bytes);
            let mut probe = Probe::new(Cursor::new(patched)).options(relaxed_options());
            if let Some(kind) = FileType::from_path(path) {
                probe = probe.set_file_type(kind);
            }
            probe.read().map_err(tag_err)
        }
        Err(err) => Err(tag_err(err)),
    }
}

fn read_audio<T>(
    path: &Path,
    read_file: impl Fn(&mut fs::File, ParseOptions) -> lofty::error::Result<T>,
    read_cursor: impl Fn(&mut Cursor<Vec<u8>>, ParseOptions) -> lofty::error::Result<T>,
) -> Result<T> {
    let mut input = fs::File::open(path).map_err(|e| Error::msg(format!("无法打开音频：{e}")))?;
    match read_file(&mut input, ParseOptions::new()) {
        Ok(value) => Ok(value),
        Err(err) if bad_timestamp(&err) => {
            let mut input =
                fs::File::open(path).map_err(|e| Error::msg(format!("无法打开音频：{e}")))?;
            read_file(&mut input, relaxed_options()).map_err(tag_err)
        }
        Err(err) if undecodable_text(&err) => {
            let bytes = fs::read(path).map_err(|e| Error::msg(format!("无法打开音频：{e}")))?;
            let Some(patched) = patch_undecodable_text(&bytes) else {
                return Err(tag_err(err));
            };
            let mut cursor = Cursor::new(patched);
            match read_cursor(&mut cursor, ParseOptions::new()) {
                Ok(value) => Ok(value),
                Err(err) if bad_timestamp(&err) => {
                    cursor.set_position(0);
                    read_cursor(&mut cursor, relaxed_options()).map_err(tag_err)
                }
                Err(err) => Err(tag_err(err)),
            }
        }
        Err(err) => Err(tag_err(err)),
    }
}

macro_rules! read_kind {
    ($path:expr, $ty:ty) => {
        read_audio(
            $path,
            |file, options| <$ty>::read_from(file, options),
            |cursor, options| <$ty>::read_from(cursor, options),
        )
    };
}

fn relaxed_options() -> ParseOptions {
    ParseOptions::new().parsing_mode(ParsingMode::Relaxed)
}

fn tag_err(err: lofty::error::LoftyError) -> Error {
    Error::msg(format!("无法读取标签：{err}"))
}

fn bad_timestamp(err: &lofty::error::LoftyError) -> bool {
    matches!(err.kind(), lofty::error::ErrorKind::BadTimestamp(_))
}

fn undecodable_text(err: &lofty::error::LoftyError) -> bool {
    matches!(
        err.kind(),
        lofty::error::ErrorKind::TextDecode(message)
            if message.contains("invalid byte order mark")
                || message.contains("Expected a UTF-8 string")
    )
}

// 只改内存里的 ID3。UTF-16 没有字节序时能判断就补上，否则丢掉。
// 标成 UTF-8 但字节不合法的帧直接丢掉，避免把乱码写回文件。
fn patch_undecodable_text(file: &[u8]) -> Option<Vec<u8>> {
    let head = &file[..file.len().min(1027)];
    let start = head.windows(3).position(|window| window == b"ID3")?;
    if file.len() < start + 10 {
        return None;
    }
    let header = &file[start..start + 10];
    let major = header[3];
    if major != 3 && major != 4 {
        return None;
    }
    let flags = header[5];
    if flags & 0x40 != 0 || (major == 4 && flags & 0x10 != 0) {
        return None;
    }
    let tag_size = synchsafe(&header[6..10])?;
    let tag_end = start + 10 + tag_size;
    if tag_end > file.len() {
        return None;
    }
    let mut body = file[start + 10..tag_end].to_vec();
    if flags & 0x80 != 0 {
        body = deunsync(&body);
    }
    let mut frames = Vec::new();
    let mut offset = 0;
    let mut changed = false;
    while offset + 10 <= body.len() {
        let id = body[offset..offset + 4].to_vec();
        if id.iter().all(|byte| *byte == 0) {
            break;
        }
        if !id
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return None;
        }
        let size = if major == 4 {
            synchsafe(&body[offset + 4..offset + 8])?
        } else {
            u32::from_be_bytes(body[offset + 4..offset + 8].try_into().ok()?) as usize
        };
        let frame_flags = [body[offset + 8], body[offset + 9]];
        let data_end = offset + 10 + size;
        if data_end > body.len() {
            return None;
        }
        let data = body[offset + 10..data_end].to_vec();
        offset = data_end;
        if compressed_or_encrypted(major, frame_flags) {
            frames.push((id, frame_flags, data));
            continue;
        }
        match repair_frame(&id, &data) {
            FrameRepair::Keep => frames.push((id, frame_flags, data)),
            FrameRepair::Replace(next) => {
                changed = true;
                frames.push((id, frame_flags, next));
            }
            FrameRepair::Drop => changed = true,
        }
    }
    if !changed {
        return None;
    }
    let mut tag_body = Vec::new();
    for (id, frame_flags, data) in frames {
        tag_body.extend(id);
        if major == 4 {
            tag_body.extend(encode_synchsafe(data.len())?);
        } else {
            tag_body.extend(u32::try_from(data.len()).ok()?.to_be_bytes());
        }
        tag_body.extend(frame_flags);
        tag_body.extend(data);
    }
    let body_len = tag_body.len();
    let total = body_len.max(tag_size);
    let mut out = Vec::with_capacity(file.len() - tag_size + total);
    out.extend_from_slice(&file[..start]);
    out.extend_from_slice(b"ID3");
    out.push(major);
    out.push(header[4]);
    out.push(flags & !0x80);
    out.extend(encode_synchsafe(total)?);
    out.extend(tag_body);
    out.resize(out.len() + total - body_len, 0);
    out.extend_from_slice(&file[tag_end..]);
    Some(out)
}

enum FrameRepair {
    Keep,
    Replace(Vec<u8>),
    Drop,
}

fn repair_frame(id: &[u8], data: &[u8]) -> FrameRepair {
    let Ok(id) = std::str::from_utf8(id) else {
        return FrameRepair::Keep;
    };
    if matches!(id, "COMM" | "USLT") {
        return repair_language_frame(data);
    }
    if id == "TXXX" {
        return repair_described_frame(data);
    }
    if id.starts_with('T') && !matches!(id, "TDEN" | "TDOR" | "TDRC" | "TDRL" | "TDTG") {
        return repair_text_frame(data);
    }
    if matches!(id, "TDEN" | "TDOR" | "TDRC" | "TDRL" | "TDTG") {
        return drop_bad_utf8(data);
    }
    if matches!(id, "TIPL" | "TMCL") {
        return if data.first() == Some(&3) && !utf8_parts(&data[1..]) {
            FrameRepair::Drop
        } else {
            FrameRepair::Keep
        };
    }
    if id == "APIC" {
        return repair_picture(data);
    }
    FrameRepair::Keep
}

fn drop_bad_utf8(data: &[u8]) -> FrameRepair {
    if data.first() == Some(&3) && !valid_utf8(&data[1..]) {
        FrameRepair::Drop
    } else {
        FrameRepair::Keep
    }
}

fn repair_text_frame(data: &[u8]) -> FrameRepair {
    if data.first() == Some(&3) {
        return drop_bad_utf8(data);
    }
    if data.first() != Some(&1) {
        return FrameRepair::Keep;
    }
    let text = &data[1..];
    if text.is_empty() || has_bom(text) {
        return FrameRepair::Keep;
    }
    let Some(le) = likely_le(text) else {
        return FrameRepair::Drop;
    };
    if !utf16_ok(text, le) {
        return FrameRepair::Drop;
    }
    insert_bom(data, 1, bom_of(le))
}

fn repair_language_frame(data: &[u8]) -> FrameRepair {
    if data.len() < 4 {
        return FrameRepair::Keep;
    }
    if data[0] == 3 {
        return if utf8_parts(&data[4..]) {
            FrameRepair::Keep
        } else {
            FrameRepair::Drop
        };
    }
    if data[0] != 1 {
        return FrameRepair::Keep;
    }
    let Some((content_at, description_bom)) = utf16_terminated(&data[4..]) else {
        return FrameRepair::Drop;
    };
    let content = &data[4 + content_at..];
    if content.is_empty() || has_bom(content) {
        return FrameRepair::Keep;
    }
    let le = match description_bom {
        Some(bom) => bom == [0xFF, 0xFE],
        None => likely_le(content).unwrap_or(true),
    };
    if !utf16_ok(content, le) {
        return FrameRepair::Drop;
    }
    insert_bom(data, 4 + content_at, bom_of(le))
}

fn repair_described_frame(data: &[u8]) -> FrameRepair {
    if data.first() == Some(&3) {
        return if utf8_parts(&data[1..]) {
            FrameRepair::Keep
        } else {
            FrameRepair::Drop
        };
    }
    if data.first() != Some(&1) {
        return FrameRepair::Keep;
    }
    if utf16_terminated(&data[1..]).is_some() {
        FrameRepair::Keep
    } else {
        FrameRepair::Drop
    }
}

// 描述不是合法 UTF-8 时改成空串。封面字节留在原来的终止符后面。
fn repair_picture(data: &[u8]) -> FrameRepair {
    if data.first() != Some(&3) {
        return FrameRepair::Keep;
    }
    let Some(mime_end) = data[1..].iter().position(|byte| *byte == 0) else {
        return FrameRepair::Keep;
    };
    let desc_at = mime_end + 3;
    if desc_at >= data.len() {
        return FrameRepair::Keep;
    }
    let desc = &data[desc_at..];
    let term = desc.iter().position(|byte| *byte == 0);
    let text_end = term.unwrap_or(desc.len());
    if valid_utf8(&desc[..text_end]) {
        return FrameRepair::Keep;
    }
    let mut next = data[..desc_at].to_vec();
    next.push(0);
    if let Some(end) = term {
        next.extend_from_slice(&desc[end + 1..]);
    }
    FrameRepair::Replace(next)
}

fn valid_utf8(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

fn utf8_parts(bytes: &[u8]) -> bool {
    bytes.split(|byte| *byte == 0).all(valid_utf8)
}

fn insert_bom(data: &[u8], at: usize, bom: [u8; 2]) -> FrameRepair {
    let mut next = Vec::with_capacity(data.len() + 2);
    next.extend_from_slice(&data[..at]);
    next.extend(bom);
    next.extend_from_slice(&data[at..]);
    FrameRepair::Replace(next)
}

fn utf16_terminated(bytes: &[u8]) -> Option<(usize, Option<[u8; 2]>)> {
    if bytes.len() < 2 {
        return None;
    }
    if bytes[0] == 0 && bytes[1] == 0 {
        return Some((2, None));
    }
    let bom = if bytes.starts_with(&[0xFF, 0xFE]) {
        [0xFF, 0xFE]
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        [0xFE, 0xFF]
    } else {
        return None;
    };
    let mut index = 2;
    while index + 1 < bytes.len() {
        if bytes[index] == 0 && bytes[index + 1] == 0 {
            return Some((index + 2, Some(bom)));
        }
        index += 2;
    }
    None
}

fn has_bom(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF])
}

fn bom_of(le: bool) -> [u8; 2] {
    if le {
        [0xFF, 0xFE]
    } else {
        [0xFE, 0xFF]
    }
}

fn likely_le(bytes: &[u8]) -> Option<bool> {
    if bytes.len() < 2 || bytes.len() % 2 != 0 {
        return None;
    }
    let mut le = 0;
    let mut be = 0;
    for pair in bytes.chunks_exact(2) {
        if pair[1] == 0 {
            le += 1;
        }
        if pair[0] == 0 {
            be += 1;
        }
    }
    if le == 0 && be == 0 {
        return None;
    }
    Some(le >= be)
}

fn utf16_ok(bytes: &[u8], le: bool) -> bool {
    if bytes.is_empty() || bytes.len() % 2 != 0 {
        return false;
    }
    let encoding = if le {
        encoding_rs::UTF_16LE
    } else {
        encoding_rs::UTF_16BE
    };
    let (_, _, had_errors) = encoding.decode(bytes);
    !had_errors
}

fn compressed_or_encrypted(major: u8, flags: [u8; 2]) -> bool {
    if major == 4 {
        flags[1] & 0b0000_1111 != 0 || flags[1] & 0b0100_0000 != 0
    } else {
        flags[1] & 0b1110_0000 != 0
    }
}

fn deunsync(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        out.push(bytes[index]);
        if bytes[index] == 0xFF && index + 1 < bytes.len() && bytes[index + 1] == 0x00 {
            index += 2;
        } else {
            index += 1;
        }
    }
    out
}

fn synchsafe(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes.iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    Some(
        ((bytes[0] as usize) << 21)
            | ((bytes[1] as usize) << 14)
            | ((bytes[2] as usize) << 7)
            | bytes[3] as usize,
    )
}

fn encode_synchsafe(size: usize) -> Option<[u8; 4]> {
    if size > 0x0FFF_FFFF {
        return None;
    }
    Some([
        ((size >> 21) & 0x7F) as u8,
        ((size >> 14) & 0x7F) as u8,
        ((size >> 7) & 0x7F) as u8,
        (size & 0x7F) as u8,
    ])
}

pub fn read_tags(path: &Path) -> Result<ReadTags> {
    let tagged = read_tagged(path)?;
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
    let tagged = read_tagged(path)?;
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
    match file_type {
        FileType::Mpeg => {
            let mut audio = read_kind!(path, MpegFile)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Aac => {
            let mut audio = read_kind!(path, AacFile)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Wav => {
            let mut audio = read_kind!(path, WavFile)?;
            let tag = popped(audio.id3v2(), liked);
            audio.set_id3v2(tag);
            replace_file(path, |file| {
                audio.save_to(file, WriteOptions::default())?;
                Ok(())
            })
        }
        FileType::Aiff => {
            let mut audio = read_kind!(path, AiffFile)?;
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
    let mut tagged = read_tagged(path)?;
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
    let mut tagged = read_tagged(path)?;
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
    let mut tagged = read_tagged(path)?;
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

pub(crate) fn temp_beside(path: &Path) -> Result<PathBuf> {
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
    let stars = match file_type {
        FileType::Mpeg => read_kind!(path, MpegFile)?.id3v2().map(stars_in_id3),
        FileType::Aac => read_kind!(path, AacFile)?.id3v2().map(stars_in_id3),
        FileType::Wav => read_kind!(path, WavFile)?.id3v2().map(stars_in_id3),
        FileType::Aiff => read_kind!(path, AiffFile)?.id3v2().map(stars_in_id3),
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
