use crate::error::{Error, Result};
use crate::types::{PlayerSnapshot, Track};
use rodio::{Decoder, OutputStream, Sink, Source};
use std::collections::HashSet;
use std::fs::File;
use std::io::BufReader;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub(crate) enum Command {
    Play { tracks: Vec<Track>, index: usize },
    Relocate(i64, String),
    Remove(HashSet<i64>),
    Toggle,
    Pause,
    Resume,
    Stop,
    Next,
    Prev,
    Seek(u64),
    Volume(f32),
    Snapshot(Sender<PlayerSnapshot>),
}

pub struct Player {
    tx: Sender<Command>,
}

impl Player {
    pub fn start() -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("quxia-audio".into())
            .spawn(move || audio_thread(rx))
            .map_err(|e| Error::msg(e.to_string()))?;
        Ok(Self { tx })
    }

    pub fn play_tracks(&self, tracks: Vec<Track>, index: usize) -> Result<()> {
        self.tx
            .send(Command::Play { tracks, index })
            .map_err(|e| Error::msg(e.to_string()))
    }

    pub fn toggle(&self) -> Result<()> {
        self.send(Command::Toggle)
    }
    pub fn pause(&self) -> Result<()> {
        self.send(Command::Pause)
    }
    pub fn resume(&self) -> Result<()> {
        self.send(Command::Resume)
    }
    pub fn stop(&self) -> Result<()> {
        self.send(Command::Stop)
    }
    pub fn next(&self) -> Result<()> {
        self.send(Command::Next)
    }
    pub fn prev(&self) -> Result<()> {
        self.send(Command::Prev)
    }
    pub fn seek(&self, position_ms: u64) -> Result<()> {
        self.send(Command::Seek(position_ms))
    }
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        self.send(Command::Volume(volume.clamp(0.0, 1.0)))
    }

    pub fn snapshot(&self) -> Result<PlayerSnapshot> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Command::Snapshot(tx))
            .map_err(|e| Error::msg(e.to_string()))?;
        rx.recv_timeout(Duration::from_secs(2))
            .map_err(|e| Error::msg(e.to_string()))
    }

    pub(crate) fn send(&self, command: Command) -> Result<()> {
        self.tx.send(command).map_err(|e| Error::msg(e.to_string()))
    }
}

