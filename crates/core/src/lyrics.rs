use crate::types::LyricLine;

pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let mut rest = raw;
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let inner = &rest[1..end];
            if let Some(ms) = parse_stamp(inner) {
                stamps.push(ms);
            }
            rest = rest[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for time_ms in stamps {
            lines.push(LyricLine {
                time_ms,
                text: text.clone(),
            });
        }
    }
    lines.sort_by_key(|line| line.time_ms);
    lines
}

pub fn current_line_index(lines: &[LyricLine], position_ms: u64) -> Option<usize> {
    let mut current = None;
    for (index, line) in lines.iter().enumerate() {
        if line.time_ms <= position_ms {
            current = Some(index);
        } else {
            break;
        }
    }
    current
}

pub fn sidecar_candidates(audio_path: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Some(parent) = audio_path.parent() {
        if let Some(stem) = audio_path.file_stem().and_then(|s| s.to_str()) {
            out.push(parent.join(format!("{stem}.lrc")));
        }
        if let Some(name) = audio_path.file_name().and_then(|s| s.to_str()) {
            out.push(parent.join(format!("{name}.lrc")));
        }
    }
    out
}

fn parse_stamp(inner: &str) -> Option<u64> {
    let (min, rest) = inner.split_once(':')?;
    if !min.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let minutes: u64 = min.parse().ok()?;
    let (sec, frac) = match rest.split_once('.') {
        Some((sec, frac)) => (sec, frac),
        None => (rest, "0"),
    };
    let seconds: u64 = sec.parse().ok()?;
    let millis = match frac.len() {
        1 => frac.parse::<u64>().ok()? * 100,
        2 => frac.parse::<u64>().ok()? * 10,
        _ => frac.chars().take(3).collect::<String>().parse().ok()?,
    };
    Some(minutes * 60_000 + seconds * 1_000 + millis)
}
