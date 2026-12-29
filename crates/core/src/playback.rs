use crate::effects::{Effects, Processor};
use crate::error::{Error, Result};
use crate::types::{AudioInfo, AudioSettings, PlayerSnapshot, Repeat, Track};
use rodio::{Decoder, Sink, Source};
use std::collections::HashSet;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

mod output;
mod resample;
pub use output::output_devices;

pub(crate) enum Command {
    Play {
        tracks: Vec<Track>,
        index: usize,
    },
    // 重新打开时载入上次的队列，停在保存的那一首和进度上，不自动出声。
    Cue {
        tracks: Vec<Track>,
        index: usize,
        offset_ms: u64,
    },
    Relocate(i64, String),
    Remove(HashSet<i64>),
    Toggle,
    Pause,
    Resume,
    Stop,
    Next,
    Prev,
    Repeat(Repeat),
    Seek(u64),
    Volume(f32),
    Audio(AudioSettings, Sender<Result<()>>),
    Snapshot(Sender<PlayerSnapshot>),
}

#[derive(Clone)]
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

    pub(crate) fn cue(&self, tracks: Vec<Track>, index: usize, offset_ms: u64) -> Result<()> {
        self.send(Command::Cue {
            tracks,
            index,
            offset_ms,
        })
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
    pub(crate) fn set_repeat(&self, repeat: Repeat) -> Result<()> {
        self.send(Command::Repeat(repeat))
    }
    pub fn seek(&self, position_ms: u64) -> Result<()> {
        self.send(Command::Seek(position_ms))
    }
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        self.send(Command::Volume(volume.clamp(0.0, 1.0)))
    }

    pub(crate) fn apply_audio(&self, settings: AudioSettings) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::Audio(settings, tx))?;
        // 只有音频线程确认切换结果后才能保存；超时返回可能与迟到的成功切换冲突。
        rx.recv().map_err(|e| Error::msg(e.to_string()))?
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
    let mut state = AudioState::new(output::connector());
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(command) => state.handle(command),
            Err(mpsc::RecvTimeoutError::Timeout) => state.tick(),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

type Connector = dyn FnMut(&AudioSettings, &mut AudioInfo) -> Result<output::Connection>;
type Controls = Arc<Mutex<Option<(Effects, f32)>>>;

struct AudioState {
    connect: Box<Connector>,
    settings: AudioSettings,
    info: Option<(i64, AudioInfo)>,
    controls: Controls,
    output_failed: Arc<AtomicBool>,
    sink: Option<Sink>,
    queue: Vec<Track>,
    index: Option<usize>,
    volume: f32,
    repeat: Repeat,
    history: Vec<usize>,
    // 随机播放这一轮还没放的曲目，从末尾取。
    upcoming: Vec<usize>,
    rng: u64,
    started_at_ms: u64,
}

