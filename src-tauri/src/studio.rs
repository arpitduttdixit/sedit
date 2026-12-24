//! Offline, stereo-linked processing. The capture and playback callbacks never run this code.
use crate::audio::Clip;
use ebur128::{EbuR128, Mode};
use realfft::{num_complex::Complex32, RealFftPlanner};
use std::f32::consts::TAU;

#[derive(Clone, Copy, serde::Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Vocals,
    Guitar,
    Both,
}

#[derive(Clone, Copy, serde::Deserialize)]
pub struct Settings {
    source: Source,
    strength: u8,
    normalize: bool,
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    noise_profile: bool,
    input_lufs: Option<f32>,
    output_lufs: Option<f32>,
    peak_db: Option<f32>,
    de_essed: bool,
}

pub struct Version {
    pub audio: Clip,
    pub report: Report,
    pub preview: [f32; 2],
}

fn db(gain: f32) -> f32 {
    20. * gain.max(1e-10).log10()
}
fn linear(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

struct Level {
    lufs: Option<f32>,
    peak: f32,
}

fn measure(clip: &Clip) -> Result<Level, String> {
    let err = |_| "Could not measure the audio level.".to_string();
    let mut meter =
        EbuR128::new(clip.channels as u32, clip.rate, Mode::I | Mode::TRUE_PEAK).map_err(err)?;
    let mut mono = Vec::with_capacity(4096);
    for frames in clip.frames.chunks(4096) {
        let samples = if clip.channels == 1 {
            mono.clear();
            mono.extend(frames.iter().map(|f| f[0]));
            &mono[..]
        } else {
            frames.as_flattened()
        };
        meter.add_frames_f32(samples).map_err(err)?;
    }
    let mut peak = clip
        .frames
        .as_flattened()
        .iter()
        .fold(0f32, |a, x| a.max(x.abs()));
    for ch in 0..clip.channels as u32 {
        peak = peak.max(meter.true_peak(ch).map_err(err)? as f32);
    }
    let loud = meter.loudness_global().map_err(err)? as f32;
    Ok(Level {
        lufs: loud.is_finite().then_some(loud),
        peak,
    })
}

pub fn enhance(clip: &Clip, settings: Settings) -> Result<Version, String> {
    if !(8000..=192000).contains(&clip.rate) || !(1..=100).contains(&settings.strength) {
        return Err("Choose 1–100% strength and a sample rate from 8 to 192 kHz.".into());
    }
    let amount = settings.strength as f32 / 100.;
    let input = measure(clip)?;
    let mut audio = Clip {
        frames: vec![[0.; 2]; clip.frames.len()],
        rate: clip.rate,
        channels: clip.channels,
    };
    let (noise_profile, de_essed) = spectral(clip, &mut audio, settings.source, amount)?;
    if let Some(lufs) = input.lufs {
        compress(&mut audio, settings.source, amount, lufs);
    }
    let processed = measure(&audio)?;
    // Don't bring digital silence or a nearly silent room up to programme level.
    let desired = match (input.lufs, processed.lufs) {
        (Some(a), Some(b)) if a > -55. => {
            let goal = if settings.normalize { -18. } else { a };
            (goal - b).clamp(-30., 12.)
        }
        _ => 0.,
    };
    let adjustment = desired.min(-1. - db(processed.peak));
    let gain = linear(adjustment);
    for sample in audio.frames.as_flattened_mut() {
        *sample *= gain;
        if !sample.is_finite() {
            return Err("Could not safely process these samples.".into());
        }
    }
    // Absolute loudness gating can change after normalization.
    let output_lufs = if adjustment.abs() > 0.1 {
        measure(&audio)?.lufs
    } else {
        processed.lufs.map(|v| v + adjustment)
    };
    // Attenuate only the louder monitor path. Export always uses unscaled frames.
    let diff = output_lufs.zip(input.lufs).map_or(0., |(b, a)| b - a);
    let preview = [linear(diff.min(0.)), linear((-diff).min(0.))];
    Ok(Version {
        audio,
        preview,
        report: Report {
            noise_profile,
            de_essed,
            input_lufs: input.lufs,
            output_lufs,
            peak_db: (processed.peak > 0.).then(|| db(processed.peak) + adjustment),
        },
    })
}

// RMS detector with a soft knee and linked gain so the stereo image stays stable.
fn compress(clip: &mut Clip, source: Source, amount: f32, lufs: f32) {
    let (attack_ms, ratio) = match source {
        Source::Vocals => (12., 2.6),
        Source::Guitar => (32., 1.7),
        Source::Both => (23., 2.),
    };
    let attack = 1. - (-1000. / (clip.rate as f32 * attack_ms)).exp();
    let release = 1. - (-1000. / (clip.rate as f32 * 170.)).exp();
    let threshold = (lufs - 2.).clamp(-46., -9.);
    let slope = amount * (1. - 1. / ratio);
    let mut power = 0.;
    for f in &mut clip.frames {
        let peak = f[0].abs().max(f[1].abs());
        let sq = peak * peak;
        power += (sq - power) * if sq > power { attack } else { release };
        let over = 10. * power.max(1e-12).log10() - threshold;
        if over > -3. {
            let reduction = if over >= 3. {
                over
            } else {
                (over + 3.).powi(2) / 12.
            };
            let gain = linear(-slope * reduction);
            f[0] *= gain;
            f[1] *= gain;
        }
    }
}

// Select quiet, nonzero frames well below the performance. No confident profile
// means no spectral subtraction (e.g. a short clip or continuous chord).
fn profile_windows(clip: &Clip, n: usize) -> Vec<usize> {
    let mut windows: Vec<_> = clip
        .frames
        .chunks_exact(n)
        .enumerate()
        .filter_map(|(i, chunk)| {
            let power = chunk.iter().map(|[l, r]| l * l + r * r).sum::<f32>() / (2 * n) as f32;
            (power > 1e-10).then_some((power, i * n))
        })
        .collect();
    windows.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    if windows.len() < 16 {
        return vec![];
    }
    let floor = windows[windows.len() / 10].0;
    let loud = windows[windows.len() * 9 / 10].0;
    // Require consecutive quiet frames. This lets us learn a noisier room
    // without treating scattered dips between notes as a noise reference.
    windows.retain(|(p, _)| *p >= floor * 0.4 && *p <= floor * 2.5 && *p < loud * 0.1);
    windows.sort_unstable_by_key(|&(_, i)| i);
    let mut usable = Vec::new();
    for run in windows.chunk_by(|a, b| b.1 == a.1 + n) {
        if run.len() >= 6 {
            usable.extend(run.iter().map(|&(_, i)| i));
        }
    }
    // Spread the estimate across the recording instead of overfitting one pause.
    let step = usable.len().div_ceil(48).max(1);
    usable.into_iter().step_by(step).collect()
}

#[derive(Default)]
struct Bands {
    body: f32,
    mids: f32,
    presence: f32,
    high: f32,
}

impl Bands {
    fn sum(power: &[f32], bin: f32) -> Self {
        let band = |a: f32, b: f32| {
            let start = ((a / bin).round() as usize).min(power.len());
            let end = ((b / bin).round() as usize).min(power.len());
            power[start..end].iter().sum()
        };
        Self {
            body: band(160., 480.),
            mids: band(480., 1900.),
            presence: band(1900., 4500.),
            high: band(4500., 10500.),
        }
    }
    fn total(&self) -> f32 {
        self.body + self.mids + self.presence + self.high
    }
}

fn spectral(
    input: &Clip,
    output: &mut Clip,
    source: Source,
    amount: f32,
) -> Result<(bool, bool), String> {
    let n = (input.rate as usize / 32).next_power_of_two();
    let hop = n / 4;
    let bin = input.rate as f32 / n as f32;
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(n);
    let inverse = planner.plan_fft_inverse(n);
    let mut scratch =
        vec![Complex32::default(); forward.get_scratch_len().max(inverse.get_scratch_len())];
    let mut time = forward.make_input_vec();
    let mut spectra = [forward.make_output_vec(), forward.make_output_vec()];
    let window: Vec<_> = (0..n)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())
        .collect();
    let mut power = vec![0.; n / 2 + 1];
    let fft_error = |_| "Could not process this frequency window.".to_string();
    let analyze = |start: isize,
                   time: &mut [f32],
                   spectra: &mut [Vec<Complex32>; 2],
                   power: &mut [f32],
                   scratch: &mut [Complex32]|
     -> Result<(), String> {
        power.fill(0.);
        for (ch, spectrum) in spectra.iter_mut().enumerate().take(input.channels) {
            for (j, v) in time.iter_mut().enumerate() {
                *v = input
                    .frames
                    .get((start + j as isize) as usize)
                    .map_or(0., |f| f[ch] * window[j]);
            }
            forward
                .process_with_scratch(time, spectrum, scratch)
                .map_err(fft_error)?;
            for (p, c) in power.iter_mut().zip(spectrum) {
                *p += c.norm_sqr();
            }
        }
        Ok(())
    };
    let quiet = profile_windows(input, n);
    let mut noise = vec![0.; power.len()];
    for &start in &quiet {
        analyze(
            start as isize,
            &mut time,
            &mut spectra,
            &mut power,
            &mut scratch,
        )?;
        for (avg, p) in noise.iter_mut().zip(&power) {
            *avg += p / quiet.len() as f32;
        }
    }
    // Learn broad tonal balance from evenly spaced frames, independent of track length.
    let mut avg = vec![0.; power.len()];
    let step = (input.frames.len() / 128).max(n);
    let mut count = 0;
    for start in (0..input.frames.len()).step_by(step) {
        analyze(
            start as isize,
            &mut time,
            &mut spectra,
            &mut power,
            &mut scratch,
        )?;
        for (a, p) in avg.iter_mut().zip(&power) {
            *a += p;
        }
        count += 1;
    }
    let bands = Bands::sum(&avg, bin);
    let total = bands.total().max(1e-10);
    let body_cut = ((bands.body / total - 0.46) * 7.).clamp(0., 3.);
    let presence_boost = if bands.presence > 0.001 * total {
        ((0.13 - bands.presence / total) * 18.).clamp(0., 2.)
    } else {
        0.
    };
    let (cutoff, tone, max_cut) = match source {
        Source::Vocals => (68., 1., 12.),
        Source::Guitar => (38., 0.5, 7.),
        Source::Both => (47., 0.65, 9.),
    };
    let eq: Vec<_> = (0..power.len())
        .map(|k| {
            let f = k as f32 * bin;
            let bell = |center: f32| (-0.5 * ((f.max(1.) / center).log2() / 0.83).powi(2)).exp();
            let highpass = f / (f * f + cutoff * cutoff).sqrt();
            let db = tone * (presence_boost * bell(2900.) - body_cut * bell(285.));
            (1. + amount * (highpass - 1.)) * linear(amount * db)
        })
        .collect();
    let mut gains = vec![1.; power.len()];
    let floor = linear(-max_cut * amount);
    let mut ess = 0f32;
    let mut de_essed = false;
    // Start three hops before zero so the squared Hann windows sum to 1.5
    // even on the first and last sample. No time shift or clipped tails.
    for anchor in (0..input.frames.len() + 3 * hop).step_by(hop) {
        let start = anchor as isize - (3 * hop) as isize;
        analyze(start, &mut time, &mut spectra, &mut power, &mut scratch)?;
        if source == Source::Vocals && input.rate >= 12000 {
            let b = Bands::sum(&power, bin);
            let ratio = b.high / b.total().max(1e-10);
            let target = if b.high > total / count as f32 * 0.002 {
                ((ratio - 0.23) * 2.).clamp(0., 1.)
            } else {
                0.
            };
            ess += (target - ess) * if target > ess { 0.85 } else { 0.15 };
            de_essed |= ess > 0.12;
        }
        let sibilant_gain = linear(-ess * 5. * amount);
        for k in 0..power.len() {
            if !quiet.is_empty() {
                let range = k.saturating_sub(1)..(k + 2).min(power.len());
                let signal = power[range.clone()].iter().sum::<f32>();
                let background = noise[range].iter().sum::<f32>();
                let ratio = signal / (background + 1e-12);
                let target = floor + (1. - floor) * ratio / (ratio + 4.);
                gains[k] += (target - gains[k]) * if target > gains[k] { 0.9 } else { 0.12 };
            }
            let band = ((k as f32 * bin - 3800.) / 1500.).clamp(0., 1.);
            let gain = eq[k] * gains[k] * (1. + band * (sibilant_gain - 1.));
            for spectrum in spectra.iter_mut().take(input.channels) {
                spectrum[k] *= gain;
            }
        }
        for (ch, spectrum) in spectra.iter_mut().enumerate().take(input.channels) {
            inverse
                .process_with_scratch(spectrum, &mut time, &mut scratch)
                .map_err(fft_error)?;
            for (j, v) in time.iter().enumerate() {
                if let Some(f) = output.frames.get_mut((start + j as isize) as usize) {
                    f[ch] += v * window[j] / (1.5 * n as f32);
                }
            }
        }
    }
    if input.channels == 1 {
        for f in &mut output.frames {
            f[1] = f[0];
        }
    }
    Ok((!quiet.is_empty(), de_essed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rate: u32, seconds: usize, sample: impl Fn(f32) -> f32) -> Clip {
        Clip {
            rate,
            channels: 1,
            frames: (0..rate as usize * seconds)
                .map(|i| [sample(i as f32 / rate as f32); 2])
                .collect(),
        }
    }
    fn settings(source: Source) -> Settings {
        Settings {
            source,
            strength: 80,
            normalize: true,
        }
    }
    fn rms(frames: &[[f32; 2]]) -> f32 {
        (frames.iter().map(|x| x[0] * x[0]).sum::<f32>() / frames.len() as f32).sqrt()
    }
    #[test]
    fn matched_preview_and_normalized_export_keep_the_original() {
        for rate in [16000, 44100, 48000, 96000] {
            let mut dry = fixture(rate, 1, |t| 0.08 * (TAU * 440. * t).sin());
            dry.channels = 2;
            for f in &mut dry.frames {
                f[1] = -0.5 * f[0];
            }
            let original = dry.frames.clone();
            let v = enhance(&dry, settings(Source::Both)).unwrap();
            assert_eq!(dry.frames, original);
            assert_eq!(v.audio.frames.len(), dry.frames.len());
            assert!(!v.report.noise_profile);
            assert!(v
                .audio
                .frames
                .iter()
                .all(|[a, b]| (a * 0.5 + b).abs() < 1e-5));
            let output = measure(&v.audio).unwrap().lufs.unwrap();
            assert!((output + 18.).abs() < 0.2, "{output}");
            assert!(
                (v.report.input_lufs.unwrap() + db(v.preview[0]) - output - db(v.preview[1])).abs()
                    < 0.2
            );
        }
    }
    #[test]
    fn quiet_noise_falls_relative_to_sustained_note() {
        let dry = fixture(16000, 3, |t| {
            0.003 * (TAU * 1050. * t).sin()
                + if t > 1. {
                    0.16 * (TAU * 440. * t).sin()
                } else {
                    0.
                }
        });
        let contrast = |c: &Clip| db(rms(&c.frames[32000..46000]) / rms(&c.frames[1000..14000]));
        let v = enhance(&dry, settings(Source::Vocals)).unwrap();
        assert!(v.report.noise_profile);
        assert!(contrast(&v.audio) > contrast(&dry) + 3.);
        assert!(v.audio.frames.iter().all(|[a, b]| a == b));
    }
    #[test]
    fn silence_short_clips_and_transients() {
        for count in [1, 1200, 16000] {
            let mut dry = fixture(16000, 1, |_| 0.);
            dry.frames.truncate(count);
            let silent = enhance(&dry, settings(Source::Vocals)).unwrap();
            assert_eq!(dry.frames, silent.audio.frames);
            assert_eq!(silent.report.input_lufs, None);
            dry.frames[count / 2] = [1.; 2];
            let v = enhance(&dry, settings(Source::Guitar)).unwrap();
            let peak = v
                .audio
                .frames
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a[0].abs().total_cmp(&b[0].abs()))
                .unwrap();
            assert_eq!(peak.0, count / 2);
            assert!(peak.1[0] <= 0.892 && peak.1[0] > 0.5, "{:?}", peak.1);
        }
    }
    #[test]
    fn only_solo_vocals_deess_and_peak_ceiling_is_observed() {
        let dry = fixture(48000, 2, |t| {
            if (1.0..1.4).contains(&t) {
                0.97 * (TAU * 6500. * t).sin()
            } else {
                0.12 * (TAU * 350. * t).sin()
            }
        });
        for mode in [Source::Vocals, Source::Both, Source::Guitar] {
            let v = enhance(&dry, settings(mode)).unwrap();
            assert_eq!(v.report.de_essed, mode == Source::Vocals);
            assert!(db(measure(&v.audio).unwrap().peak) <= -0.99);
        }
    }
    #[test]
    fn room_tone_needs_a_stable_pause() {
        let quiet = fixture(16000, 2, |t| if t < 0.5 { 0.025 } else { 0.1 });
        assert!(!profile_windows(&quiet, 512).is_empty());
        let scattered = fixture(16000, 2, |t| {
            if (t * 16000. / 512.) as usize % 3 == 0 {
                0.025
            } else {
                0.1
            }
        });
        assert!(profile_windows(&scattered, 512).is_empty());
    }
    #[test]
    fn spectral_unity_reconstructs_both_edges() {
        let dry = fixture(44100, 1, |t| (TAU * 120. * t).cos() * 0.2);
        let mut wet = fixture(44100, 1, |_| 0.);
        spectral(&dry, &mut wet, Source::Both, 0.).unwrap();
        for (a, b) in wet.frames.iter().zip(dry.frames) {
            assert!((a[0] - b[0]).abs() < 1e-6);
        }
    }

    #[test]
    fn comparison_uses_selected_audio_and_exports_without_monitor_gain() {
        use crate::Player;
        use std::sync::atomic::Ordering::SeqCst;
        let dry = std::sync::Arc::new(Clip {
            rate: 16000,
            channels: 1,
            frames: vec![[0.2; 2]; 16000],
        });
        let wet = Version {
            audio: Clip {
                rate: 16000,
                channels: 1,
                frames: vec![[0.8; 2]; 16000],
            },
            report: Report {
                noise_profile: false,
                input_lufs: None,
                output_lufs: None,
                peak_db: None,
                de_essed: false,
            },
            preview: [1., 0.25],
        };
        let p = Player {
            audio: Some(dry.clone()),
            enhanced: Some(wet),
            ..Default::default()
        };
        p.volume.store(50, SeqCst);
        p.playing.store(true, SeqCst);
        p.match_levels.store(true, SeqCst);
        p.level.store(1f32.to_bits(), SeqCst);
        let mut buf = [0.; 320];
        crate::render(&dry, &p, &mut buf, 1, 1.);
        assert_eq!(p.selected().unwrap().frames[0][0], 0.2);
        p.use_enhanced.store(true, SeqCst);
        crate::render(&dry, &p, &mut buf, 1, 1.);
        assert!(buf.iter().all(|s| (*s - 0.1).abs() < 1e-6));
        assert_eq!(p.selected().unwrap().frames[0][0], 0.8);
        p.match_levels.store(false, SeqCst);
        crate::render(&dry, &p, &mut buf, 1, 1.);
        assert_eq!(buf[319], 0.4);
        assert!((f64::from_bits(p.pos.load(SeqCst)) - 0.06).abs() < 1e-6);
    }

    #[test]
    fn studio_file_roundtrip() {
        let Ok(input) = std::env::var("SEDIT_STUDIO_FIXTURE") else {
            return;
        };
        let dry = crate::audio::decode(std::path::Path::new(&input)).unwrap();
        let start = std::time::Instant::now();
        let wet = enhance(
            &dry,
            Settings {
                source: Source::Both,
                strength: 65,
                normalize: true,
            },
        )
        .unwrap();
        eprintln!(
        "Processed {} frames at {} Hz in {:?}, profile {}, loudness {:?} -> {:?}, true peak {:?}",
        dry.frames.len(),
        dry.rate,
        start.elapsed(),
        wet.report.noise_profile,
        wet.report.input_lufs,
        wet.report.output_lufs,
        wet.report.peak_db
    );
        let path =
            std::env::temp_dir().join(format!("sedit-studio-test-{}.wav", std::process::id()));
        crate::recorder::export(&path, &wet.audio).unwrap();
        let read = crate::audio::decode(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(read.frames.len(), dry.frames.len());
        assert_eq!(read.channels, dry.channels);
        assert_eq!(read.rate, dry.rate);
        assert!(db(measure(&read).unwrap().peak) < -0.98);
        assert!(read
            .frames
            .as_flattened()
            .iter()
            .zip(wet.audio.frames.as_flattened())
            .all(|(a, b)| (a - b).abs() < 1e-6));
    }
}
