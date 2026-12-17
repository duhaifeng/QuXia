use crate::worker::Catalog;
use quxia_core::Track;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

// The browser is an ordered list of indices. Playback and selection refer to stable track IDs.
#[derive(Default, Clone, PartialEq, Eq, Debug, Hash)]
pub enum Source {
    #[default]
    All,
    Folder(i64, String),
    Album(String),
    Artist(String),
    Playlist(i64),
    Liked,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Order,
    Number,
    #[default]
    Title,
    Artist,
    Album,
    Duration,
    File,
}

#[derive(Default)]
pub struct Browser {
    pub catalog: Catalog,
    pub rows: Vec<usize>,
    pub source: Source,
    pub search: String,
    pub selected: HashSet<i64>,
    pub column: Column,
    pub descending: bool,
    pub artists: Vec<(String, usize)>,
    pub albums: Vec<(String, usize)>,
    pub scroll_top: bool,
    pub scroll_to: Option<usize>,
    pub anchor: Option<i64>,
    by_id: HashMap<i64, usize>,
    keys: Vec<String>,
}

impl Browser {
    pub fn replace(&mut self, catalog: Catalog) {
        let mut artists = BTreeMap::new();
        let mut albums = BTreeMap::new();
        self.by_id.clear();
        self.keys.clear();
        for (i, t) in catalog.tracks.iter().enumerate() {
            self.by_id.insert(t.id, i);
            *artists.entry(t.artist.clone()).or_default() += 1;
            *albums.entry(t.album.clone()).or_default() += 1;
            self.keys.push(
                format!("{}\n{}\n{}\n{}", t.title, t.artist, t.album, t.file_name).to_lowercase(),
            );
        }
        self.artists = artists.into_iter().collect();
        self.albums = albums.into_iter().collect();
        self.catalog = catalog;
        self.filter();
    }
    pub fn track(&self, id: i64) -> Option<&Track> {
        self.by_id.get(&id).map(|i| &self.catalog.tracks[*i])
    }
    pub fn reveal(&mut self, id: i64) -> Option<usize> {
        if !self.by_id.contains_key(&id) {
            return None;
        }
        if let Some(row) = self.row_index(id) {
            return Some(row);
        }
        if !self.search.is_empty() {
            self.search.clear();
            self.filter();
            if let Some(row) = self.row_index(id) {
                return Some(row);
            }
        }
        self.open(Source::All);
        self.row_index(id)
    }

    fn row_index(&self, id: i64) -> Option<usize> {
        self.rows
            .iter()
            .position(|&i| self.catalog.tracks[i].id == id)
    }

    pub fn ids(&self) -> Vec<i64> {
        self.rows
            .iter()
            .map(|&i| self.catalog.tracks[i].id)
            .collect()
    }
    pub fn title(&self) -> &str {
        match &self.source {
            Source::All => "全部歌曲",
            Source::Folder(_, path) => Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path),
            Source::Artist(s) if s.is_empty() => "未知艺人",
            Source::Album(s) if s.is_empty() => "未知专辑",
            Source::Artist(s) | Source::Album(s) => s,
            Source::Playlist(id) => self
                .catalog
                .playlists
                .iter()
                .find(|p| p.id == *id)
                .map_or("播放列表", |p| p.name.as_str()),
            Source::Liked => "我喜欢",
        }
    }
    pub fn open(&mut self, source: Source) {
        self.column = match source {
            Source::Playlist(_) => Column::Order,
            Source::Album(_) => Column::Number,
            _ => Column::Title,
        };
        self.descending = false;
        self.source = source;
        self.search.clear();
        self.selected.clear();
        self.anchor = None;
        self.scroll_top = true;
        self.filter();
    }
    pub fn sort_by(&mut self, column: Column) {
        self.descending = self.column == column && !self.descending;
        self.column = column;
        self.scroll_top = true;
        self.filter();
    }
    pub fn filter(&mut self) {
        let tracks = &self.catalog.tracks;
        let keyword = self.search.trim().to_lowercase();
        self.rows.clear();
        if let Source::Playlist(id) = self.source {
            self.rows.extend(
                self.catalog
                    .members
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| self.by_id.get(id).copied()),
            );
        } else {
            self.rows.extend((0..tracks.len()).filter(|&i| {
                let t = &tracks[i];
                match &self.source {
                    Source::Folder(root, path) => {
                        t.root_id == *root && Path::new(&t.folder).starts_with(path)
                    }
                    Source::Album(name) => t.album == *name,
                    Source::Artist(name) => t.artist == *name,
                    Source::Liked => t.stars == 5,
                    _ => true,
                }
            }));
        }
        if !keyword.is_empty() {
            self.rows.retain(|&i| self.keys[i].contains(&keyword));
        }
        if self.column != Column::Order {
            self.rows.sort_unstable_by(|&a, &b| {
                let (l, r) = (&tracks[a], &tracks[b]);
                let ord = match self.column {
                    Column::Number => {
                        (l.disc_number, l.track_number).cmp(&(r.disc_number, r.track_number))
                    }
                    Column::Artist => l.artist.cmp(&r.artist),
                    Column::Album => l.album.cmp(&r.album),
                    Column::Duration => l.duration_ms.cmp(&r.duration_ms),
                    Column::File => l.file_name.cmp(&r.file_name),
                    _ => l.title.cmp(&r.title),
                }
                .then(l.id.cmp(&r.id));
                if self.descending {
                    ord.reverse()
                } else {
                    ord
                }
            });
        }
        if !self.selected.is_empty() {
            let visible: HashSet<_> = self.ids().into_iter().collect();
            self.selected.retain(|id| visible.contains(id));
        }
    }
    pub fn select(&mut self, row: usize, add: bool, range: bool) {
        let tracks = &self.catalog.tracks;
        let id = tracks[self.rows[row]].id;
        if !add {
            self.selected.clear();
        }
        if range {
            if let Some(start) = self
                .rows
                .iter()
                .position(|&i| Some(tracks[i].id) == self.anchor)
            {
                self.selected.extend(
                    self.rows[start.min(row)..=start.max(row)]
                        .iter()
                        .map(|&i| tracks[i].id),
                );
                return;
            }
        }
        if !self.selected.insert(id) {
            self.selected.remove(&id);
        }
        self.anchor = Some(id);
    }
}
