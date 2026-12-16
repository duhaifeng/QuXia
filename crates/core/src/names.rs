#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileNameGuess {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub track_number: Option<u32>,
}

pub fn guess_from_filename(file_name: &str) -> FileNameGuess {
    let stem = strip_extension(file_name);
    let stem = stem.trim();
    if stem.is_empty() {
        return FileNameGuess::default();
    }

    if let Some((left, right)) = split_dash(stem) {
        return FileNameGuess {
            artist: Some(left),
            title: Some(right),
            track_number: None,
        };
    }

    if let Some((number, rest)) = split_track_prefix(stem) {
        return FileNameGuess {
            title: Some(rest),
            artist: None,
            track_number: Some(number),
        };
    }

    FileNameGuess {
        title: Some(stem.to_string()),
        artist: None,
        track_number: None,
    }
}

pub fn audio_extension(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

pub fn is_audio_file(path: &str) -> bool {
    matches!(
        audio_extension(path).as_deref(),
        Some(
            "flac"
                | "mp3"
                | "m4a"
                | "aac"
                | "alac"
                | "wav"
                | "aiff"
                | "aif"
                | "ogg"
                | "opus"
                | "ape"
                | "wv"
        )
    )
}

pub fn is_cue_file(path: &str) -> bool {
    audio_extension(path).as_deref() == Some("cue")
}

fn strip_extension(file_name: &str) -> &str {
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => stem,
        _ => file_name,
    }
}

fn split_dash(stem: &str) -> Option<(String, String)> {
    let (left, right) = stem.split_once(" - ")?;
    let left = left.trim();
    let right = right.trim();
    if left.is_empty() || right.is_empty() {
        return None;
    }
    Some((left.to_string(), right.to_string()))
}

fn split_track_prefix(stem: &str) -> Option<(u32, String)> {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i > 3 {
        return None;
    }
    let number: u32 = stem[..i].parse().ok()?;
    let rest = stem[i..].trim_start_matches(['.', ' ', '-', '_']);
    if rest.is_empty() {
        return None;
    }
    Some((number, rest.to_string()))
}
