use encoding_rs::{Encoding, BIG5, EUC_KR, GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Legacy {
    Utf8,
    Gb18030,
    Big5,
    ShiftJis,
    EucKr,
}

pub fn decode_text_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Some(text) = decode_utf16_bom(bytes) {
        return text;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    preferred_cjk(bytes)
        .or_else(|| best_legacy(bytes))
        .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

pub fn repair_tag_texts(values: &mut [Option<String>]) {
    let hint = detect_hint(values);
    for value in values.iter_mut() {
        if let Some(text) = value {
            *text = repair_text(text, hint);
        }
    }
}

fn detect_hint(values: &[Option<String>]) -> Option<Legacy> {
    let mut votes = [0u8; 5];
    for text in values.iter().flatten() {
        if let Some(legacy) = confident_legacy(text) {
            votes[legacy as usize] += 1;
        }
    }
    let (index, count) = votes
        .iter()
        .enumerate()
        .max_by_key(|(_, count)| *count)
        .unwrap();
    if *count == 0 {
        None
    } else {
        Some(match index {
            0 => Legacy::Utf8,
            1 => Legacy::Gb18030,
            2 => Legacy::Big5,
            3 => Legacy::ShiftJis,
            _ => Legacy::EucKr,
        })
    }
}

fn confident_legacy(text: &str) -> Option<Legacy> {
    let bytes = latin1_bytes(text)?;
    if decode_utf16_bom(&bytes).is_some() {
        return None;
    }
    if let Some(utf8) = decode_strict(encoding_rs::UTF_8, &bytes) {
        if has_cjk_like(&utf8) {
            return Some(Legacy::Utf8);
        }
    }
    if std::str::from_utf8(&bytes).is_err() {
        if let Some(gb) = decode_legacy_bytes(Legacy::Gb18030, &bytes) {
            if has_cjk_like(&gb) && !bad_mixed(&gb, text) {
                return Some(Legacy::Gb18030);
            }
        }
        if let Some(big5) = decode_legacy_bytes(Legacy::Big5, &bytes) {
            if has_cjk_like(&big5) && !bad_mixed(&big5, text) {
                return Some(Legacy::Big5);
            }
        }
    }
    None
}

fn repair_text(text: &str, hint: Option<Legacy>) -> String {
    let Some(bytes) = latin1_bytes(text) else {
        return text.to_string();
    };
    if let Some(decoded) = decode_utf16_bom(&bytes) {
        return decoded;
    }
    if let Some(utf8) = decode_strict(encoding_rs::UTF_8, &bytes) {
        if has_cjk_like(&utf8) && accept_repair(&utf8, text) {
            return utf8;
        }
    }
    if let Some(legacy) = hint {
        if let Some(decoded) = decode_legacy_bytes(legacy, &bytes) {
            if accept_repair(&decoded, text) {
                return decoded;
            }
        }
    }
    choose_repair(&bytes, text).unwrap_or_else(|| text.to_string())
}

fn choose_repair(bytes: &[u8], original: &str) -> Option<String> {
    if let Some(utf8) = decode_strict(encoding_rs::UTF_8, bytes) {
        if has_cjk_like(&utf8) && accept_repair(&utf8, original) {
            return Some(utf8);
        }
        if utf8_letters_only(&utf8) && accept_repair(&utf8, original) {
            return Some(utf8);
        }
    }
    if let Some(decoded) = preferred_cjk(bytes) {
        if accept_repair(&decoded, original) {
            return Some(decoded);
        }
    }
    let mut best: Option<(i32, String)> = None;
    for legacy in [
        Legacy::Gb18030,
        Legacy::Big5,
        Legacy::ShiftJis,
        Legacy::EucKr,
        Legacy::Utf8,
    ] {
        let Some(decoded) = decode_legacy_bytes(legacy, bytes) else {
            continue;
        };
        if !accept_repair(&decoded, original) {
            continue;
        }
        let score = text_score(&decoded);
        if best
            .as_ref()
            .map(|(best_score, _)| score > *best_score)
            .unwrap_or(true)
        {
            best = Some((score, decoded));
        }
    }
    best.map(|(_, text)| text)
}

fn preferred_cjk(bytes: &[u8]) -> Option<String> {
    let gb = decode_legacy_bytes(Legacy::Gb18030, bytes);
    let big5 = decode_legacy_bytes(Legacy::Big5, bytes);
    let sjis = decode_legacy_bytes(Legacy::ShiftJis, bytes);
    let euckr = decode_legacy_bytes(Legacy::EucKr, bytes);
    if let Some(text) = sjis.as_ref() {
        if kana_count(text) > 0 && gb.as_ref().map(|value| cjk_ideo_count(value)).unwrap_or(0) == 0
        {
            return sjis;
        }
    }
    if let Some(text) = gb {
        if cjk_ideo_count(&text) > 0 {
            return Some(text);
        }
    }
    if let Some(text) = big5 {
        if cjk_ideo_count(&text) > 0 {
            return Some(text);
        }
    }
    if let Some(text) = euckr {
        if hangul_count(&text) > 0 {
            return Some(text);
        }
    }
    None
}

fn best_legacy(bytes: &[u8]) -> Option<String> {
    let original = bytes.iter().map(|b| *b as char).collect::<String>();
    choose_repair(bytes, &original)
}

fn accept_repair(decoded: &str, original: &str) -> bool {
    if decoded == original || bad_mixed(decoded, original) {
        return false;
    }
    // GBK 按 Latin-1 展开后，字母得分可能高于较短的汉字，不能只比总分。
    if has_cjk_like(decoded) {
        return true;
    }
    text_score(decoded) > text_score(original)
}

fn bad_mixed(decoded: &str, original: &str) -> bool {
    mixed_latin_cjk(decoded) && looks_like_latin_text(original)
}

fn looks_like_latin_text(text: &str) -> bool {
    let mut ascii_letters = 0usize;
    let mut high = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_alphabetic() {
            ascii_letters += 1;
        } else if (ch as u32) > 127 {
            high += 1;
        }
    }
    ascii_letters > 0 && ascii_letters >= high
}

fn latin1_bytes(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || text.chars().all(|ch| (ch as u32) < 128) {
        return None;
    }
    text.chars()
        .map(|ch| {
            let code = ch as u32;
            if code <= 255 {
                Some(code as u8)
            } else {
                None
            }
        })
        .collect()
}

fn decode_utf16_bom(bytes: &[u8]) -> Option<String> {
    let (encoding, mut payload) = if let Some(payload) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (UTF_16LE, payload)
    } else if let Some(payload) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (UTF_16BE, payload)
    } else {
        return None;
    };
    if payload.len() % 2 == 1 {
        payload = &payload[..payload.len() - 1];
    }
    if payload.len() < 2 {
        return None;
    }
    let text = decode_strict(encoding, payload)?;
    let text = text.trim_start_matches('\u{feff}').trim_end_matches('\0');
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

