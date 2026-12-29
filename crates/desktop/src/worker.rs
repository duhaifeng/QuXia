use eframe::egui;
use quxia_core::*;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod index;
#[cfg(test)]
mod tests;

pub enum Cmd {
    Reload,
    AddRoot(String),
    Rescan,
    Play(Vec<i64>, i64),
    Toggle,
    Prev,
    Next,
    Seek(u64),
    Volume(f32),
    OutputDevices,
    Audio { settings: AudioSettings, save: bool },
    Settings(Settings),
    Export(PathBuf),
    Import(PathBuf),
    CreatePlaylist(String),
    AddTo(i64, Vec<i64>),
    RemoveFrom(i64, Vec<i64>),
    Edit(Track, TagEdit),
    Rename(Track, String),
    Move(Track, String),
    Delete(Vec<Track>),
    Enrich(Track),
    Like(Vec<i64>, bool),
}

pub enum Event {
    Catalog(Catalog),
    Settings(Settings),
    Player(PlayerSnapshot),
    OutputDevices(Vec<String>),
    Media(i64, Option<egui::ColorImage>, LyricsPayload),
    Info(String),
    Metadata(String),
    Error(String),
}

#[derive(Default)]
pub struct Catalog {
    pub tracks: Vec<Track>,
    pub folders: Vec<FolderNode>,
    pub playlists: Vec<Playlist>,
    pub members: std::collections::HashMap<i64, Vec<i64>>,
}

#[derive(Clone)]
struct Events(Sender<Event>, egui::Context);