impl AudioState {
    fn new(
        connect: impl FnMut(&AudioSettings, &mut AudioInfo) -> Result<output::Connection> + 'static,
    ) -> Self {
        Self {
            connect: Box::new(connect),
            settings: AudioSettings::default(),
            info: None,
            controls: Controls::default(),
            output_failed: Arc::default(),
            sink: None,
            queue: Vec::new(),
            index: None,
            volume: 0.85,
            repeat: Repeat::Off,
            history: Vec::new(),
            upcoming: Vec::new(),
            rng: std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
                | 1,
            started_at_ms: 0,
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Play { tracks, index } => {
                self.queue = tracks;
                self.info = None;
                self.history.clear();
                self.upcoming.clear();
                self.index = self.queue.len().checked_sub(1).map(|last| index.min(last));
                self.sink = None;
                self.start_current(0, false);
            }
            Command::Cue {
                tracks,
                index,
                offset_ms,
            } => {
                self.queue = tracks;
                self.info = None;
                self.history.clear();
                self.upcoming.clear();
                self.index = self.queue.len().checked_sub(1).map(|last| index.min(last));
                self.sink = None;
                self.start_current(offset_ms, true);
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
                self.history.clear();
                self.upcoming.clear();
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
                } else {
                    self.start_current(self.started_at_ms, false);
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
            Command::Repeat(repeat) => {
                // 保存任何设置都会重发播放顺序，没变时不能打乱这一轮。
                if self.repeat != repeat {
                    self.upcoming.clear();
                }
                self.repeat = repeat;
            }
            Command::Seek(position_ms) => {
                let paused = self.sink.as_ref().is_some_and(Sink::is_paused);
                self.start_current(position_ms, paused);
            }
            Command::Volume(volume) => {
                self.volume = volume;
                *self.controls.lock().unwrap() = Some((self.settings.effects, volume));
            }
            Command::Audio(settings, reply) => {
                let _ = reply.send(self.apply_audio(settings));
            }
            Command::Snapshot(tx) => {
                // 命令会重置 recv_timeout，不能等到下一次超时才处理曲末。
                self.tick();
                let _ = tx.send(self.snapshot());
            }
        }
    }

    fn apply_audio(&mut self, settings: AudioSettings) -> Result<()> {
        self.tick();
        let previous = std::mem::replace(&mut self.settings, settings);
        let reopen = self.settings.device != previous.device || self.settings.rate != previous.rate;
        if let Some(track) = self
            .index
            .filter(|_| reopen)
            .and_then(|i| self.queue.get(i))
            .cloned()
        {
            let paused = self.sink.as_ref().is_some_and(Sink::is_paused);
            self.started_at_ms = self.position_ms();
            self.sink = None;
            if let Err(err) = self.connect_track(&track, paused) {
                self.settings = previous;
                // 独占式后端必须先释放原流，失败时从同一位置重建。
                return match self.connect_track(&track, paused) {
                    Ok(()) => Err(Error::msg(format!("切换输出失败，已恢复原输出：{err}"))),
                    Err(recovery) => Err(Error::msg(format!(
                        "切换输出失败：{err}；原输出也不可用：{recovery}"
                    ))),
                };
            }
        } else {
            *self.controls.lock().unwrap() = Some((self.settings.effects, self.volume));
        }
        Ok(())
    }

    fn tick(&mut self) {
        let finished = self
            .sink
            .as_ref()
            .map(|sink| sink.empty() && !sink.is_paused())
            .unwrap_or(false);
        if finished && self.index.is_some() {
            self.finish();
        } else if self.output_failed.load(Ordering::Acquire) {
            if let Some(sink) = &self.sink {
                self.start_current(self.position_ms(), sink.is_paused());
            }
        }
    }

    // 单曲循环在曲末重播。随机播放改去另一首。手动切歌仍离开当前曲目。
    fn finish(&mut self) {
        if self.repeat == Repeat::One {
            self.start_current(0, false);
        } else {
            self.skip(1);
        }
    }

    fn skip(&mut self, delta: i32) {
        let Some(index) = self.index else { return };
        let len = self.queue.len();
        if len == 0 {
            return;
        }
        if self.repeat == Repeat::Shuffle {
            if delta < 0 {
                if let Some(previous) = self.history.pop().filter(|previous| *previous < len) {
                    // 再按下一首时回到刚离开的这首。
                    self.upcoming.push(index);
                    self.index = Some(previous);
                }
                self.start_current(0, false);
                return;
            }
            if len > 1 {
                self.history.push(index);
                if self.history.len() > 64 {
                    self.history.remove(0);
                }
            }
            self.index = Some(self.next_shuffled(index, len));
            self.start_current(0, false);
            return;
        }
        let next = index as i32 + delta;
        if self.repeat == Repeat::All {
            self.index = Some(next.rem_euclid(len as i32) as usize);
            self.start_current(0, false);
            return;
        }
        if next < 0 {
            self.start_current(0, false);
            return;
        }
        if next as usize >= len {
            self.sink = None;
            self.index = None;
            return;
        }
        self.index = Some(next as usize);
        self.start_current(0, false);
    }

    // 每一轮把其余曲目洗牌后依次放完，再洗下一轮，一轮内不重复。
    fn next_shuffled(&mut self, current: usize, len: usize) -> usize {
        if self.upcoming.is_empty() {
            self.upcoming.extend((0..len).filter(|&i| i != current));
            for last in (1..self.upcoming.len()).rev() {
                self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
                // 这种发生器的低位周期很短，只用高位。
                let pick = (self.rng >> 33) as usize % (last + 1);
                self.upcoming.swap(last, pick);
            }
        }
        self.upcoming.pop().unwrap_or(current)
    }

    fn start_current(&mut self, offset_ms: u64, paused: bool) {
        let Some(index) = self.index else { return };
        let Some(track) = self.queue.get(index).cloned() else {
            return;
        };
        self.sink = None;
        self.started_at_ms = offset_ms;
        if let Err(err) = self.connect_track(&track, paused) {
            eprintln!("[playback] 无法播放 {}：{err}", track.path);
        }
    }

    fn connect_track(&mut self, track: &Track, paused: bool) -> Result<()> {
        let source = open_track(track, self.started_at_ms)?;
        let mut info = self
            .info
            .take()
            .filter(|(id, _)| *id == track.id)
            .map_or_else(|| output::source_info(&track.path), |(_, info)| info);
        info.source_rate = source.rate;
        info.source_channels = source.channels;
        let (mixer, failed) = (self.connect)(&self.settings, &mut info)?;
        self.output_failed = failed;
        let source = source.at_rate(info.output_rate)?;
        self.controls = Controls::default();
        let source = source.processed(self.settings.effects, self.volume, self.controls.clone());
        let (sink, queue) = Sink::new();
        // 新建的 sink 默认播放，在送入第一个采样之前恢复暂停状态。
        if paused {
            sink.pause();
        }
        sink.append(source);
        // Rodio 空队列初始报告 48 kHz 单声道。每个 Sink 只服务一首歌，
        // 从首帧就告知混音器真实格式，避免把开头按静音占位源的格式转换。
        mixer.add(Pcm {
            samples: Box::new(queue),
            rate: info.output_rate,
            channels: info.source_channels,
        });
        self.info = Some((track.id, info));
        self.sink = Some(sink);
        Ok(())
    }

    fn position_ms(&self) -> u64 {
        self.started_at_ms
            + self
                .sink
                .as_ref()
                .map(|sink| sink.get_pos().as_millis() as u64)
                .unwrap_or(0)
    }

    fn snapshot(&self) -> PlayerSnapshot {
        let track = self.index.and_then(|i| self.queue.get(i));
        PlayerSnapshot {
            track_id: track.map(|t| t.id),
            // 如果在 tick 之后才耗尽，保持轮询，下一帧由 tick 推进队列。
            playing: self.sink.as_ref().is_some_and(|sink| !sink.is_paused()),
            position_ms: self.position_ms(),
            duration_ms: track.map(|t| t.duration_ms).unwrap_or(0),
            volume: self.volume,
            queue: self.queue.iter().map(|t| t.id).collect(),
            queue_index: self.index,
            audio: self
                .sink
                .as_ref()
                .and(self.info.as_ref())
                .map(|(_, info)| info.clone()),
        }
    }
}

struct Pcm {
    samples: Box<dyn Iterator<Item = f32> + Send>,
    rate: u32,
    channels: u16,
}

impl Pcm {
    fn processed(mut self, effects: Effects, volume: f32, controls: Controls) -> Self {
        let (rate, channels) = (self.rate, self.channels);
        let mut processor = Processor::new(rate, channels, effects, volume);
        let mut frame = vec![0.; usize::from(channels)];
        let mut channel = frame.len();
        let mut remaining = 0;
        let samples = std::iter::from_fn(move || {
            if channel == frame.len() {
                // 滑动时只取最新值；音频回调不等待命令线程释放锁。
                if remaining == 0 {
                    if let Some((fx, volume)) = controls.try_lock().ok().and_then(|mut c| c.take())
                    {
                        processor.update(fx, volume);
                    }
                    remaining = 128;
                }
                remaining -= 1;
                for sample in &mut frame {
                    *sample = self.next()?;
                }
                processor.process(&mut frame);
                channel = 0;
            }
            let value = frame[channel];
            channel += 1;
            Some(value)
        });
        Self {
            samples: Box::new(samples),
            rate,
            channels,
        }
    }
}

impl Iterator for Pcm {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        self.samples.next()
    }
}