pub fn usable_tag_text(value: &str) -> bool {
    value
        .chars()
        .any(|ch| ch.is_ascii_alphanumeric() || is_cjk_like(ch))
}

fn decode_legacy_bytes(legacy: Legacy, bytes: &[u8]) -> Option<String> {
    let encoding = match legacy {
        Legacy::Utf8 => encoding_rs::UTF_8,
        Legacy::Gb18030 => GB18030,
        Legacy::Big5 => BIG5,
        Legacy::ShiftJis => SHIFT_JIS,
        Legacy::EucKr => EUC_KR,
    };
    if let Some(text) = decode_strict(encoding, bytes) {
        return Some(text);
    }
    if legacy != Legacy::Utf8 && bytes.len() > 1 {
        decode_strict(encoding, &bytes[..bytes.len() - 1])
    } else {
        None
    }
}

fn decode_strict(encoding: &'static Encoding, bytes: &[u8]) -> Option<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|text| text.trim_end_matches('\0').to_string())
}

fn has_cjk_like(text: &str) -> bool {
    text.chars().any(is_cjk_like)
}

fn cjk_ideo_count(text: &str) -> usize {
    text.chars()
        .filter(|ch| matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'))
        .count()
}

fn kana_count(text: &str) -> usize {
    text.chars()
        .filter(|ch| matches!(ch, '\u{3040}'..='\u{30ff}'))
        .count()
}

fn hangul_count(text: &str) -> usize {
    text.chars()
        .filter(|ch| matches!(ch, '\u{ac00}'..='\u{d7af}'))
        .count()
}

fn is_cjk_like(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7af}'
            | '\u{f900}'..='\u{faff}'
    )
}

fn utf8_letters_only(text: &str) -> bool {
    let mut saw_letter = false;
    for ch in text.chars() {
        if ch.is_ascii() {
            continue;
        }
        if ch.is_alphabetic() {
            saw_letter = true;
        } else {
            return false;
        }
    }
    saw_letter
}

fn mixed_latin_cjk(text: &str) -> bool {
    let mut latin = false;
    let mut cjk = false;
    for ch in text.chars() {
        if ch.is_ascii_alphabetic() {
            latin = true;
        } else if is_cjk_like(ch) {
            cjk = true;
        } else {
            if latin && cjk {
                return true;
            }
            latin = false;
            cjk = false;
        }
    }
    latin && cjk
}

fn text_score(text: &str) -> i32 {
    let mut score = 0;
    for ch in text.chars() {
        let code = ch as u32;
        if ch.is_ascii_graphic() || ch == ' ' {
            score += 1;
        } else if is_cjk_like(ch) {
            score += 5;
        } else if matches!(ch, '\u{ff61}'..='\u{ff9f}') {
            score += 1;
        } else if ch.is_alphabetic() {
            score += 3;
        } else if matches!(ch, '\u{3000}'..='\u{303f}' | '（' | '）') {
            score += 2;
        } else if (0x80..=0x9f).contains(&code) {
            score -= 4;
        } else if (0xa0..=0xbf).contains(&code) {
            score -= 2;
        } else {
            score -= 1;
        }
    }
    score
}