impl Events {
    fn send(&self, event: Event) {
        if self.0.send(event).is_ok() {
            self.1.request_repaint();
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Current {
    id: Option<i64>,
    generation: u64,
}

impl Current {
    fn select(&mut self, id: Option<i64>) {
        self.id = id;
        self.generation += 1;
    }
}

// 各线程各用自己的 Library，这里只放需要互相协调的状态，耗时的曲库操作不持锁。
struct Session {
    now: Current,
    settings: Settings,
}

// 索引线程和播放控制之间的联系。
#[derive(Clone)]
struct Links {
    shared: Arc<Mutex<Session>>,
    events: Events,
    media: Sender<Current>,
    // 改写文件期间持有。退出时置为 true，等这一次写完，也不再开始新的写入。
    writing: Arc<Mutex<bool>>,
}

struct Lookup {
    track: Track,
    // 手动补全针对选中的文件，不因切歌取消。
    automatic: Option<Current>,
}

impl Lookup {
    fn valid(&self, session: &Session) -> bool {
        self.automatic.is_none_or(|request| {
            session.settings.auto_enrich
                && request == session.now
                && request.id == Some(self.track.id)
        })
    }
}

enum Job {
    Command(Cmd),
    Found(Lookup, Result<enrich::Enrichment>),
    Quit,
}

pub fn start(
    ctx: egui::Context,
    dir: PathBuf,
    readonly: bool,
) -> (Sender<Cmd>, Receiver<Event>, thread::JoinHandle<()>) {
    let (cmd, commands) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let events = Events(tx, ctx);
        if let Err(err) = run(commands, &events, dir, readonly) {
            events.send(Event::Error(err.to_string()));
        }
    });
    (cmd, rx, worker)
}

fn run(commands: Receiver<Cmd>, events: &Events, dir: PathBuf, readonly: bool) -> Result<()> {
    // Library::open 会初始化 SQLite；只读原型不能直接打开正式索引。
    if readonly {
        let original = Library::default_data_dir();
        if dir == original
            || dir
                .canonicalize()
                .is_ok_and(|path| original.canonicalize().ok() == Some(path))
            || dir.join("library.sqlite").is_symlink()
        {
            return Err(Error::msg("只读模式请将 QUXIA_DATA_DIR 指向曲库索引的副本"));
        }
    }
    let library = Library::open(dir)?;
    let mut settings = library.settings()?;
    settings.auto_enrich &= !readonly;
    let snapshot = library.restore_playback()?;
    events.send(Event::Settings(settings.clone()));
    events.send(Event::Player(snapshot.clone()));
    let mut now = Current::default();
    if snapshot.track_id.is_some() {
        now.select(snapshot.track_id);
    }
    let shared = Arc::new(Mutex::new(Session { now, settings }));
    let media = media_thread(library.share()?, shared.clone(), events.clone());
    if snapshot.track_id.is_some() {
        let _ = media.send(now);
    }
    let (jobs, inbox) = mpsc::channel();
    let (lookups, searches) = mpsc::channel();
    let watch = if readonly {
        None
    } else {
        lookup_thread(searches, jobs.clone(), Arc::downgrade(&shared));
        Some(index::watch_thread(jobs.clone(), events.clone()))
    };
    let links = Links {
        shared: shared.clone(),
        events: events.clone(),
        media: media.clone(),
        writing: Arc::default(),
    };
    index::start(inbox, library.share()?, links.clone(), watch);

    const POLL_INTERVAL: Duration = Duration::from_millis(250);
    let mut next_poll: Option<Instant> = None;
    let mut playback_save = PlaybackSave::default();
    loop {
        let cmd = if let Some(deadline) = next_poll {
            // 即使预览命令持续排队，到期也要优先同步曲末和歌词。
            if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
                match commands.recv_timeout(wait) {
                    Ok(cmd) => Some(cmd),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                None
            }
        } else {
            let Ok(cmd) = commands.recv() else { break };
            Some(cmd)
        };
        if matches!(cmd, Some(Cmd::OutputDevices)) {
            events.send(match playback::output_devices() {
                Ok(devices) => Event::OutputDevices(devices),
                Err(err) => Event::Error(format!("无法列出输出设备：{err}")),
            });
            continue;
        }
        let checkpoint = matches!(
            cmd,
            Some(Cmd::Play(..) | Cmd::Toggle | Cmd::Prev | Cmd::Next | Cmd::Seek(_))
        );
        let mut session = shared.lock().unwrap();
        let restart = matches!(cmd, Some(Cmd::Play(..) | Cmd::Prev | Cmd::Next));
        let explicit_play = matches!(cmd, Some(Cmd::Play(..)));
        let check_output = matches!(cmd, None | Some(Cmd::Toggle));
        let tick = cmd.is_none();
        let result = match cmd {
            None => library.player_snapshot(),
            Some(Cmd::Play(ids, start)) => match library.track(start) {
                Ok(Some(_)) if ids.contains(&start) => library.play_tracks(&ids, Some(start)),
                Ok(_) => {
                    events.send(Event::Error("目标曲目已不在播放队列或曲库中".into()));
                    continue;
                }
                Err(err) => Err(err),
            },
            Some(Cmd::Toggle) => library.toggle_playback(),
            Some(Cmd::Prev) => library.prev_track(),
            Some(Cmd::Next) => library.next_track(),
            Some(Cmd::Seek(ms)) => library.seek(ms),
            Some(Cmd::Volume(volume)) => {
                let volume = volume.clamp(0.0, 1.0);
                session.settings.volume = volume;
                library.set_volume(volume)
            }
            Some(Cmd::Audio {
                settings,
                save: false,
            }) => {
                let mut preview = session.settings.audio.clone();
                preview.effects = settings.effects;
                if let Err(err) = library.apply_audio(preview) {
                    events.send(Event::Error(err.to_string()));
                }
                continue;
            }
            Some(Cmd::Audio {
                settings,
                save: true,
            }) => {
                let mut next = session.settings.clone();
                next.audio = settings;
                let applied = library.apply_audio(next.audio.clone()).and_then(|_| {
                    library.save_settings(&next).map_err(|err| {
                        match library.apply_audio(session.settings.audio.clone()) {
                            Ok(()) => err,
                            Err(rollback) => {
                                Error::msg(format!("{err}；恢复播放设置失败：{rollback}"))
                            }
                        }
                    })
                });
                if let Err(err) = applied {
                    events.send(Event::Settings(session.settings.clone()));
                    events.send(Event::Error(err.to_string()));
                } else {
                    session.settings = next;
                }
                library.player_snapshot()
            }
            Some(Cmd::Settings(mut settings)) => {
                settings.auto_enrich &= !readonly;
                settings.volume = session.settings.volume;
                settings.audio = session.settings.audio.clone();
                if let Err(err) = library.save_settings(&settings) {
                    events.send(Event::Error(err.to_string()));
                } else {
                    if let Err(err) = library.set_repeat(settings.repeat) {
                        events.send(Event::Error(err.to_string()));
                    }
                    session.settings = settings;
                }
                events.send(Event::Settings(session.settings.clone()));
                continue;
            }
            Some(Cmd::Export(path)) => {
                let _ = jobs.send(Job::Command(Cmd::Export(path)));
                continue;
            }
            Some(cmd) if readonly && !matches!(cmd, Cmd::Reload) => {
                events.send(Event::Error("只读模式不能修改曲库或补全文件".into()));
                continue;
            }
            Some(Cmd::Enrich(track)) => {
                let _ = lookups.send(Lookup {
                    track,
                    automatic: None,
                });
                continue;
            }
            Some(cmd) => {
                let _ = jobs.send(Job::Command(cmd));
                continue;
            }
        };
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(err) => {
                events.send(Event::Error(err.to_string()));
                next_poll = (!tick).then(|| Instant::now() + POLL_INTERVAL);
                continue;
            }
        };
        let id = snapshot.track_id;
        if let Some((track_id, position_ms)) = playback_save.due(
            id,
            snapshot.position_ms,
            snapshot.playing,
            Instant::now(),
            checkpoint,
        ) {
            if let Err(err) = library.save_playback(track_id, position_ms) {
                events.send(Event::Error(err.to_string()));
            }
        }
        let changed = restart || id != session.now.id;
        let playing = snapshot.playing;
        let failed_output = check_output && id.is_some() && snapshot.audio.is_none();
        next_poll = playing.then(|| Instant::now() + POLL_INTERVAL);
        events.send(Event::Player(snapshot));
        if !playing && (explicit_play || failed_output || (changed && id.is_some())) {
            events.send(Event::Error(
                "无法播放曲目，请检查音频文件、格式及输出设备".into(),
            ));
        }
        if changed {
            session.now.select(id);
            if let Some(id) = id {
                let _ = media.send(session.now);
                if session.settings.auto_enrich && playing {
                    match library.track(id) {
                        Ok(Some(track)) => {
                            let _ = lookups.send(Lookup {
                                track,
                                automatic: Some(session.now),
                            });
                        }
                        Err(err) => events.send(Event::Error(err.to_string())),
                        Ok(None) => {}
                    }
                }
            }
        }
    }
    let mut closing = links.writing.lock().unwrap();
    *closing = true;
    let saved = library
        .player_snapshot()
        .and_then(|snapshot| match snapshot.track_id {
            Some(id) => library.save_playback(id, snapshot.position_ms),
            None => Ok(()),
        });
    if let Err(err) = saved {
        eprintln!("[播放] 退出时保存进度失败：{err}");
    }
    let _ = jobs.send(Job::Quit);
    Ok(())
}