fn audio_thread(rx: Receiver<Command>) {
    let Ok((_stream, handle)) = OutputStream::try_default() else {
        eprintln!("[playback] 无法打开音频输出");
        drain_until_closed(rx);
        return;
    };
    let mut state = AudioState::new(move || Sink::try_new(&handle));
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(command) => state.handle(command),
            Err(mpsc::RecvTimeoutError::Timeout) => state.tick(),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn drain_until_closed(rx: Receiver<Command>) {
    while let Ok(command) = rx.recv() {
        if let Command::Snapshot(tx) = command {
            let _ = tx.send(PlayerSnapshot {
                track_id: None,
                playing: false,
                position_ms: 0,
                duration_ms: 0,
                volume: 0.85,
                queue: Vec::new(),
                queue_index: None,
            });
        }
    }
}

struct AudioState {
    make_sink: Box<dyn Fn() -> std::result::Result<Sink, rodio::PlayError>>,
    sink: Option<Sink>,
    queue: Vec<Track>,
    index: Option<usize>,
    volume: f32,
    started_at_ms: u64,
}

impl AudioState {
    fn new(make_sink: impl Fn() -> std::result::Result<Sink, rodio::PlayError> + 'static) -> Self {
        Self {
            make_sink: Box::new(make_sink),
            sink: None,
            queue: Vec::new(),
            index: None,
            volume: 0.85,
            started_at_ms: 0,
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Play { tracks, index } => {
                self.queue = tracks;
                self.index = self.queue.len().checked_sub(1).map(|last| index.min(last));
                self.sink = None;
                self.start_current(0, false);
            }
            Command::Relocate(id, path) => {
                for track in self.queue.iter_mut().filter(|t| t.id == id) {
                    track.path.clone_from(&path);
                }
            }
            Command::Remove(ids) => {
                let current = self.index.map(|index| {
                    let remaining = self.queue[..index]
                        .iter()
                        .filter(|t| !ids.contains(&t.id))
                        .count();
                    (remaining, ids.contains(&self.queue[index].id))
                });
                self.queue.retain(|t| !ids.contains(&t.id));
                if let Some((index, removed)) = current {
                    self.index = Some(index);
                    if removed {
                        let playing = self.sink.take().is_some_and(|sink| !sink.is_paused());
                        if playing && index < self.queue.len() {
                            self.start_current(0, false);
                        } else {
                            self.index = None;
                            self.started_at_ms = 0;
                        }
                    }
                }
            }
            Command::Toggle => {
                if let Some(sink) = &self.sink {
                    if sink.is_paused() {
                        sink.play();
                    } else {
                        sink.pause();
                    }
                }
            }
            Command::Pause => {
                if let Some(sink) = &self.sink {
                    sink.pause();
                }
            }
            Command::Resume => {
                if let Some(sink) = &self.sink {
                    sink.play();
                }
            }
            Command::Stop => {
                self.sink = None;
                self.index = None;
            }
            Command::Next => self.skip(1),
            Command::Prev => self.skip(-1),
            Command::Seek(position_ms) => {
                let paused = self.sink.as_ref().is_some_and(Sink::is_paused);
                self.start_current(position_ms, paused);
            }
            Command::Volume(volume) => {
                self.volume = volume;
                if let Some(sink) = &self.sink {
                    sink.set_volume(volume);
                }
            }
            Command::Snapshot(tx) => {
                // 命令会重置 recv_timeout，不能等到下一次超时才处理曲末。
                self.tick();
                let _ = tx.send(self.snapshot());
            }
        }
    }

    fn tick(&mut self) {
        let finished = self
            .sink
            .as_ref()
            .map(|sink| sink.empty() && !sink.is_paused())
            .unwrap_or(false);
        if finished && self.index.is_some() {
            self.skip(1);
        }
    }

    fn skip(&mut self, delta: i32) {
        let Some(index) = self.index else { return };
        let next = index as i32 + delta;
        if next < 0 {
            self.start_current(0, false);
            return;
        }
        if next as usize >= self.queue.len() {
            self.sink = None;
            self.index = None;
            return;
        }
        self.index = Some(next as usize);
        self.start_current(0, false);
    }

    fn start_current(&mut self, offset_ms: u64, paused: bool) {
        let Some(index) = self.index else { return };
        let Some(track) = self.queue.get(index).cloned() else {
            return;
        };
        self.sink = None;
        match open_track(&track, offset_ms) {
            Ok(source) => match (self.make_sink)() {
                Ok(sink) => {
                    sink.set_volume(self.volume);
                    // 新建的 sink 默认播放，在送入第一个采样之前恢复暂停状态。
                    if paused {
                        sink.pause();
                    }
                    sink.append(source);
                    self.started_at_ms = offset_ms;
                    self.sink = Some(sink);
                }
                Err(err) => eprintln!("[playback] 无法创建播放槽：{err}"),
            },
            Err(err) => {
                eprintln!("[playback] 无法播放 {}：{err}", track.path);
            }
        }
    }

    fn snapshot(&self) -> PlayerSnapshot {
        let track = self.index.and_then(|i| self.queue.get(i));
        let elapsed = self
            .sink
            .as_ref()
            .map(|sink| sink.get_pos().as_millis() as u64)
            .unwrap_or(0);
        PlayerSnapshot {
            track_id: track.map(|t| t.id),
            // 如果在 tick 之后才耗尽，保持轮询，下一帧由 tick 推进队列。
            playing: self.sink.as_ref().is_some_and(|sink| !sink.is_paused()),
            position_ms: self.started_at_ms + elapsed,
            duration_ms: track.map(|t| t.duration_ms).unwrap_or(0),
            volume: self.volume,
            queue: self.queue.iter().map(|t| t.id).collect(),
            queue_index: self.index,
        }
    }
}

fn open_track(track: &Track, offset_ms: u64) -> Result<Box<dyn Source<Item = i16> + Send>> {
    let file = File::open(&track.path)?;
    let mut decoder =
        Decoder::new(BufReader::new(file)).map_err(|e| Error::msg(format!("无法解码：{e}")))?;
    let start = track.start_ms + offset_ms;
    // skip_duration 会从头解码并丢弃样本，长 MP3 跳到后半段会卡住数秒。
    let seeked = start == 0 || decoder.try_seek(Duration::from_millis(start)).is_ok();
    let mut source: Box<dyn Source<Item = i16> + Send> = Box::new(decoder.convert_samples());
    if start > 0 && !seeked {
        source = Box::new(source.skip_duration(Duration::from_millis(start)));
    }
    if let Some(end_ms) = track.end_ms {
        let remain = end_ms.saturating_sub(start);
        source = Box::new(source.take_duration(Duration::from_millis(remain)));
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::Database, scan::scan_file, TrackQuery};

    fn queued() -> AudioState {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let root = db.add_root(".").unwrap();
        let tracks = ["A.wav", "B.wav", "C.wav", "D.wav"]
            .map(|name| scan_file(std::path::Path::new(name)).unwrap());
        db.replace_root_tracks(root.id, &tracks).unwrap();
        let mut state = AudioState::new(|| Ok(Sink::new_idle().0));
        state.queue = db.query_tracks(&TrackQuery::default()).unwrap();
        state.index = Some(1);
        state
    }

    #[test]
    fn file_changes_update_pending_tracks_without_restarting_current_audio() {
        let mut state = queued();
        let (sink, _output) = Sink::new_idle();
        sink.pause();
        state.sink = Some(sink);
        let ids = state.snapshot().queue;
        let dir = tempfile::tempdir().unwrap();
        let moved = dir.path().join("renamed.wav");
        // 单声道静音 WAV，验证真正打开的是新路径。
        let mut wav = b"RIFF\x24\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x01\0\0".to_vec();
        wav.resize(44 + 256, 0);
        std::fs::write(&moved, wav).unwrap();
        state.handle(Command::Relocate(
            ids[3],
            moved.to_string_lossy().into_owned(),
        ));
        state.handle(Command::Remove([ids[0], ids[2]].into_iter().collect()));
        let snapshot = state.snapshot();
        assert_eq!(snapshot.track_id, Some(ids[1]));
        assert_eq!(snapshot.queue_index, Some(0));
        assert_eq!(snapshot.queue, [ids[1], ids[3]]);
        assert!(state.sink.as_ref().unwrap().is_paused());
        state.handle(Command::Resume);
        state.handle(Command::Volume(0.5));
        let (tx, rx) = mpsc::channel();
        state.handle(Command::Snapshot(tx));
        let next = rx.recv().unwrap();
        assert_eq!(next.track_id, Some(ids[3]));
        assert!(next.playing);
    }

    #[test]
    fn volume_at_end_of_queue_does_not_publish_a_stale_paused_song() {
        let mut state = queued();
        state.index = Some(3);
        state.sink = Some(Sink::new_idle().0);
        state.handle(Command::Volume(0.25));
        let (tx, rx) = mpsc::channel();
        state.handle(Command::Snapshot(tx));
        let snapshot = rx.recv().unwrap();
        assert_eq!(snapshot.volume, 0.25);
        assert_eq!(snapshot.track_id, None);
        assert!(!snapshot.playing);
    }

    fn write_long_wav(path: &std::path::Path, seconds: u32) {
        let sample_rate = 44_100u32;
        let samples = sample_rate * seconds;
        let data_size = samples * 2;
        let mut bytes = Vec::with_capacity(44 + data_size as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_size.to_le_bytes());
        bytes.resize(44 + data_size as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    fn long_track(path: &std::path::Path, seconds: u32) -> Track {
        Track {
            id: 1,
            root_id: 1,
            path: path.to_string_lossy().into_owned(),
            file_version: None,
            cue_path: None,
            cue_index: None,
            start_ms: 0,
            end_ms: None,
            title: "long".into(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            track_number: None,
            disc_number: None,
            duration_ms: u64::from(seconds) * 1000,
            year: None,
            genre: String::new(),
            has_cover: false,
            has_lyrics: false,
            file_name: "long.wav".into(),
            folder: path.parent().unwrap().to_string_lossy().into_owned(),
        }
    }

    #[test]
    fn seeking_a_long_track_lands_quickly_on_the_requested_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        write_long_wav(&path, 30);
        let mut state = AudioState::new(|| Ok(Sink::new_idle().0));
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 30)],
            index: 0,
        });
        let started = std::time::Instant::now();
        state.handle(Command::Seek(20_000));
        let elapsed = started.elapsed();
        let snapshot = state.snapshot();
        assert!(
            snapshot.position_ms.abs_diff(20_000) < 250,
            "跳转后位置是 {}ms，不是 20000ms",
            snapshot.position_ms
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "跳转到 20 秒用了 {elapsed:?}，进度拖动会卡住"
        );
    }

    #[test]
    fn seeking_a_long_mp3_lands_quickly_on_the_requested_position() {
        let path = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/seek-30s.mp3"
        ));
        let mut track = long_track(path, 30);
        track.file_name = "seek-30s.mp3".into();
        let mut state = AudioState::new(|| Ok(Sink::new_idle().0));
        state.handle(Command::Play {
            tracks: vec![track],
            index: 0,
        });
        let started = std::time::Instant::now();
        state.handle(Command::Seek(20_000));
        let elapsed = started.elapsed();
        let snapshot = state.snapshot();
        assert!(
            snapshot.position_ms.abs_diff(20_000) < 400,
            "MP3 跳转后位置是 {}ms，不是 20000ms",
            snapshot.position_ms
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "MP3 跳转到 20 秒用了 {elapsed:?}，进度拖动会卡住"
        );
    }
}
