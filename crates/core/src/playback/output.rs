use super::{AudioInfo, AudioSettings, Error, Result};
use lofty::{
    config::ParseOptions,
    file::{AudioFile, FileType, TaggedFileExt},
    mp4::{Mp4Codec, Mp4File},
    probe::Probe,
};
use rodio::{
    cpal::{self, traits::HostTrait},
    mixer::Mixer,
    Device, DeviceTrait, OutputStream, OutputStreamBuilder,
};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub fn output_devices() -> Result<Vec<String>> {
    let devices = cpal::default_host()
        .output_devices()
        .map_err(|e| Error::msg(e.to_string()))?;
    let mut names: Vec<_> = devices.filter_map(|device| device.name().ok()).collect();
    names.sort();
    names.dedup();
    Ok(names)
}

pub(super) fn source_info(path: &str) -> AudioInfo {
    let mut info = AudioInfo {
        format: Path::new(path)
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_uppercase(),
        ..AudioInfo::default()
    };
    // 标签解析失败不应阻止解码；跳转时复用已有信息，避免重复读封面。
    let options = ParseOptions::new().read_tags(false).read_cover_art(false);
    let Ok(probe) = Probe::open(path).and_then(|p| Ok(p.guess_file_type()?)) else {
        return info;
    };
    if probe.file_type() == Some(FileType::Mp4) {
        // 同一个 M4A 容器可能是 AAC，也可能是 ALAC。
        if let Ok(file) = Mp4File::read_from(&mut probe.into_inner(), options) {
            let props = file.properties();
            if !matches!(props.codec(), Mp4Codec::Unknown) {
                info.format = format!("{:?}", props.codec());
            }
            info.bit_depth = props.bit_depth();
            info.bitrate = Some(props.audio_bitrate()).filter(|&b| b > 0);
        }
    } else if let Ok(file) = probe.options(options).read() {
        info.format = match file.file_type() {
            FileType::Mpeg => "MP3".into(),
            kind => format!("{kind:?}").to_ascii_uppercase(),
        };
        info.bit_depth = file.properties().bit_depth();
        info.bitrate = file.properties().audio_bitrate().filter(|&b| b > 0);
    }
    info
}

struct Output {
    requested_device: Option<String>,
    requested_rate: u32,
    name: String,
    stream: OutputStream,
    failed: Arc<AtomicBool>,
}

pub(super) type Connection = (Mixer, Arc<AtomicBool>);

fn open(device: Device, rate: u32, settings: &AudioSettings) -> Result<Output> {
    let name = device.name().unwrap_or_else(|_| "默认设备".into());
    // 每条流单独持有失效标记，旧流的迟到回调不能中断新设备。
    let failed = Arc::new(AtomicBool::new(false));
    let flag = failed.clone();
    let report = move |_: cpal::StreamError| flag.store(true, Ordering::Release);
    let builder =
        OutputStreamBuilder::from_device(device.clone()).map_err(|e| Error::msg(e.to_string()))?;
    let mut stream = builder
        .with_sample_rate(rate)
        .with_error_callback(report.clone())
        .open_stream()
        .or_else(|_| {
            OutputStreamBuilder::from_device(device)?
                .with_error_callback(report)
                .open_stream_or_fallback()
        })
        .map_err(|e| Error::msg(e.to_string()))?;
    stream.log_on_drop(false);
    Ok(Output {
        requested_device: settings.device.clone(),
        requested_rate: rate,
        name,
        stream,
        failed,
    })
}

// 流出错后即使目标设备和采样率不变也必须重开。
pub(super) fn connector() -> impl FnMut(&AudioSettings, &mut AudioInfo) -> Result<Connection> {
    let mut active: Option<Output> = None;
    move |settings, info| {
        let rate = settings.rate.unwrap_or(info.source_rate);
        if active.as_ref().is_none_or(|out| {
            out.failed.load(Ordering::Acquire)
                || out.requested_device != settings.device
                || out.requested_rate != rate
        }) {
            // 部分 ALSA 设备不允许同时打开两次。
            drop(active.take());
            let host = cpal::default_host();
            let selected = settings.device.as_deref().and_then(|name| {
                host.output_devices()
                    .ok()?
                    .find(|d| d.name().ok().as_deref() == Some(name))
            });
            active = Some(match selected.and_then(|d| open(d, rate, settings).ok()) {
                Some(output) => output,
                None => open(
                    host.default_output_device()
                        .ok_or_else(|| Error::msg("没有默认输出设备"))?,
                    rate,
                    settings,
                )?,
            });
        }
        let output = active.as_ref().unwrap();
        let config = output.stream.config();
        info.device.clone_from(&output.name);
        info.output_rate = config.sample_rate();
        info.output_channels = config.channel_count();
        info.output_format = config.sample_format().to_string().to_ascii_uppercase();
        info.fallback =
            rate != info.output_rate || settings.device.as_ref().is_some_and(|d| *d != output.name);
        Ok((output.stream.mixer().clone(), output.failed.clone()))
    }
}
