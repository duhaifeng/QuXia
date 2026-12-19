use crate::error::{Error, Result};
use crate::scan::ScannedTrack;
use crate::types::{
    ColorScheme, FileVersion, FolderNode, LibraryRoot, LyricsPayload, NamedCount, Playlist, Repeat,
    Settings, Track, TrackQuery,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS roots (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE
            );
            CREATE TABLE IF NOT EXISTS tracks (
                id INTEGER PRIMARY KEY,
                root_id INTEGER NOT NULL,
                path TEXT NOT NULL,
                cue_path TEXT,
                cue_index INTEGER,
                start_ms INTEGER NOT NULL DEFAULT 0,
                end_ms INTEGER,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                album TEXT NOT NULL,
                album_artist TEXT NOT NULL,
                track_number INTEGER,
                disc_number INTEGER,
                duration_ms INTEGER NOT NULL,
                year INTEGER,
                genre TEXT NOT NULL,
                has_cover INTEGER NOT NULL,
                has_lyrics INTEGER NOT NULL,
                file_name TEXT NOT NULL,
                folder TEXT NOT NULL,
                UNIQUE(path, cue_index)
            );
            CREATE TABLE IF NOT EXISTS playlists (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE
            );
            CREATE TABLE IF NOT EXISTS playlist_tracks (
                playlist_id INTEGER NOT NULL,
                track_id INTEGER NOT NULL,
                position INTEGER NOT NULL,
                PRIMARY KEY (playlist_id, track_id)
            );
            CREATE TABLE IF NOT EXISTS lyrics (
                track_id INTEGER PRIMARY KEY,
                source TEXT NOT NULL,
                content TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS playlist_tracks_by_track ON playlist_tracks(track_id);
            -- 仅当前连接清理关联，旧客户端仍可能用整表删除再插入的方式重扫。
            CREATE TEMP TRIGGER remove_track_links AFTER DELETE ON main.tracks
            BEGIN
                DELETE FROM playlist_tracks WHERE track_id = OLD.id;
                DELETE FROM lyrics WHERE track_id = OLD.id;
            END;

            -- 旧库的 INTEGER PRIMARY KEY 会复用已删除的编号，空库也要记住分配上限。
            CREATE TABLE IF NOT EXISTS scan_ids (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                last_root INTEGER NOT NULL,
                last_track INTEGER NOT NULL
            );
            INSERT INTO scan_ids
            SELECT 1, COALESCE((SELECT MAX(id) FROM roots), 0),
                MAX(COALESCE((SELECT MAX(id) FROM tracks), 0),
                    COALESCE((SELECT MAX(track_id) FROM playlist_tracks), 0),
                    COALESCE((SELECT MAX(track_id) FROM lyrics), 0))
            ON CONFLICT(singleton) DO UPDATE SET
                last_root = MAX(last_root, excluded.last_root),
                last_track = MAX(last_track, excluded.last_track);
            ",
        )?;
        let mut columns = conn.prepare("PRAGMA table_info(tracks)")?;
        let names = columns.query_map([], |row| row.get::<_, String>(1))?;
        let has_stars = names
            .filter_map(|name| name.ok())
            .any(|name| name == "stars");
        drop(columns);
        if !has_stars {
            conn.execute(
                "ALTER TABLE tracks ADD COLUMN stars INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        Ok(Self { conn })
    }

    pub fn add_root(&self, path: &str) -> Result<LibraryRoot> {
        let tx = self.conn.unchecked_transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO roots(id, path) SELECT last_root + 1, ?1 FROM scan_ids",
            params![path],
        )?;
        if inserted != 0 {
            tx.execute("UPDATE scan_ids SET last_root = last_root + 1", [])?;
        }
        let id: i64 = tx.query_row(
            "SELECT id FROM roots WHERE path = ?1",
            params![path],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(LibraryRoot {
            id,
            path: path.to_string(),
        })
    }

    pub fn remove_root(&self, root_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM tracks WHERE root_id = ?1", params![root_id])?;
        tx.execute("DELETE FROM roots WHERE id = ?1", params![root_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn roots(&self) -> Result<Vec<LibraryRoot>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path FROM roots ORDER BY path")?;
        let rows = stmt.query_map([], |row| {
            Ok(LibraryRoot {
                id: row.get(0)?,
                path: row.get(1)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn replace_root_tracks(&self, root_id: i64, tracks: &[ScannedTrack]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let mut last_id: i64 = tx
            .query_row(
                "SELECT last_track FROM scan_ids WHERE EXISTS (SELECT 1 FROM roots WHERE id = ?1)",
                params![root_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::msg("曲库目录已移除"))?;
        // SQLite 的 UNIQUE(path, cue_index) 不能匹配 cue_index 为 NULL 的单曲。
        let mut previous = {
            let mut stmt =
                tx.prepare("SELECT path, cue_index, id FROM tracks WHERE root_id = ?1")?;
            let rows = stmt.query_map(params![root_id], |row| {
                let key = (row.get::<_, String>(0)?, row.get::<_, Option<u32>>(1)?);
                Ok((key, row.get::<_, i64>(2)?))
            })?;
            rows.collect::<rusqlite::Result<HashMap<_, _>>>()?
        };
        {
            let mut stmt = tx.prepare(
                "INSERT INTO tracks(
                    root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                    album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                    has_lyrics, file_name, folder, stars, id
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,
                    ?17 OR EXISTS (SELECT 1 FROM lyrics WHERE track_id = ?21),?18,?19,COALESCE(?20, 0),?21)
                ON CONFLICT(id) DO UPDATE SET
                    (cue_path, start_ms, end_ms, title, artist, album, album_artist, track_number,
                     disc_number, duration_ms, year, genre, has_cover, has_lyrics, stars) =
                    (?3,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,excluded.has_lyrics,
                     COALESCE(?20, tracks.stars))",
            )?;
            for track in tracks {
                let key = (track.path.to_string_lossy().into_owned(), track.cue_index);
                let id = match previous.remove(&key) {
                    Some(id) => id,
                    None => {
                        last_id = last_id
                            .checked_add(1)
                            .ok_or_else(|| Error::msg("曲目编号已耗尽"))?;
                        last_id
                    }
                };
                let file_name = track
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let folder = track
                    .path
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                stmt.execute(params![
                    root_id,
                    key.0,
                    track.cue_path.as_ref().map(|p| p.to_string_lossy()),
                    track.cue_index,
                    track.start_ms as i64,
                    track.end_ms.map(|v| v as i64),
                    track.title,
                    track.artist,
                    track.album,
                    track.album_artist,
                    track.track_number,
                    track.disc_number,
                    track.duration_ms as i64,
                    track.year,
                    track.genre,
                    track.has_cover as i64,
                    track.has_lyrics as i64,
                    file_name,
                    folder,
                    track.stars.map(i64::from),
                    id,
                ])?;
            }
            let mut delete = tx.prepare("DELETE FROM tracks WHERE id = ?1")?;
            for id in previous.into_values() {
                delete.execute(params![id])?;
            }
        }
        tx.execute("UPDATE scan_ids SET last_track = ?1", params![last_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn query_tracks(&self, query: &TrackQuery) -> Result<Vec<Track>> {
        let mut sql = String::from(
            "SELECT id, root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                    album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                    has_lyrics, file_name, folder, stars FROM tracks WHERE 1=1",
        );
        let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        match query.view.as_str() {
            "folder" => {
                if let Some(root_id) = query.root_id {
                    sql.push_str(" AND root_id = ?");
                    values.push(Box::new(root_id));
                }
                if let Some(folder) = &query.folder {
                    sql.push_str(" AND (folder = ? OR folder LIKE ?)");
                    values.push(Box::new(folder.clone()));
                    values.push(Box::new(format!("{folder}/%")));
                }
            }
            "album" => {
                if let Some(album) = &query.album {
                    sql.push_str(" AND album = ?");
                    values.push(Box::new(album.clone()));
                }
            }
            "artist" => {
                if let Some(artist) = &query.artist {
                    sql.push_str(" AND artist = ?");
                    values.push(Box::new(artist.clone()));
                }
            }
            "playlist" => {
                if let Some(playlist_id) = query.playlist_id {
                    sql = String::from(
                        "SELECT t.id, t.root_id, t.path, t.cue_path, t.cue_index, t.start_ms, t.end_ms,
                                t.title, t.artist, t.album, t.album_artist, t.track_number, t.disc_number,
                                t.duration_ms, t.year, t.genre, t.has_cover, t.has_lyrics, t.file_name, t.folder,
                                t.stars
                         FROM playlist_tracks pt
                         JOIN tracks t ON t.id = pt.track_id
                         WHERE pt.playlist_id = ?",
                    );
                    values.push(Box::new(playlist_id));
                }
            }
            _ => {}
        }

        if let Some(search) = query.search.as_ref().filter(|s| !s.trim().is_empty()) {
            sql.push_str(
                " AND (title LIKE ? OR artist LIKE ? OR album LIKE ? OR file_name LIKE ?)",
            );
            let like = format!("%{}%", search.trim());
            for _ in 0..4 {
                values.push(Box::new(like.clone()));
            }
        }

        let sort = query.sort.as_deref().unwrap_or(match query.view.as_str() {
            "album" => "track_number",
            "playlist" => "position",
            _ => "title",
        });
        let desc = query.desc.unwrap_or(false);
        let order = if desc { "DESC" } else { "ASC" };
        if query.view == "playlist" {
            sql.push_str(&format!(" ORDER BY pt.position {order}"));
        } else {
            let column = match sort {
                "artist" => "artist",
                "album" => "album",
                "duration_ms" => "duration_ms",
                "track_number" => "track_number",
                "file_name" => "file_name",
                "folder" => "folder",
                _ => "title",
            };
            sql.push_str(&format!(" ORDER BY {column} {order}, title ASC"));
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let params: Vec<&dyn rusqlite::types::ToSql> = values.iter().map(|v| v.as_ref()).collect();
        let rows = stmt.query_map(params.as_slice(), map_track)?;
        let mut tracks = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        // 先释放 SQLite 读锁。播放队列无需为每首待播曲目访问文件系统。
        drop(stmt);
        for track in &mut tracks {
            track.file_version = FileVersion::read(&track.path);
        }
        Ok(tracks)
    }

    const TRACK_BY_ID: &'static str =
        "SELECT id, root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                        album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                        has_lyrics, file_name, folder, stars FROM tracks WHERE id = ?1";

    pub fn track(&self, id: i64) -> Result<Option<Track>> {
        let mut track = self
            .conn
            .query_row(Self::TRACK_BY_ID, params![id], map_track)
            .optional()?;
        if let Some(t) = &mut track {
            t.file_version = FileVersion::read(&t.path);
        }
        Ok(track)
    }

    // 整条队列使用同一个索引快照，避免逐曲编译查询和重复获取读锁。
    pub fn queue_tracks(&self, ids: &[i64]) -> Result<Vec<Track>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut tracks = Vec::with_capacity(ids.len());
        {
            let mut stmt = tx.prepare(Self::TRACK_BY_ID)?;
            for id in ids {
                if let Some(track) = stmt.query_row([id], map_track).optional()? {
                    tracks.push(track);
                }
            }
        }
        tx.commit()?;
        Ok(tracks)
    }

    pub fn albums(&self) -> Result<Vec<NamedCount>> {
        named_counts(
            &self.conn,
            "SELECT CASE WHEN album = '' THEN '未知专辑' ELSE album END, album_artist, COUNT(*)
             FROM tracks GROUP BY 1, 2 ORDER BY 1",
        )
    }

    pub fn artists(&self) -> Result<Vec<NamedCount>> {
        named_counts(
            &self.conn,
            "SELECT CASE WHEN artist = '' THEN '未知艺人' ELSE artist END, '', COUNT(*)
             FROM tracks GROUP BY 1 ORDER BY 1",
        )
    }

    pub fn folder_tree(&self) -> Result<Vec<FolderNode>> {
        let roots = self.roots()?;
        let mut out = Vec::new();
        for root in roots {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT folder FROM tracks WHERE root_id = ?1")?;
            let folders: Vec<String> = stmt
                .query_map(params![root.id], |row| row.get(0))?
                .filter_map(|r| r.ok())
                .collect();
            out.push(build_tree(&root, &folders));
        }
        Ok(out)
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.name, COUNT(pt.track_id)
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             GROUP BY p.id
             ORDER BY p.name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                count: row.get(2)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn create_playlist(&self, name: &str) -> Result<Playlist> {
        self.conn
            .execute("INSERT INTO playlists(name) VALUES (?1)", params![name])?;
        Ok(Playlist {
            id: self.conn.last_insert_rowid(),
            name: name.to_string(),
            count: 0,
        })
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE playlists SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_to_playlist(&self, playlist_id: i64, track_ids: &[i64]) -> Result<()> {
        let mut position: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;
        for track_id in track_ids {
            position += 1;
            self.conn.execute(
                "INSERT OR IGNORE INTO playlist_tracks(playlist_id, track_id, position) VALUES (?1, ?2, ?3)",
                params![playlist_id, track_id, position],
            )?;
        }
        Ok(())
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, track_ids: &[i64]) -> Result<()> {
        for track_id in track_ids {
            self.conn.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                params![playlist_id, track_id],
            )?;
        }
        Ok(())
    }

    pub fn update_track_meta(&self, track: &Track) -> Result<()> {
        self.conn.execute(
            "UPDATE tracks SET path=?2, title=?3, artist=?4, album=?5, album_artist=?6, track_number=?7,
                    disc_number=?8, year=?9, genre=?10, has_cover=?11, has_lyrics=?12, file_name=?13, folder=?14
             WHERE id=?1",
            params![
                track.id,
                track.path,
                track.title,
                track.artist,
                track.album,
                track.album_artist,
                track.track_number,
                track.disc_number,
                track.year,
                track.genre,
                track.has_cover as i64,
                track.has_lyrics as i64,
                track.file_name,
                track.folder,
            ],
        )?;
        Ok(())
    }

    pub fn set_stars(&self, id: i64, stars: u8) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE tracks SET stars = ?2 WHERE id = ?1",
            params![id, i64::from(stars)],
        )?;
        if changed == 0 {
            return Err(Error::msg("找不到曲目"));
        }
        Ok(())
    }

    pub fn delete_tracks(&self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute("DELETE FROM tracks WHERE id = ?1", params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_lyrics(&self, track_id: i64, payload: &LyricsPayload) -> Result<()> {
        let content = if payload.lines.is_empty() {
            payload.plain.clone()
        } else {
            payload
                .lines
                .iter()
                .map(|line| format!("[{}]{}", format_lrc_time(line.time_ms), line.text))
                .collect::<Vec<_>>()
                .join("\n")
        };
        self.conn.execute(
            "INSERT INTO lyrics(track_id, source, content) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id) DO UPDATE SET source=excluded.source, content=excluded.content",
            params![track_id, payload.source, content],
        )?;
        self.conn.execute(
            "UPDATE tracks SET has_lyrics = 1 WHERE id = ?1",
            params![track_id],
        )?;
        Ok(())
    }

    pub fn load_lyrics(&self, track_id: i64) -> Result<Option<(String, String)>> {
        self.conn
            .query_row(
                "SELECT source, content FROM lyrics WHERE track_id = ?1",
                params![track_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn settings(&self) -> Result<Settings> {
        let mut settings = Settings::default();
        let mut stmt = self.conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows.flatten() {
            match row.0.as_str() {
                "auto_enrich" => settings.auto_enrich = row.1 == "1",
                "lyrics_visible" => settings.lyrics_visible = row.1 == "1",
                "volume" => {
                    settings.volume = row
                        .1
                        .parse::<f32>()
                        .ok()
                        .filter(|v| (0.0..=1.0).contains(v))
                        .unwrap_or(settings.volume)
                }
                "audio" => {
                    settings.audio = serde_json::from_str(&row.1).unwrap_or_default();
                    settings.audio.effects = settings.audio.effects.sanitized();
                    settings.audio.rate = settings
                        .audio
                        .rate
                        .filter(|r| matches!(r, 44100 | 48000 | 96000));
                }
                "sidebar_width" => {
                    settings.sidebar_width = row.1.parse().unwrap_or(settings.sidebar_width)
                }
                "lyrics_width" => {
                    settings.lyrics_width = row.1.parse().unwrap_or(settings.lyrics_width)
                }
                "repeat" => {
                    settings.repeat = match row.1.as_str() {
                        "all" => Repeat::All,
                        "one" => Repeat::One,
                        "shuffle" => Repeat::Shuffle,
                        _ => Repeat::Off,
                    }
                }
                "scheme" => {
                    settings.scheme = if row.1 == "light" {
                        crate::types::ColorScheme::Light
                    } else {
                        crate::types::ColorScheme::Dark
                    }
                }
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let pairs = [
            (
                "auto_enrich",
                if settings.auto_enrich { "1" } else { "0" }.to_string(),
            ),
            (
                "lyrics_visible",
                if settings.lyrics_visible { "1" } else { "0" }.to_string(),
            ),
            ("volume", settings.volume.to_string()),
            ("audio", serde_json::to_string(&settings.audio)?),
            ("sidebar_width", settings.sidebar_width.to_string()),
            ("lyrics_width", settings.lyrics_width.to_string()),
            (
                "repeat",
                match settings.repeat {
                    Repeat::All => "all",
                    Repeat::One => "one",
                    Repeat::Shuffle => "shuffle",
                    Repeat::Off => "off",
                }
                .to_string(),
            ),
            (
                "scheme",
                match settings.scheme {
                    ColorScheme::Light => "light",
                    ColorScheme::Dark => "dark",
                }
                .to_string(),
            ),
        ];
        let tx = self.conn.unchecked_transaction()?;
        for (key, value) in pairs {
            tx.execute(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn playback(&self) -> Result<Option<(i64, u64, Vec<i64>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT key, value FROM settings WHERE key IN ('playback_track', 'playback_position_ms', 'playback_queue')",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut track = None;
        let mut position_ms = 0;
        let mut queue = Vec::new();
        for row in rows {
            let (key, value) = row?;
            match key.as_str() {
                "playback_track" => track = value.parse().ok(),
                "playback_position_ms" => position_ms = value.parse().unwrap_or(0),
                "playback_queue" => {
                    queue = value.split(',').filter_map(|id| id.parse().ok()).collect();
                }
                _ => {}
            }
        }
        Ok(track.map(|id| (id, position_ms, queue)))
    }

    pub fn save_playback(
        &self,
        track_id: Option<i64>,
        position_ms: u64,
        queue: &[i64],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(id) = track_id {
            let queued = queue
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            for (key, value) in [
                ("playback_track", id.to_string()),
                ("playback_position_ms", position_ms.to_string()),
                ("playback_queue", queued),
            ] {
                tx.execute(
                    "INSERT INTO settings(key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key, value],
                )?;
            }
        } else {
            tx.execute(
                "DELETE FROM settings WHERE key IN ('playback_track', 'playback_position_ms', 'playback_queue')",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn map_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        root_id: row.get(1)?,
        path: row.get(2)?,
        file_version: None,
        cue_path: row.get(3)?,
        cue_index: row.get::<_, Option<i64>>(4)?.map(|v| v as u32),
        start_ms: row.get::<_, i64>(5)? as u64,
        end_ms: row.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        title: row.get(7)?,
        artist: row.get(8)?,
        album: row.get(9)?,
        album_artist: row.get(10)?,
        track_number: row.get::<_, Option<i64>>(11)?.map(|v| v as u32),
        disc_number: row.get::<_, Option<i64>>(12)?.map(|v| v as u32),
        duration_ms: row.get::<_, i64>(13)? as u64,
        year: row.get::<_, Option<i64>>(14)?.map(|v| v as u32),
        genre: row.get(15)?,
        has_cover: row.get::<_, i64>(16)? != 0,
        has_lyrics: row.get::<_, i64>(17)? != 0,
        file_name: row.get(18)?,
        folder: row.get(19)?,
        stars: row.get::<_, i64>(20)?.clamp(0, 5) as u8,
    })
}

fn named_counts(conn: &Connection, sql: &str) -> Result<Vec<NamedCount>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        Ok(NamedCount {
            name: row.get(0)?,
            extra: row.get(1)?,
            count: row.get(2)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

fn build_tree(root: &LibraryRoot, folders: &[String]) -> FolderNode {
    let root_path = PathBuf::from(&root.path);
    let mut children_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for folder in folders {
        let path = PathBuf::from(folder);
        if path == root_path {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(&root_path) {
            let mut current = root.path.clone();
            for component in rel.components() {
                let name = component.as_os_str().to_string_lossy().to_string();
                let next = PathBuf::from(&current).join(&name);
                let next_s = next.to_string_lossy().to_string();
                children_map.entry(current.clone()).or_default();
                let list = children_map.entry(current.clone()).or_default();
                if !list.contains(&next_s) {
                    list.push(next_s.clone());
                }
                current = next_s;
            }
        }
    }
    fn node(path: &str, map: &BTreeMap<String, Vec<String>>, root_id: i64) -> FolderNode {
        let name = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_string();
        let children = map
            .get(path)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|child| node(&child, map, root_id))
            .collect();
        FolderNode {
            name,
            path: path.to_string(),
            root_id,
            children,
        }
    }
    node(&root.path, &children_map, root.id)
}

fn format_lrc_time(ms: u64) -> String {
    let minutes = ms / 60_000;
    let seconds = (ms % 60_000) / 1000;
    let hundredths = (ms % 1000) / 10;
    format!("{minutes:02}:{seconds:02}.{hundredths:02}")
}
