use crate::error::{Error, Result};
use crate::tags::temp_beside;
use crate::types::Track;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path};

const PACKAGE_VERSION: u32 = 1;
const MATCH_WINDOW_MS: u64 = 3_000;
const MAX_ENTRY_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    pub tracks: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub filled: usize,
    pub unchanged: usize,
    pub skipped: usize,
    pub failed: usize,
    pub first_error: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Record {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub album_artist: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub genre: String,
    pub duration_ms: u64,
    pub lyrics: Option<String>,
    pub cover: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u32,
    tracks: Vec<ManifestTrack>,
}

#[derive(Serialize, Deserialize)]
struct ManifestTrack {
    artist: String,
    title: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    album_artist: String,
    #[serde(default)]
    track_number: Option<u32>,
    #[serde(default)]
    disc_number: Option<u32>,
    #[serde(default)]
    year: Option<u32>,
    #[serde(default)]
    genre: String,
    duration_ms: u64,
    #[serde(default)]
    lyrics: Option<String>,
    #[serde(default)]
    cover: Option<String>,
}

pub(crate) fn write_package(path: &Path, records: &[Record]) -> Result<()> {
    // 写完整个包再替换，失败时用户原来的包还在。临时文件名由 crates/core/src/tags.rs 生成。
    let tmp = temp_beside(path)?;
    let result = write_package_file(&tmp, records).and_then(|_| Ok(fs::rename(&tmp, path)?));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_package_file(path: &Path, records: &[Record]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let file = File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let tracks = records
        .iter()
        .enumerate()
        .map(|(index, record)| ManifestTrack {
            artist: record.artist.clone(),
            title: record.title.clone(),
            album: record.album.clone(),
            album_artist: record.album_artist.clone(),
            track_number: record.track_number,
            disc_number: record.disc_number,
            year: record.year,
            genre: record.genre.clone(),
            duration_ms: record.duration_ms,
            lyrics: record
                .lyrics
                .as_ref()
                .filter(|text| !text.trim().is_empty())
                .map(|_| format!("lyrics/{index}.lrc")),
            cover: record
                .cover
                .as_ref()
                .filter(|bytes| !bytes.is_empty())
                .map(|bytes| cover_name(index, bytes)),
        })
        .collect();
    let manifest = serde_json::to_vec_pretty(&Manifest {
        version: PACKAGE_VERSION,
        tracks,
    })?;
    zip.start_file("manifest.json", options)
        .map_err(package_error)?;
    zip.write_all(&manifest)?;
    for (index, record) in records.iter().enumerate() {
        if let Some(text) = record
            .lyrics
            .as_ref()
            .filter(|text| !text.trim().is_empty())
        {
            zip.start_file(format!("lyrics/{index}.lrc"), options)
                .map_err(package_error)?;
            zip.write_all(text.as_bytes())?;
        }
        if let Some(bytes) = record.cover.as_ref().filter(|bytes| !bytes.is_empty()) {
            zip.start_file(cover_name(index, bytes), options)
                .map_err(package_error)?;
            zip.write_all(bytes)?;
        }
    }
    zip.finish().map_err(package_error)?.sync_all()?;
    Ok(())
}

pub(crate) fn read_package(path: &Path) -> Result<Vec<Record>> {
    let file = File::open(path).map_err(|_| Error::msg("无法读取元数据包"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| Error::msg("无法读取元数据包"))?;
    let manifest = {
        let mut file = archive
            .by_name("manifest.json")
            .map_err(|_| Error::msg("无法读取元数据包"))?;
        let text = read_entry(&mut file)?.ok_or_else(|| Error::msg("无法读取元数据包"))?;
        let text = String::from_utf8(text).map_err(|_| Error::msg("无法读取元数据包"))?;
        serde_json::from_str::<Manifest>(&text).map_err(|_| Error::msg("无法读取元数据包"))?
    };
    if manifest.version != PACKAGE_VERSION {
        return Err(Error::msg("无法识别这份元数据包"));
    }
    let mut records = Vec::with_capacity(manifest.tracks.len());
    for track in manifest.tracks {
        let lyrics = match track.lyrics {
            Some(name) => read_named(&mut archive, &name)?,
            None => None,
        };
        let cover = match track.cover {
            Some(name) => read_named(&mut archive, &name)?,
            None => None,
        };
        records.push(Record {
            artist: track.artist,
            title: track.title,
            album: track.album,
            album_artist: track.album_artist,
            track_number: track.track_number,
            disc_number: track.disc_number,
            year: track.year,
            genre: track.genre,
            duration_ms: track.duration_ms,
            lyrics: lyrics.and_then(|bytes| String::from_utf8(bytes).ok()),
            cover,
        });
    }
    Ok(records)
}

// 先按艺人和标题归桶，时长相差 3 秒以内才算同一首。包和曲库都必须只有一条候选，才写回。
pub(crate) fn unique_pairs(records: &[Record], tracks: &[Track]) -> Vec<(usize, usize)> {
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, track) in tracks.iter().enumerate() {
        buckets
            .entry(identity(&track.artist, &track.title))
            .or_default()
            .push(index);
    }
    let mut record_hits = vec![Vec::new(); records.len()];
    let mut track_hits = vec![Vec::new(); tracks.len()];
    for (index, record) in records.iter().enumerate() {
        let Some(candidates) = buckets.get(&identity(&record.artist, &record.title)) else {
            continue;
        };
        for &track_index in candidates {
            if tracks[track_index].duration_ms.abs_diff(record.duration_ms) <= MATCH_WINDOW_MS {
                record_hits[index].push(track_index);
                track_hits[track_index].push(index);
            }
        }
    }
    let mut pairs = Vec::new();
    for (index, hits) in record_hits.iter().enumerate() {
        if let [track_index] = hits[..] {
            if track_hits[track_index].len() == 1 {
                pairs.push((index, track_index));
            }
        }
    }
    pairs
}

fn identity(artist: &str, title: &str) -> String {
    format!("{}\u{1}{}", normalize(artist), normalize(title))
}

fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn cover_name(index: usize, bytes: &[u8]) -> String {
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else {
        "img"
    };
    format!("covers/{index}.{ext}")
}

fn read_named(archive: &mut zip::ZipArchive<File>, name: &str) -> Result<Option<Vec<u8>>> {
    if !safe_entry(name) {
        return Err(Error::msg("无法读取元数据包中的文件"));
    }
    let mut file = archive
        .by_name(name)
        .map_err(|_| Error::msg("无法读取元数据包中的文件"))?;
    read_entry(&mut file)
}

// 超过上限时返回 None，由调用方决定跳过这一项还是放弃整个包。
fn read_entry(file: &mut zip::read::ZipFile<'_, File>) -> Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    file.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= MAX_ENTRY_BYTES).then_some(bytes))
}

fn safe_entry(name: &str) -> bool {
    let path = Path::new(name);
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn package_error(err: zip::result::ZipError) -> Error {
    Error::msg(format!("无法读取元数据包：{err}"))
}
