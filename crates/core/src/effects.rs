use serde::{Deserialize, Serialize};

pub const FREQUENCIES: [f32; 10] = [
    32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Signature,
    Vocal,
    Bass,
    Clear,
    Warm,
    Custom,
}

impl Preset {
    pub const ALL: [Self; 6] = [
        Self::Signature,
        Self::Vocal,
        Self::Bass,
        Self::Clear,
        Self::Warm,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Signature => "臻选",
            Self::Vocal => "人声",
            Self::Bass => "重低音",
            Self::Clear => "通透",
            Self::Warm => "温暖",
            Self::Custom => "自定义",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub enabled: bool,
    pub preset: Preset,
    pub bands: [f32; 10],
    pub preamp: f32,
    pub loudness: f32,
    pub match_level: bool,
    pub stereo_widen: bool,
    pub bass_focus: bool,
    pub bass_boost: bool,
}

impl Effects {
    pub fn curve(&self) -> ([f32; 10], f32) {
        match self.preset {
            Preset::Signature => ([2., 3., 1.5, -1., -0.5, 0., 1., 1.5, 1., 1.], -4.),
            Preset::Vocal => ([-2., -1., -1., 0., 1., 2., 3., 1.5, 0., -1.], -4.),
            Preset::Bass => ([4., 5., 3., 1., 0., 0., 0., 0.5, 1., 0.], -7.),
            Preset::Clear => ([0., 0., -0.5, -1., -1., 0., 1., 2., 2.5, 2.], -4.),
            Preset::Warm => ([1., 2., 2.5, 1.5, 1., 0., -0.5, -1., -1., -1.5], -4.),
            Preset::Custom => (self.bands, self.preamp),
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.bands = self.bands.map(|x| finite(x).clamp(-12., 12.));
        self.preamp = finite(self.preamp).clamp(-12., 6.);
        self.loudness = finite(self.loudness).clamp(0., 1.);
        self
    }
}

fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.
    }
}

// RBJ 峰值滤波器可写成 1 + k(1-z⁻²)/(1+a1·z⁻¹+a2·z⁻²)。
// 直接型 II 的低频延迟量远大于输入，使用双精度避免相减丢失细节。
#[derive(Clone, Copy, Default)]
struct Band {
    a1: f64,
    a2: f64,
    k: f64,
}

impl Band {
    fn new(rate: f64, hz: f32, db: f32) -> Self {
        if f64::from(hz) >= rate * 0.5 {
            return Self::default();
        }
        let (sin, cos) = (std::f64::consts::TAU * f64::from(hz) / rate).sin_cos();
        let a = 10f64.powf(f64::from(db) / 40.);
        let alpha = sin / (2. * std::f64::consts::SQRT_2); // 约一倍频程
        let norm = 1. / (1. + alpha / a);
        Self {
            a1: -2. * cos * norm,
            a2: (1. - alpha / a) * norm,
            k: alpha * (a - 1. / a) * norm,
        }
    }
}

#[derive(Clone, Copy)]
struct Params {
    bands: [Band; 10],
    preamp: f64,
    wet: f64,
    volume: f64,
    widen: f64,
    focus: f64,
}

impl Params {
    fn new(rate: f64, effects: Effects, volume: f32) -> Self {
        let volume = finite(volume).clamp(0., 1.);
        let effects = effects.sanitized();
        let (db, preamp) = effects.curve();
        // 只依据应用音量估计补偿量，满音量时不改变预设曲线。
        let amount = (1. - volume) * effects.loudness;
        let contour = [5., 4., 2., 1., 0., 0., 0., 0.5, 1., 1.5];
        // 只抬 40–90 Hz 的下潜和力度，压一点 250 Hz 的闷轰；预留余量少触发限幅。
        let (bass, headroom) = if effects.bass_boost {
            ([3., 4.5, 1., -1.5, 0., 0., 0., 0., 0., 0.], -6.)
        } else {
            ([0.; 10], 0.)
        };
        Self {
            bands: std::array::from_fn(|i| {
                Band::new(rate, FREQUENCIES[i], db[i] + amount * contour[i] + bass[i])
            }),
            preamp: 10f64.powf(f64::from(preamp + headroom) / 20.),
            wet: if effects.enabled { 1. } else { 0. },
            volume: volume.into(),
            widen: if effects.stereo_widen { 0.2 } else { 0. },
            focus: if effects.bass_focus { 0.5 } else { 0. },
        }
    }