// 播放中大约每 5 秒记一次进度。切歌、暂停和拖动立刻记。没有当前曲目时不覆盖上次记录。
#[derive(Default)]
struct PlaybackSave {
    track: Option<i64>,
    position_ms: u64,
    at: Option<Instant>,
}

impl PlaybackSave {
    fn due(
        &mut self,
        track: Option<i64>,
        position_ms: u64,
        playing: bool,
        now: Instant,
        checkpoint: bool,
    ) -> Option<(i64, u64)> {
        let track = track?;
        let changed = self.track != Some(track) || position_ms != self.position_ms;
        let periodic = playing
            && self
                .at
                .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(5));
        if self.track != Some(track) || (changed && (checkpoint || periodic)) {
            self.track = Some(track);
            self.position_ms = position_ms;
            self.at = Some(now);
            Some((track, position_ms))
        } else {
            None
        }
    }
}

fn lookup_thread(
    searches: Receiver<Lookup>,
    jobs: Sender<Job>,
    shared: std::sync::Weak<Mutex<Session>>,
) {
    thread::spawn(move || {
        for request in searches {
            if !shared
                .upgrade()
                .is_some_and(|session| request.valid(&session.lock().unwrap()))
            {
                continue;
            }
            let (lyrics, meta) = Library::enrich_needs(&request.track);
            if !lyrics && !meta && request.automatic.is_some() {
                continue;
            }
            let found = if lyrics || meta {
                enrich::lookup(&Library::enrich_facts(&request.track), lyrics, meta)
            } else {
                Ok(enrich::Enrichment::default())
            };
            if jobs.send(Job::Found(request, found)).is_err() {
                break;
            }
        }
    });
}

fn media_thread(library: Library, shared: Arc<Mutex<Session>>, events: Events) -> Sender<Current> {
    let (tx, rx) = mpsc::channel::<Current>();
    thread::spawn(move || {
        for request in rx {
            let Some(id) = request.id else { continue };
            if request != shared.lock().unwrap().now {
                continue;
            }
            let cover = library.cover_bytes(id);
            let lyrics = library.lyrics_for(id);
            let image = cover.ok().flatten().as_deref().and_then(thumbnail);
            let session = shared.lock().unwrap();
            if request == session.now {
                let lyrics = lyrics.unwrap_or_else(|err| {
                    events.send(Event::Error(err.to_string()));
                    LyricsPayload {
                        source: "none".into(),
                        plain: String::new(),
                        lines: Vec::new(),
                    }
                });
                events.send(Event::Media(id, image, lyrics));
            }
        }
    });
    tx
}

fn thumbnail(bytes: &[u8]) -> Option<egui::ColorImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let pixels = if image.width().max(image.height()) > 512 {
        image.thumbnail(512, 512)
    } else {
        image
    }
    .into_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, &pixels))
}

fn same_target(expected: &Track, actual: &Track) -> bool {
    expected.id == actual.id
        && expected.path == actual.path
        && expected.file_version == actual.file_version
        && expected.cue_path == actual.cue_path
        && expected.cue_index == actual.cue_index
}
