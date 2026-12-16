use crate::error::Result;
use crate::scan::ScannedTrack;
use crate::types::{
    FolderNode, LibraryRoot, LyricsPayload, NamedCount, Playlist, Settings, Track, TrackQuery,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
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
            ",
        )?;
        Ok(Self { conn })
    }

    pub fn add_root(&self, path: &str) -> Result<LibraryRoot> {
        self.conn
            .execute("INSERT OR IGNORE INTO roots(path) VALUES (?1)", params![path])?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM roots WHERE path = ?1",
            params![path],
            |row| row.get(0),
        )?;
        Ok(LibraryRoot {
            id,
            path: path.to_string(),
        })
    }

    pub fn remove_root(&self, root_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM tracks WHERE root_id = ?1", params![root_id])?;
        self.conn
            .execute("DELETE FROM roots WHERE id = ?1", params![root_id])?;
        Ok(())
    }

    pub fn roots(&self) -> Result<Vec<LibraryRoot>> {
        let mut stmt = self.conn.prepare("SELECT id, path FROM roots ORDER BY path")?;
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
        tx.execute("DELETE FROM tracks WHERE root_id = ?1", params![root_id])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO tracks(
                    root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                    album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                    has_lyrics, file_name, folder
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            )?;
            for track in tracks {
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
                    track.path.to_string_lossy(),
                    track.cue_path.as_ref().map(|p| p.to_string_lossy().to_string()),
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
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn query_tracks(&self, query: &TrackQuery) -> Result<Vec<Track>> {
        let mut sql = String::from(
            "SELECT id, root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                    album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                    has_lyrics, file_name, folder FROM tracks WHERE 1=1",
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
                                t.duration_ms, t.year, t.genre, t.has_cover, t.has_lyrics, t.file_name, t.folder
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
            sql.push_str(" AND (title LIKE ? OR artist LIKE ? OR album LIKE ? OR file_name LIKE ?)");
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
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn track(&self, id: i64) -> Result<Option<Track>> {
        self.conn
            .query_row(
                "SELECT id, root_id, path, cue_path, cue_index, start_ms, end_ms, title, artist, album,
                        album_artist, track_number, disc_number, duration_ms, year, genre, has_cover,
                        has_lyrics, file_name, folder FROM tracks WHERE id = ?1",
                params![id],
                map_track,
            )
            .optional()
            .map_err(Into::into)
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
        self.conn
            .execute("UPDATE playlists SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", params![id])?;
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

    pub fn delete_tracks(&self, ids: &[i64]) -> Result<()> {
        for id in ids {
            self.conn
                .execute("DELETE FROM playlist_tracks WHERE track_id = ?1", params![id])?;
            self.conn
                .execute("DELETE FROM lyrics WHERE track_id = ?1", params![id])?;
            self.conn
                .execute("DELETE FROM tracks WHERE id = ?1", params![id])?;
        }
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
                "volume" => settings.volume = row.1.parse().unwrap_or(0.85),
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let pairs = [
            ("auto_enrich", if settings.auto_enrich { "1" } else { "0" }.to_string()),
            (
                "lyrics_visible",
                if settings.lyrics_visible { "1" } else { "0" }.to_string(),
            ),
            ("volume", settings.volume.to_string()),
        ];
        for (key, value) in pairs {
            self.conn.execute(
                "INSERT INTO settings(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )?;
        }
        Ok(())
    }
}

fn map_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        root_id: row.get(1)?,
        path: row.get(2)?,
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