    fn approach(&mut self, target: &Self, fraction: f64) {
        self.wet += (target.wet - self.wet) * fraction;
        self.volume += (target.volume - self.volume) * fraction;
        self.preamp += (target.preamp - self.preamp) * fraction;
        self.widen += (target.widen - self.widen) * fraction;
        self.focus += (target.focus - self.focus) * fraction;
        for (b, t) in self.bands.iter_mut().zip(&target.bands) {
            b.a1 += (t.a1 - b.a1) * fraction;
            b.a2 += (t.a2 - b.a2) * fraction;
            b.k += (t.k - b.k) * fraction;
        }
    }
}

pub(crate) struct Processor {
    rate: f64,
    current: Params,
    target: Params,
    remaining: u32,
    delays: Vec<[[f64; 2]; 10]>,
    side_filter: f64,
    side_state: f64,
    match_level: bool,
    dry_energy: f64,
    wet_energy: f64,
    match_gain: f64,
    limit_gain: f64,
    energy_step: f64,
    gain_step: f64,
}

impl Processor {
    pub(crate) fn new(rate: u32, channels: u16, effects: Effects, volume: f32) -> Self {
        let rate = f64::from(rate.max(1));
        let current = Params::new(rate, effects, volume);
        // 150 Hz 一阶互补分频，极低采样率下截止频率仍须低于奈奎斯特频率。
        let g = (std::f64::consts::PI * (150. / rate).min(0.45)).tan();
        Self {
            rate,
            current,
            target: current,
            remaining: 0,
            delays: vec![[[0.; 2]; 10]; usize::from(channels)],
            side_filter: g / (1. + g),
            side_state: 0.,
            match_level: effects.match_level,
            dry_energy: 0.,
            wet_energy: 0.,
            match_gain: 1.,
            limit_gain: 1.,
            energy_step: 1. - (-1. / (rate * 0.25)).exp(),
            gain_step: 1. - (-1. / (rate * 0.05)).exp(),
        }
    }

    pub(crate) fn update(&mut self, effects: Effects, volume: f32) {
        self.target = Params::new(self.rate, effects, volume);
        self.match_level = effects.match_level;
        // 拖动中再次收到更新时从当前值续接，20 ms 后精确到达目标（包括静音）。
        self.remaining = (self.rate * 0.02).max(1.) as u32;
    }

