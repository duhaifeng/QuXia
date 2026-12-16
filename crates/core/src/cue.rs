use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueSheet {
    pub file_name: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub tracks: Vec<CueTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    pub index: u32,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

pub fn parse_cue(text: &str) -> Result<CueSheet> {
    let mut file_name = None;
    let mut album = None;
    let mut album_artist = None;
    let mut tracks: Vec<CueTrack> = Vec::new();
    let mut current: Option<CueTrack> = None;
    let mut in_track = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (key, rest) = split_command(line);
        match key.as_str() {
            "FILE" => {
                file_name = Some(parse_file_name(rest)?);
            }
            "TRACK" => {
                if let Some(track) = current.take() {
                    tracks.push(track);
                }
                in_track = true;
                let index = rest
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or((tracks.len() as u32) + 1);
                current = Some(CueTrack {
                    index,
                    title: None,
                    artist: None,
                    start_ms: 0,
                    end_ms: None,
                });
            }
            "TITLE" => {
                let value = unquote(rest);
                if in_track {
                    if let Some(track) = current.as_mut() {
                        track.title = Some(value);
                    }
                } else {
                    album = Some(value);
                }
            }
            "PERFORMER" => {
                let value = unquote(rest);
                if in_track {
                    if let Some(track) = current.as_mut() {
                        track.artist = Some(value);
                    }
                } else {
                    album_artist = Some(value);
                }
            }
            "INDEX" => {
                let mut parts = rest.split_whitespace();
                let index_no = parts.next().unwrap_or("");
                if index_no == "01" || index_no == "1" {
                    if let (Some(track), Some(time)) = (current.as_mut(), parts.next()) {
                        track.start_ms = parse_cue_time(time)?;
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(track) = current.take() {
        tracks.push(track);
    }

    let file_name = file_name.ok_or(Error::CueMissingFile)?;
    for i in 0..tracks.len() {
        let end = tracks.get(i + 1).map(|next| next.start_ms);
        tracks[i].end_ms = end;
    }

    Ok(CueSheet {
        file_name,
        album,
        album_artist,
        tracks,
    })
}

fn split_command(line: &str) -> (String, &str) {
    match line.split_once(char::is_whitespace) {
        Some((key, rest)) => (key.to_ascii_uppercase(), rest.trim()),
        None => (line.to_ascii_uppercase(), ""),
    }
}

fn parse_file_name(rest: &str) -> Result<String> {
    let value = if let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        after
            .split_once('"')
            .map(|(name, _)| name.to_string())
            .ok_or_else(|| Error::msg("CUE FILE 行引号不完整"))?
    } else {
        rest.split_whitespace()
            .next()
            .unwrap_or("")
            .to_string()
    };
    if value.is_empty() {
        Err(Error::msg("CUE FILE 行为空"))
    } else {
        Ok(value)
    }
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        inner.to_string()
    } else {
        value.to_string()
    }
}

fn parse_cue_time(value: &str) -> Result<u64> {
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 3 {
        return Err(Error::msg(format!("无法解析 CUE 时间：{value}")));
    }
    let minutes: u64 = parts[0].parse().map_err(|_| Error::msg("CUE 分钟无效"))?;
    let seconds: u64 = parts[1].parse().map_err(|_| Error::msg("CUE 秒无效"))?;
    let frames: u64 = parts[2].parse().map_err(|_| Error::msg("CUE 帧无效"))?;
    Ok(minutes * 60_000 + seconds * 1_000 + frames * 1_000 / 75)
}
