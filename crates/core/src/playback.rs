use crate::error::{Error, Result};
use crate::types::{PlayerSnapshot, Track};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

enum Command {
    Play { tracks: Vec<Track>, index: usize },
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

    fn send(&self, command: Command) -> Result<()> {
        self.tx.send(command).map_err(|e| Error::msg(e.to_string()))
    }
}

fn audio_thread(rx: Receiver<Command>) {
    let Ok((_stream, handle)) = OutputStream::try_default() else {
        eprintln!("[playback] 无法打开音频输出");
        drain_until_closed(rx);
        return;
    };
    let mut state = AudioState::new(handle);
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
    handle: OutputStreamHandle,
    sink: Option<Sink>,
    queue: Vec<Track>,
    index: Option<usize>,
    volume: f32,
    started_at_ms: u64,
}

impl AudioState {
    fn new(handle: OutputStreamHandle) -> Self {
        Self {
            handle,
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
                self.index = Some(index.min(self.queue.len().saturating_sub(1)));
                self.start_current(0, false);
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
            Ok(source) => match Sink::try_new(&self.handle) {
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
            playing: self
                .sink
                .as_ref()
                .map(|sink| !sink.is_paused() && !sink.empty())
                .unwrap_or(false),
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
    let decoder =
        Decoder::new(BufReader::new(file)).map_err(|e| Error::msg(format!("无法解码：{e}")))?;
    let start = track.start_ms + offset_ms;
    let mut source: Box<dyn Source<Item = i16> + Send> = Box::new(decoder.convert_samples());
    if start > 0 {
        source = Box::new(source.skip_duration(Duration::from_millis(start)));
    }
    if let Some(end_ms) = track.end_ms {
        let remain = end_ms.saturating_sub(start);
        source = Box::new(source.take_duration(Duration::from_millis(remain)));
    }
    Ok(source)
}
