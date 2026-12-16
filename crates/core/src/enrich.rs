use crate::error::{Error, Result};
use serde::Deserialize;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

const DURATION_TOLERANCE_MS: u64 = 3_000;
const USER_AGENT: &str = "QuXia/0.1.0 (local music player; https://github.com/quxia)";

#[derive(Debug, Clone)]
pub struct TrackFacts {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct MatchCandidate {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub cover_url: Option<String>,
    pub lyrics: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Enrichment {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover: Option<Vec<u8>>,
    pub lyrics: Option<String>,
    pub source: String,
}

pub fn accept_match(local: &TrackFacts, candidate: &MatchCandidate) -> bool {
    if !names_close(&local.title, &candidate.title) {
        return false;
    }
    if !local.artist.trim().is_empty() && !names_close(&local.artist, &candidate.artist) {
        return false;
    }
    match (local.duration_ms, candidate.duration_ms) {
        (Some(left), Some(right)) => left.abs_diff(right) <= DURATION_TOLERANCE_MS,
        _ => true,
    }
}

pub fn fill_missing(local: &mut TrackFacts, candidate: &MatchCandidate) {
    if local.title.trim().is_empty() {
        local.title = candidate.title.clone();
    }
    if local.artist.trim().is_empty() {
        local.artist = candidate.artist.clone();
    }
    if local.album.as_deref().unwrap_or("").trim().is_empty() {
        local.album = candidate.album.clone();
    }
}

pub fn names_close(left: &str, right: &str) -> bool {
    normalize(left) == normalize(right)
}

pub fn normalize(value: &str) -> String {
    value
        .nfkc()
        .flat_map(|ch| ch.to_lowercase())
        .filter(|ch| ch.is_alphanumeric())
        .collect()
}

pub fn lookup(local: &TrackFacts, need_lyrics: bool, need_meta: bool) -> Result<Enrichment> {
    let mut enrichment = Enrichment::default();
    if need_lyrics {
        if let Some(found) = found_or_skip("lrclib", lookup_lrclib(local)) {
            enrichment.lyrics = found.lyrics;
            enrichment.source = "lrclib".into();
            if enrichment.album.is_none() {
                enrichment.album = found.album;
            }
        }
    }
    if need_meta {
        if let Some(found) = found_or_skip("musicbrainz", lookup_musicbrainz(local)) {
            if enrichment.title.is_none() && local.title.trim().is_empty() {
                enrichment.title = Some(found.title);
            }
            if local.artist.trim().is_empty() {
                enrichment.artist = Some(found.artist);
            }
            if local.album.as_deref().unwrap_or("").trim().is_empty() {
                enrichment.album = found.album;
            }
            if let Some(url) = found.cover_url {
                enrichment.cover = download_bytes(&url).ok();
            }
            if enrichment.source.is_empty() {
                enrichment.source = "musicbrainz".into();
            }
        }
    }
    let still_need_lyrics = need_lyrics && enrichment.lyrics.is_none();
    let still_need_meta = need_meta
        && (local.artist.trim().is_empty()
            || local.album.as_deref().unwrap_or("").trim().is_empty()
            || enrichment.cover.is_none());
    if still_need_lyrics || still_need_meta {
        if let Some(found) = found_or_skip("kugou", lookup_kugou(local)) {
            if still_need_lyrics {
                enrichment.lyrics = found.lyrics;
            }
            if local.artist.trim().is_empty() && enrichment.artist.is_none() {
                enrichment.artist = Some(found.artist);
            }
            if local.album.as_deref().unwrap_or("").trim().is_empty() && enrichment.album.is_none()
            {
                enrichment.album = found.album;
            }
            if enrichment.cover.is_none() {
                if let Some(url) = found.cover_url {
                    enrichment.cover = download_bytes(&url).ok();
                }
            }
            if enrichment.source.is_empty() {
                enrichment.source = "kugou".into();
            }
        }
    }
    Ok(enrichment)
}

// 单个来源超时或断网时继续问下一个来源，避免播放时弹出原始请求错误。
fn found_or_skip(source: &str, result: Result<Option<MatchCandidate>>) -> Option<MatchCandidate> {
    match result {
        Ok(found) => found,
        Err(err) => {
            eprintln!("[enrich] {source} 查询失败：{err}");
            None
        }
    }
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .dns_resolver(Arc::new(Ipv4First))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(Into::into)
}

// 本机 IPv6 访问部分站点会卡住，解析时先试 IPv4，IPv6 留作后备。
struct Ipv4First;

impl reqwest::dns::Resolve for Ipv4First {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let mut addrs: Vec<SocketAddr> = (host.as_str(), 0)
                .to_socket_addrs()
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            addrs.sort_by_key(SocketAddr::is_ipv6);
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn lookup_lrclib(local: &TrackFacts) -> Result<Option<MatchCandidate>> {
    let client = client()?;
    let mut req = client.get("https://lrclib.net/api/get").query(&[
        ("track_name", local.title.as_str()),
        ("artist_name", local.artist.as_str()),
    ]);
    if let Some(album) = local.album.as_deref().filter(|v| !v.is_empty()) {
        req = req.query(&[("album_name", album)]);
    }
    if let Some(duration_ms) = local.duration_ms {
        let secs = (duration_ms / 1000).to_string();
        req = req.query(&[("duration", secs.as_str())]);
    }
    let response = req.send()?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return search_lrclib(local);
    }
    if !response.status().is_success() {
        return Ok(None);
    }
    let record: LrclibRecord = response.json()?;
    Ok(Some(record.into_candidate()).filter(|c| accept_match(local, c) || local.artist.is_empty()))
}

fn search_lrclib(local: &TrackFacts) -> Result<Option<MatchCandidate>> {
    let client = client()?;
    let response = client
        .get("https://lrclib.net/api/search")
        .query(&[
            ("track_name", local.title.as_str()),
            ("artist_name", local.artist.as_str()),
        ])
        .send()?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let records: Vec<LrclibRecord> = response.json()?;
    Ok(records
        .into_iter()
        .map(LrclibRecord::into_candidate)
        .find(|candidate| accept_match(local, candidate)))
}

fn lookup_musicbrainz(local: &TrackFacts) -> Result<Option<MatchCandidate>> {
    thread::sleep(Duration::from_millis(1100));
    let client = client()?;
    let mut query = format!("recording:\"{}\"", local.title.replace('"', ""));
    if !local.artist.trim().is_empty() {
        query.push_str(&format!(
            " AND artist:\"{}\"",
            local.artist.replace('"', "")
        ));
    }
    let response = client
        .get("https://musicbrainz.org/ws/2/recording")
        .query(&[("query", query.as_str()), ("fmt", "json"), ("limit", "5")])
        .send()?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let body: MusicBrainzSearch = response.json()?;
    for recording in body.recordings {
        let artist = recording
            .artist_credit
            .as_ref()
            .and_then(|credits| credits.first())
            .map(|credit| credit.name.clone())
            .unwrap_or_default();
        let album = recording
            .releases
            .as_ref()
            .and_then(|releases| releases.first())
            .map(|release| release.title.clone());
        let release_id = recording
            .releases
            .as_ref()
            .and_then(|releases| releases.first())
            .map(|release| release.id.clone());
        let candidate = MatchCandidate {
            title: recording.title,
            artist,
            album,
            duration_ms: recording.length,
            cover_url: release_id
                .map(|id| format!("https://coverartarchive.org/release/{id}/front-500")),
            lyrics: None,
        };
        if accept_match(local, &candidate) {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn lookup_kugou(local: &TrackFacts) -> Result<Option<MatchCandidate>> {
    let client = client()?;
    let keyword = format!("{} {}", local.artist, local.title);
    let response = client
        .get("https://songsearch.kugou.com/song_search_v2")
        .query(&[
            ("format", "json"),
            ("keyword", keyword.trim()),
            ("platform", "WebFilter"),
            ("page", "1"),
            ("pagesize", "8"),
        ])
        .send()?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let body: KugouSearch = response.json()?;
    let lists = body.data.and_then(|d| d.lists).unwrap_or_default();
    for item in lists {
        let title = item.song_name.or(item.songname).unwrap_or_default();
        let artist = item.singer_name.or(item.singername).unwrap_or_default();
        let album = item.album_name.or(item.album_name_alt);
        let duration_ms = item.duration.map(|d| if d > 10_000 { d } else { d * 1000 });
        let hash = item.file_hash.or(item.hash).unwrap_or_default();
        let cover_url = item.image.map(|url| url.replace("{size}", "400"));
        let mut candidate = MatchCandidate {
            title,
            artist,
            album,
            duration_ms,
            cover_url,
            lyrics: None,
        };
        if !accept_match(local, &candidate) {
            continue;
        }
        candidate.lyrics = fetch_kugou_lyrics(&client, &candidate, &hash)
            .ok()
            .flatten();
        return Ok(Some(candidate));
    }
    Ok(None)
}

fn fetch_kugou_lyrics(
    client: &reqwest::blocking::Client,
    candidate: &MatchCandidate,
    hash: &str,
) -> Result<Option<String>> {
    let keyword = format!("{} {}", candidate.artist, candidate.title);
    let duration = candidate
        .duration_ms
        .map(|v| v.to_string())
        .unwrap_or_else(|| "-1".into());
    let response = client
        .get("https://lyrics.kugou.com/search")
        .query(&[
            ("ver", "1"),
            ("man", "yes"),
            ("client", "pc"),
            ("keyword", keyword.as_str()),
            ("duration", duration.as_str()),
            ("hash", hash),
        ])
        .send()?;
    let body: KugouLyricSearch = response.json()?;
    let Some(first) = body.candidates.and_then(|c| c.into_iter().next()) else {
        return Ok(None);
    };
    let download = client
        .get("https://lyrics.kugou.com/download")
        .query(&[
            ("ver", "1"),
            ("client", "pc"),
            ("id", first.id.as_str()),
            ("accesskey", first.accesskey.as_str()),
            ("fmt", "lrc"),
            ("charset", "utf8"),
        ])
        .send()?;
    let payload: KugouLyricDownload = download.json()?;
    let Some(content) = payload.content else {
        return Ok(None);
    };
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, content)
        .map_err(|e| Error::msg(e.to_string()))?;
    Ok(Some(String::from_utf8_lossy(&bytes).to_string()))
}

fn download_bytes(url: &str) -> Result<Vec<u8>> {
    let client = client()?;
    let response = client.get(url).send()?;
    if !response.status().is_success() {
        return Err(Error::msg("封面下载失败"));
    }
    Ok(response.bytes()?.to_vec())
}

#[derive(Debug, Deserialize)]
struct LrclibRecord {
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    #[serde(rename = "albumName")]
    album_name: Option<String>,
    duration: Option<f64>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
}

impl LrclibRecord {
    fn into_candidate(self) -> MatchCandidate {
        MatchCandidate {
            title: self.track_name.unwrap_or_default(),
            artist: self.artist_name.unwrap_or_default(),
            album: self.album_name,
            duration_ms: self.duration.map(|d| (d * 1000.0) as u64),
            cover_url: None,
            lyrics: self.synced_lyrics.or(self.plain_lyrics),
        }
    }
}

#[derive(Debug, Deserialize)]
struct MusicBrainzSearch {
    recordings: Vec<MusicBrainzRecording>,
}

#[derive(Debug, Deserialize)]
struct MusicBrainzRecording {
    title: String,
    length: Option<u64>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MusicBrainzArtist>>,
    releases: Option<Vec<MusicBrainzRelease>>,
}

#[derive(Debug, Deserialize)]
struct MusicBrainzArtist {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MusicBrainzRelease {
    id: String,
    title: String,
}

#[derive(Debug, Deserialize)]
struct KugouSearch {
    data: Option<KugouSearchData>,
}

#[derive(Debug, Deserialize)]
struct KugouSearchData {
    lists: Option<Vec<KugouSong>>,
}

#[derive(Debug, Deserialize)]
struct KugouSong {
    #[serde(rename = "FileHash")]
    file_hash: Option<String>,
    hash: Option<String>,
    #[serde(rename = "SongName")]
    song_name: Option<String>,
    songname: Option<String>,
    #[serde(rename = "SingerName")]
    singer_name: Option<String>,
    singername: Option<String>,
    #[serde(rename = "AlbumName")]
    album_name: Option<String>,
    #[serde(rename = "album_name")]
    album_name_alt: Option<String>,
    #[serde(rename = "Duration")]
    duration: Option<u64>,
    #[serde(rename = "Image")]
    image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KugouLyricSearch {
    candidates: Option<Vec<KugouLyricCandidate>>,
}

#[derive(Debug, Deserialize)]
struct KugouLyricCandidate {
    id: String,
    accesskey: String,
}

#[derive(Debug, Deserialize)]
struct KugouLyricDownload {
    content: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_timeout_does_not_abort_enrichment() {
        assert!(found_or_skip("lrclib", Err(Error::msg("error sending request"))).is_none());
        assert!(found_or_skip("lrclib", Ok(None)).is_none());
        let found = MatchCandidate {
            title: "盛夏的果实".into(),
            artist: "莫文蔚".into(),
            album: None,
            duration_ms: Some(240_000),
            cover_url: None,
            lyrics: Some("歌词".into()),
        };
        assert_eq!(
            found_or_skip("kugou", Ok(Some(found.clone())))
                .unwrap()
                .lyrics
                .as_deref(),
            Some("歌词")
        );
    }
}