impl Source for Pcm {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn open_track(track: &Track, offset_ms: u64) -> Result<Pcm> {
    let decode = || {
        Decoder::try_from(File::open(&track.path)?)
            .map_err(|e| Error::msg(format!("无法解码：{e}")))
    };
    let mut decoder = decode()?;
    let rate = decoder.sample_rate();
    let channels = decoder.channels();
    let start = track.start_ms.saturating_add(offset_ms);
    let samples = |ms: u64| {
        let frames = ms.saturating_mul(u64::from(rate)) / 1000;
        usize::try_from(frames.saturating_mul(u64::from(channels))).unwrap_or(usize::MAX)
    };
    // skip_duration 会从头解码并丢弃样本，长 MP3 跳到后半段会卡住数秒。
    let skip = if start > 0 && decoder.try_seek(Duration::from_millis(start)).is_err() {
        decoder = decode()?;
        samples(start)
    } else {
        0
    };
    // 按整帧裁切，避免逐样本取整的时间误差累积到下一条 CUE 分轨。
    let limit = track.end_ms.map_or(usize::MAX, |end| {
        samples(end).saturating_sub(samples(start))
    });
    Ok(Pcm {
        samples: Box::new(decoder.skip(skip).take(limit)),
        rate,
        channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::Database, scan::scan_file, TrackQuery};

    fn idle(settings: &AudioSettings, info: &mut AudioInfo) -> Result<output::Connection> {
        info.output_rate = settings.rate.unwrap_or(info.source_rate);
        Ok((rodio::mixer::mixer(2, info.output_rate).0, Arc::default()))
    }

    #[test]
    fn mixer_preserves_stereo_from_the_first_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stereo.wav");
        let mut wav = b"RIFF\x24\x10\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x44\xac\0\0\x10\xb1\x02\0\x04\0\x10\0data\0\x10\0\0".to_vec();
        wav.extend([0, 64, 0, 192].repeat(1024));
        std::fs::write(&path, wav).unwrap();
        let (mixer, mut out) = rodio::mixer::mixer(2, 44100);
        let mut state = AudioState::new(move |_, info| {
            info.output_rate = 44100;
            Ok((mixer.clone(), Arc::default()))
        });
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 1)],
            index: 0,
        });
        for _ in 0..1024 {
            assert_eq!(out.next(), Some(0.425));
            assert_eq!(out.next(), Some(-0.425));
        }
    }

    #[test]
    #[ignore = "需要可用的系统音频设备；只输出静音 WAV"]
    fn silent_device_playback_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.wav");
        write_long_wav(&path, 2);
        let mut state = AudioState::new(output::connector());
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 2)],
            index: 0,
        });
        let first = state.snapshot().audio.unwrap();
        eprintln!("自动输出：{first:?}");
        state.handle(Command::Pause);
        // 模拟设备错误回调，验证同规格请求也不会复用失效的真实流。
        let disconnected = state.output_failed.clone();
        disconnected.store(true, Ordering::Release);
        state.tick();
        assert!(!Arc::ptr_eq(&disconnected, &state.output_failed));
        assert!(!state.snapshot().playing);
        assert_eq!(
            state.snapshot().audio.unwrap().output_rate,
            first.output_rate
        );
        state
            .apply_audio(AudioSettings {
                device: Some("QuXia missing device for test".into()),
                rate: Some(48000),
                effects: Effects {
                    enabled: true,
                    ..Default::default()
                },
            })
            .unwrap();
        let fixed = state.snapshot().audio.unwrap();
        eprintln!("设备回退：{fixed:?}");
        assert!(fixed.fallback);
        assert!(!state.snapshot().playing);
        state.handle(Command::Resume);
        let start = std::time::Instant::now();
        while !state.sink.as_ref().unwrap().empty() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::park_timeout(Duration::from_millis(25));
        }
        assert!(start.elapsed() > Duration::from_secs(1));
        state.tick();
        assert!(state.snapshot().track_id.is_none());
    }

    #[test]
    fn audio_settings_upgrade_and_roundtrip() {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let mut settings = db.settings().unwrap();
        assert!(!settings.audio.effects.enabled);
        let old: Effects = serde_json::from_str(r#"{"enabled":true,"preset":"Vocal"}"#).unwrap();
        assert!(old.enabled && !old.stereo_widen && !old.bass_focus && !old.bass_boost);
        settings.audio.rate = Some(48000);
        settings.audio.device = Some("USB 音箱".into());
        settings.audio.effects.enabled = true;
        settings.audio.effects.stereo_widen = true;
        settings.audio.effects.bass_focus = true;
        settings.audio.effects.bass_boost = true;
        settings.audio.effects.bands[2] = -4.;
        db.save_settings(&settings).unwrap();
        assert_eq!(db.settings().unwrap().audio, settings.audio);
        assert_eq!(db.settings().unwrap().repeat, Repeat::Off);
        settings.repeat = Repeat::One;
        db.save_settings(&settings).unwrap();
        assert_eq!(db.settings().unwrap().repeat, Repeat::One);
        settings.repeat = Repeat::Shuffle;
        db.save_settings(&settings).unwrap();
        assert_eq!(db.settings().unwrap().repeat, Repeat::Shuffle);
    }

    #[test]
    fn interrupted_settings_write_does_not_persist_the_new_device() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let db = Database::open(&path).unwrap();
        let mut settings = db.settings().unwrap();
        db.save_settings(&settings).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER fail_write BEFORE UPDATE ON settings WHEN NEW.key = 'lyrics_width'
             BEGIN SELECT RAISE(ABORT, 'write failed'); END;",
            )
            .unwrap();
        settings.audio.device = Some("USB".into());
        assert!(db.save_settings(&settings).is_err());
        assert_eq!(db.settings().unwrap().audio.device, None);
    }

    #[test]
    fn device_errors_only_reopen_the_affected_stream() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reconnect.wav");
        write_long_wav(&path, 1);
        let mut state = AudioState::new(idle);
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 1)],
            index: 0,
        });
        state.handle(Command::Seek(400));
        let previous = state.output_failed.clone();
        previous.store(true, Ordering::Release);
        state.tick();
        let current = state.output_failed.clone();
        assert!(!Arc::ptr_eq(&current, &previous));
        assert_eq!(state.snapshot().position_ms, 400);
        assert!(state.snapshot().playing);
        previous.store(true, Ordering::Release);
        state.tick();
        assert!(Arc::ptr_eq(&current, &state.output_failed));
    }

    #[test]
    fn failed_device_change_restores_output_position_and_pause_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("switch.wav");
        write_long_wav(&path, 1);
        for paused in [false, true] {
            let mut state = AudioState::new(|settings, info| {
                if settings.device.is_some() {
                    return Err(Error::msg("设备已断开"));
                }
                idle(settings, info)
            });
            state.handle(Command::Play {
                tracks: vec![long_track(&path, 1)],
                index: 0,
            });
            state.handle(Command::Seek(325));
            if paused {
                state.handle(Command::Pause);
            }
            let requested = AudioSettings {
                device: Some("USB".into()),
                ..Default::default()
            };
            let (tx, rx) = mpsc::channel();
            state.handle(Command::Audio(requested, tx));
            assert!(rx.recv().unwrap().is_err());
            assert_eq!(state.settings.device, None);
            let snapshot = state.snapshot();
            assert_eq!(snapshot.position_ms, 325);
            assert_eq!(snapshot.playing, !paused);
            assert_eq!(snapshot.audio.unwrap().output_rate, 44100);
        }
    }

    #[test]
    fn ongoing_audio_updates_do_not_stall_at_track_end() {
        let mut state = queued();
        state.index = Some(3);
        state.sink = Some(Sink::new().0);
        state.apply_audio(AudioSettings::default()).unwrap();
        assert_eq!(state.snapshot().track_id, None);
    }

    #[test]
    fn play_retries_after_output_is_available_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.wav");
        write_long_wav(&path, 1);
        let mut first = true;
        let mut state = AudioState::new(move |settings, info| {
            if std::mem::take(&mut first) {
                return Err(Error::msg("设备暂时不可用"));
            }
            idle(settings, info)
        });
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 1)],
            index: 0,
        });
        assert!(!state.snapshot().playing);
        state.handle(Command::Toggle);
        assert!(state.snapshot().playing);
    }

    #[test]
    fn metadata_uses_the_stream_instead_of_the_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wrong.mp3");
        write_long_wav(&path, 1);
        assert_eq!(output::source_info(path.to_str().unwrap()).format, "WAV");
    }

    #[test]
    fn snapshot_reports_source_separately_from_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.wav");
        write_long_wav(&path, 1);
        let mut state = queued();
        state.handle(Command::Play {
            tracks: vec![long_track(&path, 1)],
            index: 0,
        });
        let info = state.snapshot().audio.unwrap();
        assert_eq!(info.source_rate, 44100);
        assert_eq!(info.bit_depth, Some(16));
        assert_eq!(info.output_rate, 44100);
        state.handle(Command::Pause);
        state.handle(Command::Seek(250));
        let mut settings = AudioSettings {
            rate: Some(48000),
            ..Default::default()
        };
        state.apply_audio(settings.clone()).unwrap();
        let snapshot = state.snapshot();
        assert!(!snapshot.playing);
        assert_eq!(snapshot.position_ms, 250);
        assert_eq!(snapshot.audio.unwrap().output_rate, 48000);
        let controls = state.controls.clone();
        settings.effects.enabled = true;
        state.apply_audio(settings).unwrap();
        assert!(Arc::ptr_eq(&controls, &state.controls));
        assert!(controls.lock().unwrap().unwrap().0.enabled);
        state.handle(Command::Stop);
        assert!(state.snapshot().audio.is_none());
    }

    #[test]
    fn decode_preserves_samples_below_one_16_bit_step() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("precision.wav");
        let mut wav = b"RIFF\x24\x03\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\xcc\x04\x02\0\x03\0\x18\0data\0\x03\0\0".to_vec();
        wav.extend([1, 0, 0].repeat(256));
        std::fs::write(&path, wav).unwrap();
        let mut source = open_track(&long_track(&path, 1), 0).unwrap();
        assert_eq!(f64::from(source.next().unwrap()), 1.0 / 8388608.0);
    }

    #[test]
    fn cue_seek_limits_audio_to_the_remaining_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cue.wav");
        write_long_wav(&path, 1);
        let mut track = long_track(&path, 1);
        track.start_ms = 200;
        track.end_ms = Some(500);
        assert_eq!(open_track(&track, 200).unwrap().count(), 4410);
        assert_eq!(open_track(&track, 300).unwrap().count(), 0);
    }

    fn queued() -> AudioState {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let root = db.add_root(".").unwrap();
        let tracks = ["A.wav", "B.wav", "C.wav", "D.wav"]
            .map(|name| scan_file(std::path::Path::new(name)).unwrap());
        db.replace_root_tracks(root.id, &tracks).unwrap();
        let mut state = AudioState::new(idle);
        state.queue = db.query_tracks(&TrackQuery::default()).unwrap();
        state.index = Some(1);
        state
    }

    #[test]
    fn file_changes_update_pending_tracks_without_restarting_current_audio() {
        let mut state = queued();
        let (sink, _output) = Sink::new();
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
        state.sink = Some(Sink::new().0);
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
            stars: 0,
        }
    }

    #[test]
    fn repeat_wraps_the_queue_or_restarts_the_current_song() {
        let mut state = queued();
        state.index = Some(3);
        state.handle(Command::Repeat(Repeat::All));
        state.handle(Command::Next);
        assert_eq!(state.index, Some(0));
        state.handle(Command::Prev);
        assert_eq!(state.index, Some(3));
        state.sink = Some(Sink::new().0);
        state.tick();
        assert_eq!(state.index, Some(0));

        state.handle(Command::Repeat(Repeat::One));
        state.index = Some(1);
        state.sink = Some(Sink::new().0);
        state.tick();
        assert_eq!(state.index, Some(1));

        state.handle(Command::Repeat(Repeat::Off));
        state.index = Some(3);
        state.sink = Some(Sink::new().0);
        state.tick();
        assert_eq!(state.index, None);

        state.handle(Command::Repeat(Repeat::Shuffle));
        state.index = Some(0);
        state.sink = None;
        let before = state.index;
        state.handle(Command::Next);
        assert_ne!(state.index, before);
        assert!(state.index.is_some_and(|index| index < 4));
        state.handle(Command::Prev);
        assert_eq!(state.index, before);
        let mut seen = HashSet::new();
        for _ in 0..12 {
            state.handle(Command::Next);
            seen.insert(state.index);
        }
        assert!(seen.len() > 1, "随机播放一直停在同一首");
        state.queue.truncate(1);
        state.index = Some(0);
        state.history.clear();
        state.upcoming.clear();
        state.handle(Command::Next);
        assert_eq!(state.index, Some(0));
    }

    #[test]
    fn shuffle_plays_every_other_song_once_before_repeating() {
        let mut state = queued();
        state.handle(Command::Repeat(Repeat::Shuffle));
        let mut orders = HashSet::new();
        for _ in 0..30 {
            let start = state.index.unwrap();
            let round: Vec<_> = (0..3)
                .map(|_| {
                    state.handle(Command::Next);
                    state.index.unwrap()
                })
                .collect();
            let mut all = round.clone();
            all.push(start);
            all.sort_unstable();
            assert_eq!(all, [0, 1, 2, 3], "从 {start} 开始的一轮是 {round:?}");
            orders.insert((start, round));
        }
        assert!(orders.len() > 4, "每一轮的顺序都一样");
    }

    #[test]
    fn shuffle_returns_to_the_song_left_by_previous() {
        let mut state = queued();
        state.handle(Command::Repeat(Repeat::Shuffle));
        for _ in 0..10 {
            state.handle(Command::Next);
            let left = state.index;
            state.handle(Command::Prev);
            state.handle(Command::Next);
            assert_eq!(state.index, left);
        }
    }

    #[test]
    fn cue_opens_paused_at_the_saved_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        write_long_wav(&path, 30);
        let mut state = AudioState::new(idle);
        state.handle(Command::Cue {
            tracks: vec![long_track(&path, 30)],
            index: 0,
            offset_ms: 12_500,
        });
        let snapshot = state.snapshot();
        assert_eq!(snapshot.track_id, Some(1));
        assert!(!snapshot.playing);
        assert!(
            snapshot.position_ms.abs_diff(12_500) < 250,
            "恢复后的进度是 {}ms",
            snapshot.position_ms
        );
        state.handle(Command::Toggle);
        let continued = state.snapshot();
        assert!(continued.playing);
        assert!(
            continued.position_ms.abs_diff(12_500) < 500,
            "继续播放从 {}ms 开始",
            continued.position_ms
        );
    }

    #[test]
    fn seeking_a_long_track_lands_quickly_on_the_requested_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        write_long_wav(&path, 30);
        let mut state = AudioState::new(idle);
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
        let mut state = AudioState::new(idle);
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
