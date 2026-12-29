use crate::db::Database;
use crate::enrich::{self, TrackFacts};
use crate::error::{Error, Result};
use crate::files;
use crate::lyrics::{parse_lrc, sidecar_candidates};
use crate::playback::{Command, Player};
use crate::scan::scan_root;
use crate::tags::{folder_cover, read_tags, write_cover, write_lyrics_tag, write_tags};
use crate::transfer::{self, Record};
use crate::types::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Library {
    db: Database,
    data_dir: PathBuf,
    player: Player,
}

impl Library {
    pub fn open(data_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&data_dir)?;
        let db = Database::open(&data_dir.join("library.sqlite"))?;
        let player = Player::start()?;
        let settings = db.settings()?;
        player.set_volume(settings.volume)?;
        player.apply_audio(settings.audio)?;
        player.set_repeat(settings.repeat)?;
        Ok(Self {
            db,
            data_dir,
            player,
        })
    }

    // 另开一条数据库连接，共用同一个播放器，供后台线程独立使用。
    pub fn share(&self) -> Result<Self> {
        Ok(Self {
            db: Database::open(&self.data_dir.join("library.sqlite"))?,
            data_dir: self.data_dir.clone(),
            player: self.player.clone(),
        })
    }

    pub fn default_data_dir() -> PathBuf {
        if cfg!(target_os = "macos") {
            dirs_fallback("Library/Application Support/QuXia")
        } else {
            dirs_fallback(".local/share/quxia")
        }
    }

    // 只登记目录，扫描由调用方接着用 rescan_root 完成。
    pub fn register_root(&self, path: &str) -> Result<LibraryRoot> {
        self.db.add_root(path)
    }

    pub fn add_root(&self, path: &str) -> Result<LibraryRoot> {
        let root = self.register_root(path)?;
        self.rescan_root(root.id)?;
        Ok(root)
    }

    pub fn remove_root(&self, root_id: i64) -> Result<()> {
        self.db.remove_root(root_id)
    }

    pub fn roots(&self) -> Result<Vec<LibraryRoot>> {
        self.db.roots()
    }

    pub fn rescan_root(&self, root_id: i64) -> Result<usize> {
        let roots = self.db.roots()?;
        let root = roots
            .into_iter()
            .find(|r| r.id == root_id)
            .ok_or_else(|| Error::msg("找不到曲库目录"))?;
        let tracks = scan_root(Path::new(&root.path))?;
        let count = tracks.len();
        self.apply_root_scan(root_id, &tracks)?;
        Ok(count)
    }

    pub fn apply_root_scan(
        &self,
        root_id: i64,
        tracks: &[crate::scan::ScannedTrack],
    ) -> Result<()> {
        self.db.replace_root_tracks(root_id, tracks)
    }

    pub fn track(&self, track_id: i64) -> Result<Option<Track>> {
        self.db.track(track_id)
    }

    pub fn rescan_all(&self) -> Result<usize> {
        let mut total = 0;
        for root in self.db.roots()? {
            total += self.rescan_root(root.id)?;
        }
        Ok(total)
    }

    pub fn query_tracks(&self, query: &TrackQuery) -> Result<Vec<Track>> {
        self.db.query_tracks(query)
    }

    pub fn albums(&self) -> Result<Vec<NamedCount>> {
        self.db.albums()
    }

    pub fn artists(&self) -> Result<Vec<NamedCount>> {
        self.db.artists()
    }

    pub fn folder_tree(&self) -> Result<Vec<FolderNode>> {
        self.db.folder_tree()
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        self.db.playlists()
    }

    pub fn create_playlist(&self, name: &str) -> Result<Playlist> {
        self.db.create_playlist(name)
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.db.rename_playlist(id, name)
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.db.delete_playlist(id)
    }

    pub fn add_to_playlist(&self, playlist_id: i64, track_ids: &[i64]) -> Result<()> {
        self.db.add_to_playlist(playlist_id, track_ids)
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, track_ids: &[i64]) -> Result<()> {
        self.db.remove_from_playlist(playlist_id, track_ids)
    }

    // 先写文件里的 5 星或清掉评分，成功后再改索引。CUE 和写不进评分的格式只改索引。
    pub fn set_liked(&self, track_id: i64, liked: bool) -> Result<()> {
        let track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        let stars = if liked { 5 } else { 0 };
        if track.cue_index.is_none() && track.stars != stars {
            crate::tags::write_rating(Path::new(&track.path), liked)?;
        }
        if track.stars != stars {
            self.db.set_stars(track_id, stars)?;
        }
        Ok(())
    }

    pub fn restore_playback(&self) -> Result<PlayerSnapshot> {
        let Some((id, position_ms, saved_queue)) = self.db.playback()? else {
            return self.player.snapshot();
        };
        let Some(track) = self.db.track(id)? else {
            self.db.save_playback(None, 0, &[])?;
            return self.player.snapshot();
        };
        // 旧记录没有队列时只恢复当前这首。队列里已经删掉的歌跳过，顺序保留。
        let mut ids = if saved_queue.is_empty() {
            vec![id]
        } else {
            saved_queue
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
        let tracks = self.db.queue_tracks(&ids)?;
        let Some(index) = tracks.iter().position(|queued| queued.id == id) else {
            self.db.save_playback(None, 0, &[])?;
            return self.player.snapshot();
        };
        let position_ms = position_ms.min(track.duration_ms.saturating_sub(1));
        self.player.cue(tracks, index, position_ms)?;
        self.player.snapshot()
    }

    pub fn save_playback(&self, track_id: i64, position_ms: u64) -> Result<()> {
        let mut queue = self.player.snapshot()?.queue;
        if !queue.contains(&track_id) {
            queue.push(track_id);
        }
        self.db.save_playback(Some(track_id), position_ms, &queue)
    }

    pub fn play_tracks(&self, ids: &[i64], start_id: Option<i64>) -> Result<PlayerSnapshot> {
        let tracks = self.db.queue_tracks(ids)?;
        if tracks.is_empty() {
            return Err(Error::msg("没有可播放的曲目"));
        }
        let index = match start_id {
            Some(id) => tracks
                .iter()
                .position(|t| t.id == id)
                .ok_or_else(|| Error::msg("目标曲目已不在队列中"))?,
            None => 0,
        };
        self.player.play_tracks(tracks, index)?;
        self.player.snapshot()
    }

    pub fn toggle_playback(&self) -> Result<PlayerSnapshot> {
        self.player.toggle()?;
        self.player.snapshot()
    }

    pub fn next_track(&self) -> Result<PlayerSnapshot> {
        self.player.next()?;
        self.player.snapshot()
    }

    pub fn prev_track(&self) -> Result<PlayerSnapshot> {
        self.player.prev()?;
        self.player.snapshot()
    }

    pub fn seek(&self, position_ms: u64) -> Result<PlayerSnapshot> {
        self.player.seek(position_ms)?;
        self.player.snapshot()
    }

    pub fn set_volume(&self, volume: f32) -> Result<PlayerSnapshot> {
        self.player.set_volume(volume)?;
        let mut settings = self.db.settings()?;
        settings.volume = volume;
        self.db.save_settings(&settings)?;
        self.player.snapshot()
    }

    pub fn player_snapshot(&self) -> Result<PlayerSnapshot> {
        self.player.snapshot()
    }

    pub fn lyrics_for(&self, track_id: i64) -> Result<LyricsPayload> {
        let track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        if let Some(payload) = self.local_lyrics(&track)? {
            return Ok(payload);
        }
        if let Some((source, content)) = self.db.load_lyrics(track_id)? {
            return Ok(payload_from_text(&source, &content));
        }
        Ok(LyricsPayload {
            source: "none".into(),
            lines: Vec::new(),
            plain: String::new(),
        })
    }

    pub fn enrich_facts(track: &Track) -> TrackFacts {
        facts_of(track)
    }

    pub fn enrich_needs(track: &Track) -> (bool, bool) {
        if track.cue_index.is_some() {
            return (false, false);
        }
        let need_lyrics = !track.has_lyrics;
        let need_meta = track.artist.trim().is_empty()
            || track.album.trim().is_empty()
            || !track.has_cover
            || track.title.trim().is_empty();
        (need_lyrics, need_meta)
    }

    pub fn enrich_track(&self, track_id: i64) -> Result<Track> {
        let track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        let (need_lyrics, need_meta) = Self::enrich_needs(&track);
        if !need_lyrics && !need_meta {
            return Ok(track);
        }
        let found = enrich::lookup(&facts_of(&track), need_lyrics, need_meta)?;
        self.apply_enrichment(track, found, need_lyrics)
    }

    pub fn apply_enrichment(
        &self,
        snapshot: Track,
        found: crate::enrich::Enrichment,
        need_lyrics: bool,
    ) -> Result<Track> {
        let mut track = self
            .db
            .track(snapshot.id)?
            .ok_or_else(|| Error::msg("曲目已移除，取消补全"))?;
        if track.path != snapshot.path
            || track.cue_path != snapshot.cue_path
            || track.cue_index != snapshot.cue_index
            || !track
                .file_version
                .zip(snapshot.file_version)
                .is_some_and(|(now, old)| now.same_file(old))
        {
            return Err(Error::msg("曲目已变更，取消补全"));
        }
        if track.cue_index.is_some() {
            return Ok(track);
        }

        // 等待联网期间用户可能已在外部编辑，不能只依赖上一次扫描的索引。
        let path = Path::new(&track.path);
        let tags = read_tags(path)?;
        if let Some(artist) = tags.artist.filter(|v| !v.trim().is_empty()) {
            track.artist = artist;
        }
        if let Some(album) = tags.album.filter(|v| !v.trim().is_empty()) {
            track.album = album;
        }
        track.has_cover |= tags.cover.is_some() || path.parent().and_then(folder_cover).is_some();
        track.has_lyrics = track.has_lyrics
            || tags.lyrics.is_some()
            || sidecar_candidates(path).iter().any(|p| p.is_file())
            || self.db.load_lyrics(track.id)?.is_some();

        let mut edit = TagEdit {
            title: None,
            artist: None,
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
        };
        if track.artist.trim().is_empty() {
            if let Some(artist) = found.artist.clone() {
                edit.artist = Some(artist.clone());
                track.artist = artist;
            }
        }
        if track.album.trim().is_empty() {
            if let Some(album) = found.album.clone() {
                edit.album = Some(album.clone());
                track.album = album;
            }
        }
        if edit.artist.is_some() || edit.album.is_some() {
            write_tags(Path::new(&track.path), &edit)?;
        }
        if !track.has_cover {
            if let Some(cover) = found.cover {
                write_cover(Path::new(&track.path), &cover)?;
                track.has_cover = true;
            }
        }
        if need_lyrics && !track.has_lyrics {
            if let Some(lyrics) = found.lyrics {
                self.store_lyrics(&track, &lyrics, &found.source)?;
                track.has_lyrics = true;
            }
        }
        self.db.update_track_meta(&track)?;
        Ok(track)
    }

    pub fn cover_bytes(&self, track_id: i64) -> Result<Option<Vec<u8>>> {
        let track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        if let Some(bytes) = folder_cover(Path::new(&track.folder)) {
            return Ok(Some(bytes));
        }
        Ok(read_tags(Path::new(&track.path)).ok().and_then(|t| t.cover))
    }

    pub fn update_tags(&self, track_id: i64, edit: TagEdit) -> Result<Track> {
        let mut track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        files::apply_tags(&track, &edit)?;
        if let Some(title) = edit.title {
            track.title = title;
        }
        if let Some(artist) = edit.artist {
            track.artist = artist;
        }
        if let Some(album) = edit.album {
            track.album = album;
        }
        if let Some(album_artist) = edit.album_artist {
            track.album_artist = album_artist;
        }
        track.track_number = edit.track_number.or(track.track_number);
        track.disc_number = edit.disc_number.or(track.disc_number);
        track.year = edit.year.or(track.year);
        if let Some(genre) = edit.genre {
            track.genre = genre;
        }
        self.db.update_track_meta(&track)?;
        Ok(track)
    }

    pub fn rename_track(&self, track_id: i64, new_name: Option<String>) -> Result<Track> {
        let mut track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        let name = new_name.unwrap_or_else(|| files::suggested_file_name(&track));
        let dest = files::rename_track(&track, &name)?;
        track.path = dest.to_string_lossy().to_string();
        self.player
            .send(Command::Relocate(track.id, track.path.clone()))?;
        files::refresh_track_from_disk(&mut track)?;
        self.db.update_track_meta(&track)?;
        Ok(track)
    }

    pub fn move_track(&self, track_id: i64, dest_dir: &str) -> Result<Track> {
        let mut track = self
            .db
            .track(track_id)?
            .ok_or_else(|| Error::msg("找不到曲目"))?;
        let dest = files::move_track(&track, Path::new(dest_dir))?;
        track.path = dest.to_string_lossy().to_string();
        self.player
            .send(Command::Relocate(track.id, track.path.clone()))?;
        files::refresh_track_from_disk(&mut track)?;
        self.db.update_track_meta(&track)?;
        Ok(track)
    }

    pub fn delete_tracks(&self, ids: &[i64], delete_files: bool) -> Result<()> {
        // 某一首删不掉时继续处理其余的，索引和队列只去掉确实删掉的。
        let mut removed = Vec::with_capacity(ids.len());
        let mut failed = Vec::new();
        for &id in ids {
            let deleted = match self.db.track(id) {
                // 文件删除在 crates/core/src/files.rs。
                Ok(Some(track)) if delete_files => files::delete_track_file(&track)
                    .map_err(|err| format!("{}：{err}", track.file_name)),
                Ok(_) => Ok(()),
                Err(err) => Err(err.to_string()),
            };
            match deleted {
                Ok(()) => removed.push(id),
                Err(err) => failed.push(err),
            }
        }
        self.db.delete_tracks(&removed)?;
        self.player
            .send(Command::Remove(removed.into_iter().collect()))?;
        match failed.first() {
            Some(err) => Err(Error::msg(format!("{} 首没能删除：{err}", failed.len()))),
            None => Ok(()),
        }
    }

    pub fn settings(&self) -> Result<Settings> {
        self.db.settings()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.db.save_settings(settings)
    }

    pub fn set_repeat(&self, repeat: Repeat) -> Result<()> {
        self.player.set_repeat(repeat)
    }

    pub fn apply_audio(&self, settings: AudioSettings) -> Result<()> {
        self.player.apply_audio(settings)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn export_metadata(&self, path: &Path) -> Result<crate::transfer::ExportReport> {
        let tracks = self.query_tracks(&TrackQuery::default())?;
        let mut records = Vec::with_capacity(tracks.len());
        for track in &tracks {
            records.push(Record {
                artist: track.artist.clone(),
                title: track.title.clone(),
                album: track.album.clone(),
                album_artist: track.album_artist.clone(),
                track_number: track.track_number,
                disc_number: track.disc_number,
                year: track.year,
                genre: track.genre.clone(),
                duration_ms: track.duration_ms,
                lyrics: lyrics_text(&self.lyrics_for(track.id)?),
                cover: self.cover_bytes(track.id)?,
            });
        }
        let count = records.len();
        transfer::write_package(path, &records)?;
        Ok(crate::transfer::ExportReport { tracks: count })
    }

    pub fn import_metadata(&self, path: &Path) -> Result<crate::transfer::ImportReport> {
        let records = transfer::read_package(path)?;
        let tracks = self.query_tracks(&TrackQuery::default())?;
        let pairs = transfer::unique_pairs(&records, &tracks);
        let mut report = crate::transfer::ImportReport {
            skipped: records.len() - pairs.len(),
            ..crate::transfer::ImportReport::default()
        };
        for (record_index, track_index) in pairs {
            match self.fill_from_package(&tracks[track_index], &records[record_index]) {
                Ok(true) => report.filled += 1,
                Ok(false) => report.unchanged += 1,
                Err(err) => {
                    if report.first_error.is_none() {
                        report.first_error = Some(err.to_string());
                    }
                    report.failed += 1;
                }
            }
        }
        Ok(report)
    }

    // CUE 分轨和整轨共用一个音频文件，只把歌词放进曲库缓存，不写标签和封面。
    fn fill_from_package(&self, snapshot: &Track, record: &Record) -> Result<bool> {
        let mut track = self
            .db
            .track(snapshot.id)?
            .ok_or_else(|| Error::msg("曲目已不在曲库中"))?;
        let mut changed = false;
        if track.cue_index.is_none() {
            files::refresh_track_from_disk(&mut track)?;
            let take = |current: &str, incoming: &str| {
                (current.trim().is_empty() && !incoming.trim().is_empty())
                    .then(|| incoming.to_string())
            };
            let edit = TagEdit {
                title: take(&track.title, &record.title),
                artist: take(&track.artist, &record.artist),
                album: take(&track.album, &record.album),
                album_artist: take(&track.album_artist, &record.album_artist),
                track_number: track
                    .track_number
                    .is_none()
                    .then_some(record.track_number)
                    .flatten(),
                disc_number: track
                    .disc_number
                    .is_none()
                    .then_some(record.disc_number)
                    .flatten(),
                year: track.year.is_none().then_some(record.year).flatten(),
                genre: take(&track.genre, &record.genre),
            };
            if edit.title.is_some()
                || edit.artist.is_some()
                || edit.album.is_some()
                || edit.album_artist.is_some()
                || edit.track_number.is_some()
                || edit.disc_number.is_some()
                || edit.year.is_some()
                || edit.genre.is_some()
            {
                write_tags(Path::new(&track.path), &edit)?;
                if let Some(title) = edit.title {
                    track.title = title;
                }
                if let Some(artist) = edit.artist {
                    track.artist = artist;
                }
                if let Some(album) = edit.album {
                    track.album = album;
                }
                if let Some(album_artist) = edit.album_artist {
                    track.album_artist = album_artist;
                }
                if let Some(track_number) = edit.track_number {
                    track.track_number = Some(track_number);
                }
                if let Some(disc_number) = edit.disc_number {
                    track.disc_number = Some(disc_number);
                }
                if let Some(year) = edit.year {
                    track.year = Some(year);
                }
                if let Some(genre) = edit.genre {
                    track.genre = genre;
                }
                changed = true;
            }
            if self.cover_bytes(track.id)?.is_none() {
                if let Some(bytes) = record.cover.as_ref().filter(|bytes| !bytes.is_empty()) {
                    write_cover(Path::new(&track.path), bytes)?;
                    track.has_cover = true;
                    changed = true;
                }
            }
        }
        let existing = self.lyrics_for(track.id)?;
        let has_lyrics = !existing.plain.trim().is_empty() || !existing.lines.is_empty();
        if !has_lyrics {
            if let Some(text) = record
                .lyrics
                .as_ref()
                .filter(|text| !text.trim().is_empty())
            {
                self.store_lyrics(&track, text, "archive")?;
                track.has_lyrics = true;
                changed = true;
            }
        }
        if changed {
            self.db.update_track_meta(&track)?;
        }
        Ok(changed)
    }

    fn local_lyrics(&self, track: &Track) -> Result<Option<LyricsPayload>> {
        for path in sidecar_candidates(Path::new(&track.path)) {
            if path.is_file() {
                let bytes = fs::read(&path)?;
                let text = crate::encoding::decode_text_bytes(&bytes);
                return Ok(Some(payload_from_text("sidecar", &text)));
            }
        }
        if let Ok(tags) = read_tags(Path::new(&track.path)) {
            if let Some(text) = tags.lyrics {
                return Ok(Some(payload_from_text("embedded", &text)));
            }
        }
        Ok(None)
    }

    fn store_lyrics(&self, track: &Track, lyrics: &str, source: &str) -> Result<()> {
        let sidecar = Path::new(&track.path).with_extension("lrc");
        if track.cue_index.is_none() {
            fs::File::create_new(&sidecar)?.write_all(lyrics.as_bytes())?;
            let _ = write_lyrics_tag(Path::new(&track.path), lyrics);
        }
        self.db.save_lyrics(
            track.id,
            &LyricsPayload {
                source: source.to_string(),
                lines: parse_lrc(lyrics),
                plain: lyrics.to_string(),
            },
        )
    }
}

fn facts_of(track: &Track) -> TrackFacts {
    TrackFacts {
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: if track.album.trim().is_empty() {
            None
        } else {
            Some(track.album.clone())
        },
        duration_ms: Some(track.duration_ms),
    }
}

fn lyrics_text(payload: &LyricsPayload) -> Option<String> {
    if !payload.plain.trim().is_empty() {
        return Some(payload.plain.clone());
    }
    if payload.lines.is_empty() {
        return None;
    }
    Some(
        payload
            .lines
            .iter()
            .map(|line| {
                let minutes = line.time_ms / 60_000;
                let seconds = (line.time_ms % 60_000) / 1000;
                let hundredths = (line.time_ms % 1000) / 10;
                format!("[{minutes:02}:{seconds:02}.{hundredths:02}]{}", line.text)
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn payload_from_text(source: &str, text: &str) -> LyricsPayload {
    let lines = parse_lrc(text);
    LyricsPayload {
        source: source.to_string(),
        lines,
        plain: text.to_string(),
    }
}

fn dirs_fallback(suffix: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(suffix)
}