    pub(crate) fn process(&mut self, frame: &mut [f32]) {
        if self.remaining > 0 {
            if self.remaining == 1 {
                if self.target.wet == 0. && self.current.wet != 0. {
                    self.delays.fill([[0.; 2]; 10]);
                    self.dry_energy = 0.;
                    self.wet_energy = 0.;
                    self.match_gain = 1.;
                }
                self.current = self.target;
            } else {
                self.current
                    .approach(&self.target, 1. / f64::from(self.remaining));
            }
            self.remaining -= 1;
        }

        let params = &self.current;
        // 只调整立体声差分，等量反向加回，保留中置信号。原始输入仍用于旁路和等响比较。
        let mut side_delta = 0.;
        if frame.len() == 2 && params.wet > 0. && (params.widen > 0. || params.focus > 0.) {
            let left = f64::from(finite(frame[0])).clamp(-32., 32.);
            let right = f64::from(finite(frame[1])).clamp(-32., 32.);
            let side = (left - right) * 0.5;
            let step = (side - self.side_state) * self.side_filter;
            let low = self.side_state + step;
            self.side_state = low + step;
            side_delta = (side - low) * params.widen - low * params.focus;
        } else {
            self.side_state = 0.;
        }
        let (mut dry_energy, mut wet_energy) = (0., 0.);
        let mut peak = 0f32;
        for (i, sample) in frame.iter_mut().enumerate() {
            let dry = f64::from(finite(*sample));
            let mut output = dry;
            if params.wet > 0. && i < self.delays.len() {
                // 不允许损坏的浮点输入在递归滤波器和能量估计中长期残留。
                let input = dry.clamp(-32., 32.);
                let mut wet = input + if i == 0 { side_delta } else { -side_delta };
                for (b, state) in params.bands.iter().zip(&mut self.delays[i]) {
                    let [s1, s2] = *state;
                    let s = wet - b.a1 * s1 - b.a2 * s2;
                    wet += b.k * (s - s2);
                    *state = [s, s1];
                }
                wet *= params.preamp;
                dry_energy += input * input;
                wet_energy += wet * wet;
                output = input + (wet * self.match_gain - input) * params.wet;
            }
            *sample = (output * params.volume) as f32;
            peak = peak.max(sample.abs());
        }

        if params.wet > 0. {
            // 比较最终音量和限幅之前的两条路径；静音期间不追逐底噪。
            self.dry_energy += self.energy_step * (dry_energy - self.dry_energy);
            self.wet_energy += self.energy_step * (wet_energy - self.wet_energy);
            let target = if self.match_level && self.dry_energy > 1e-12 && self.wet_energy > 1e-12 {
                (self.dry_energy / self.wet_energy).sqrt().clamp(0.05, 8.)
            } else {
                1.
            };
            self.match_gain += self.gain_step * (target - self.match_gain);
        }

        // 采样峰值即时压低、缓慢恢复；所有声道共用同一增益，保持声像。
        self.limit_gain += self.gain_step * (1. - self.limit_gain);
        if peak > 1. {
            self.limit_gain = self.limit_gain.min(1. / f64::from(peak));
        }
        if self.limit_gain < 1. {
            for sample in frame {
                *sample = (f64::from(*sample) * self.limit_gain) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUSTOM: Effects = Effects {
        enabled: true,
        preset: Preset::Custom,
        bands: [0.; 10],
        preamp: 0.,
        loudness: 0.,
        match_level: false,
        stereo_widen: false,
        bass_focus: false,
        bass_boost: false,
    };

    #[test]
    fn bass_boost_lifts_low_bass_without_upper_bass_or_peaks() {
        let probes = [40., 64., 250., 1000.];
        let mut p = Processor::new(48000, 1, CUSTOM, 1.);
        let flat = probes.map(|hz| gain(&mut p, hz));
        let fx = Effects {
            bass_boost: true,
            ..CUSTOM
        };
        let mut p = Processor::new(48000, 1, fx, 1.);
        let boosted = probes.map(|hz| gain(&mut p, hz));
        let db: Vec<f32> = (0..4)
            .map(|i| 20. * (boosted[i] / flat[i]).log10())
            .collect();
        assert!(db[0] - db[3] > 3.5, "{db:?}");
        assert!(db[1] - db[3] > 4., "{db:?}");
        assert!(db[2] - db[3] < 0.5, "{db:?}");
        // 留出余量，常见低频峰值不必依赖限幅器，避免反复压缩造成拖尾。
        assert!(boosted.iter().all(|&g| g <= 1.), "{boosted:?}");
    }

    #[test]
    fn stereo_controls_shape_only_the_difference_in_their_band() {
        for rate in [44100, 48000, 96000] {
            for (wide, focus) in [(true, false), (false, true), (true, true)] {
                let fx = Effects {
                    stereo_widen: wide,
                    bass_focus: focus,
                    ..CUSTOM
                };
                for hz in [40., 3000.] {
                    let mut p = Processor::new(rate, 2, fx, 1.);
                    let mut energy = 0.;
                    for i in 0..rate / 5 {
                        let side =
                            0.1 * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
                        let mut frame = [0.2 + side, 0.2 - side];
                        p.process(&mut frame);
                        assert!((frame[0] + frame[1] - 0.4).abs() < 1e-6);
                        if i >= rate / 10 {
                            energy += ((frame[0] - frame[1]) * 0.5).powi(2);
                        }
                    }
                    let gain = (energy / (rate as f32 / 10. * 0.005)).sqrt();
                    let expected = if hz == 40. && focus {
                        0.56
                    } else if hz == 3000. && wide {
                        1.2
                    } else {
                        1.
                    };
                    assert!((gain - expected).abs() < 0.04, "{rate} Hz, {hz} Hz: {gain}");
                }
            }
        }
    }

    #[test]
    fn stereo_switches_ramp_and_bypass_without_changing_other_channel_layouts() {
        let spatial = Effects {
            stereo_widen: true,
            bass_focus: true,
            ..CUSTOM
        };
        for channels in [1, 6] {
            let mut p = Processor::new(48000, channels, spatial, 1.);
            let mut frame = vec![0.; channels.into()];
            frame[0] = 0.25;
            let original = frame.clone();
            p.process(&mut frame);
            assert_eq!(frame, original);
        }
        let mut p = Processor::new(48000, 2, CUSTOM, 1.);
        let input = [0.25, -0.25];
        let mut prev = input[0];
        for settings in [
            spatial,
            CUSTOM,
            spatial,
            Effects {
                enabled: false,
                ..spatial
            },
        ] {
            p.update(settings, 1.);
            for _ in 0..960 {
                let mut frame = input;
                p.process(&mut frame);
                assert!((frame[0] - prev).abs() < 0.001);
                assert_eq!(frame[0], -frame[1]);
                prev = frame[0];
            }
            if settings.enabled && settings.bass_focus {
                assert!((prev - 0.125).abs() < 1e-5);
            } else {
                assert_eq!(prev, input[0]);
            }
        }
    }

    #[test]
    fn presets_preserve_custom_controls() {
        let mut settings = Effects::default();
        assert!(!settings.enabled);
        assert_eq!(settings.preset.label(), "臻选");
        assert_eq!(
            Preset::ALL.map(Preset::label),
            ["臻选", "人声", "重低音", "通透", "温暖", "自定义"]
        );
        settings.bands[3] = -5.;
        settings.preamp = 2.;
        assert_eq!(
            settings.curve(),
            ([2., 3., 1.5, -1., -0.5, 0., 1., 1.5, 1., 1.], -4.)
        );
        settings.preset = Preset::Custom;
        assert_eq!(settings.curve(), (settings.bands, 2.));
    }

    #[test]
    fn malformed_controls_are_bounded() {
        let mut e = Effects {
            bands: [21.; 10],
            preamp: -15.,
            loudness: 2.,
            ..CUSTOM
        };
        e.bands[..3].copy_from_slice(&[f32::NAN, f32::INFINITY, -90.]);
        let fixed = e.sanitized();
        assert_eq!(&fixed.bands[..4], &[0., 0., -12., 12.]);
        assert_eq!((fixed.preamp, fixed.loudness), (-12., 1.));
        e.preamp = 10.;
        e.loudness = f32::NAN;
        assert_eq!((e.sanitized().preamp, e.sanitized().loudness), (6., 0.));
    }

    #[test]
    fn bypass_only_scales_and_preserves_quiet_samples() {
        let e = Effects {
            loudness: 1.,
            match_level: true,
            ..Effects::default()
        };
        let mut p = Processor::new(44100, 2, e, 0.5);
        for _ in 0..128 {
            let mut frame = [0.8, -1e-8];
            p.process(&mut frame);
            assert_eq!(frame, [0.4, -5e-9]);
        }
    }

    // 取后半秒的能量，避开启动瞬态并覆盖整数个周期。
    fn gain(p: &mut Processor, hz: f32) -> f32 {
        let (mut input, mut output) = (0., 0.);
        for i in 0..48000 {
            let x = 0.1 * (std::f32::consts::TAU * hz * i as f32 / 48000.).sin();
            let mut frame = [x];
            p.process(&mut frame);
            if i >= 24000 {
                input += x * x;
                output += frame[0] * frame[0];
            }
        }
        (output / input).sqrt()
    }

    #[test]
    fn eq_boosts_the_selected_band_only_near_its_center() {
        let mut e = CUSTOM;
        e.bands[5] = 6.;
        let mut p = Processor::new(48000, 1, e, 1.);
        assert!((gain(&mut p, 1000.) - 1.995).abs() < 0.01);
        assert!((gain(&mut p, 64.) - 1.).abs() < 0.01);
    }

    #[test]
    fn loudness_boosts_bass_at_low_volume() {
        let mut e = Effects {
            loudness: 1.,
            ..CUSTOM
        };
        let mut p = Processor::new(48000, 1, e, 1.);
        assert!((gain(&mut p, 64.) - 1.).abs() < 0.01);
        p.update(e, 0.25);
        let boost = gain(&mut p, 64.);
        assert!(boost > 1.2 * gain(&mut p, 1000.));
        e.loudness = 0.;
        p.update(e, 0.25);
        assert!((gain(&mut p, 64.) - 0.25).abs() < 0.01);
    }

    #[test]
    fn level_matching_follows_dry_energy_and_can_be_switched_off() {
        let mut e = Effects {
            preamp: -12.,
            ..CUSTOM
        };
        e.bands[1] = 12.;
        let mut p = Processor::new(48000, 1, e, 0.8);
        assert!((gain(&mut p, 1000.) - 0.201).abs() < 0.01);
        e.match_level = true;
        p.update(e, 0.8);
        assert!((gain(&mut p, 1000.) - 0.8).abs() < 0.02);
        // 同一曲线下改变信号频谱，等响增益也必须重新收敛。
        gain(&mut p, 64.);
        assert!((gain(&mut p, 64.) - 0.8).abs() < 0.02);
        e.match_level = false;
        p.update(e, 0.8);
        assert!((gain(&mut p, 1000.) - 0.201).abs() < 0.01);
    }

    #[test]
    fn updates_ramp_to_exact_bypass_and_mute() {
        let mut p = Processor::new(48000, 1, Effects::default(), 1.);
        let mut last = 0.3;
        for (e, volume, expected) in [
            (
                Effects {
                    enabled: true,
                    ..Effects::default()
                },
                1.,
                0.3 * 10f32.powf(-0.2),
            ),
            (Effects::default(), 1., 0.3),
            (Effects::default(), 0., 0.),
        ] {
            p.update(e, volume);
            for _ in 0..12000 {
                let mut frame = [0.3];
                p.process(&mut frame);
                assert!((frame[0] - last).abs() < 0.005);
                last = frame[0];
            }
            assert!((last - expected).abs() < 1e-5);
        }
        assert_eq!(last, 0.);
    }

    #[test]
    fn peak_protection_links_channels_and_recovers() {
        let mut p = Processor::new(48000, 2, CUSTOM, 1.);
        let mut impulse = [2., -0.5];
        p.process(&mut impulse);
        assert!((0.9..=1.).contains(&impulse[0]));
        assert_eq!(impulse[1], -0.25 * impulse[0]);
        let mut frame = [0.; 2];
        for _ in 0..24000 {
            frame = [0., 0.2];
            p.process(&mut frame);
            assert_eq!(frame[0], 0.);
        }
        assert!((frame[1] - 0.2).abs() < 0.001);
    }

    #[test]
    fn low_rates_and_extremes_do_not_poison_filters_or_other_channels() {
        let e = Effects {
            bands: [12.; 10],
            preamp: 6.,
            loudness: 1.,
            match_level: true,
            ..CUSTOM
        };
        for rate in [0, 64, 8000, 32000, 96000] {
            let mut p = Processor::new(rate, 2, e, 0.75);
            let mut silence = [0.; 2];
            p.process(&mut silence);
            assert_eq!(silence, [0.; 2]);
            for x in [f32::MAX, f32::NAN, f32::INFINITY]
                .into_iter()
                .chain([0.1; 4096])
            {
                let mut frame = [x, 0.];
                p.process(&mut frame);
                assert!(frame[0].abs() <= 1.);
                assert_eq!(frame[1], 0.);
            }
        }
    }
}
