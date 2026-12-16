use super::{Error, Pcm, Result};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

impl Pcm {
    pub(super) fn at_rate(mut self, rate: u32) -> Result<Self> {
        if rate == self.rate {
            return Ok(self);
        }
        let channels = self.channels;
        let count = usize::from(channels);
        let ratio = f64::from(rate) / f64::from(self.rate);
        if !(1.0 / 64.0..=64.).contains(&ratio) || count == 0 {
            return Err(Error::msg("不支持的重采样比例或声道数"));
        }
        let mut sinc = SincFixedIn::<f32>::new(
            ratio,
            1.,
            SincInterpolationParameters {
                sinc_len: 256,
                f_cutoff: 0.95,
                oversampling_factor: 256,
                interpolation: SincInterpolationType::Linear,
                window: WindowFunction::BlackmanHarris2,
            },
            512,
            count,
        )
        .map_err(|e| Error::msg(format!("初始化重采样失败：{e}")))?;
        let mut input = sinc.input_buffer_allocate(true);
        let mut output = sinc.output_buffer_allocate(true);
        // SincFixedIn 首块已扣除滤波延迟。补齐降采样的第一个步长，
        // 只裁掉前置补零对应的帧，不能再跳过 output_delay()。
        let mut padding = (1. / ratio).ceil() as usize - 1;
        let mut delay = ((padding + 1) as f64 * ratio).round() as usize - 1;
        let (mut read, mut emitted) = (0u64, 0u64);
        let (mut cursor, mut end) = (0, 0);
        let mut eof = false;
        let samples = std::iter::from_fn(move || {
            while cursor == end {
                for i in 0..input[0].len() {
                    if padding > 0 {
                        padding -= 1;
                        continue;
                    }
                    for channel in &mut input {
                        channel[i] = if eof {
                            0.
                        } else {
                            self.next().unwrap_or_else(|| {
                                eof = true;
                                0.
                            })
                        };
                    }
                    read += u64::from(!eof);
                }
                // 按累计帧数取整。末块补零冲洗滤波器，只交付原曲时长内的样本。
                let target =
                    (read * u64::from(rate) + u64::from(self.rate) / 2) / u64::from(self.rate);
                if eof && emitted >= target {
                    return None;
                }
                let (_, frames) = sinc.process_into_buffer(&input, &mut output, None).ok()?;
                let skip = delay.min(frames);
                delay -= skip;
                let take = (frames - skip).min((target - emitted) as usize);
                cursor = skip * count;
                end = cursor + take * count;
                emitted += take as u64;
            }
            let value = output[cursor % count][cursor / count];
            cursor += 1;
            Some(value)
        });
        Ok(Pcm {
            samples: Box::new(samples),
            channels,
            rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(rate: u32, frames: usize, hz: f32) -> Pcm {
        let step = std::f32::consts::TAU * hz / rate as f32;
        Pcm {
            samples: Box::new((0..frames).flat_map(move |i| [(i as f32 * step).cos(), 0.])),
            rate,
            channels: 2,
        }
    }

    #[test]
    fn equal_rates_preserve_every_sample() {
        assert!(signal(44100, 1031, 983.)
            .at_rate(44100)
            .unwrap()
            .eq(signal(44100, 1031, 983.)));
    }

    #[test]
    fn impulse_is_aligned_with_first_frame() {
        for (from, to) in [
            (44100, 48000),
            (96000, 48000),
            (48000, 44100),
            (44100, 96000),
        ] {
            let mut source = signal(from, 1024, 0.);
            source.samples = Box::new(std::iter::once(1.).chain(std::iter::repeat_n(0., 2047)));
            let (peak, _) = source
                .at_rate(to)
                .unwrap()
                .step_by(2)
                .enumerate()
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .unwrap();
            assert_eq!(peak, 0, "{from} → {to}");
        }
    }

    #[test]
    fn conversion_preserves_short_tails_and_channels() {
        for frames in [0, 1, 64, 512, 1024, 1031, 44100] {
            let out: Vec<_> = signal(44100, frames, 440.)
                .at_rate(48000)
                .unwrap()
                .collect();
            assert_eq!(out.len(), 2 * ((frames * 48000 + 22050) / 44100));
            assert!(out.iter().skip(1).step_by(2).all(|&x| x == 0.));
            if frames > 0 {
                assert!(out[0].abs() > 0.5);
            }
        }
    }

    #[test]
    fn downsampling_rejects_above_nyquist_instead_of_aliasing() {
        let energy = |hz| {
            signal(96000, 9600, hz)
                .at_rate(48000)
                .unwrap()
                .step_by(2)
                .skip(300)
                .take(4000)
                .map(|x| x * x)
                .sum::<f32>()
                / 4000.
        };
        assert!((energy(1000.) - 0.5).abs() < 0.01);
        assert!(energy(32000.) < 1e-6);
    }
}
