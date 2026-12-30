//! Smule Renaissance Small. See models/Smule-LICENSE.txt and scripts/prepare_vocals.py.
//! Only the fixed-shape spectral prediction runs in Core ML. All other work stays
//! on the render worker, including resampling, overlap-add and cancellation.
use crate::audio::Clip;
use realfft::RealFftPlanner;
use rubato::{FftFixedInOut, Resampler};
use std::{
    ffi::{c_char, c_void, CString},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        Arc,
    },
};
use tauri::{Manager, State};

const RATE: usize = 48000;
const FFT: usize = 4096;
const HOP: usize = FFT / 2;
const STEPS: usize = 192;
const LENGTH: usize = HOP * (STEPS - 1);
const SIZE: usize = (HOP + 1) * STEPS * 2;
pub const CANCELLED: &str = "Restoration cancelled.";

#[derive(Default)]
pub struct Job {
    cancel: AtomicBool,
    progress: AtomicU32,
}
impl Job {
    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }
    pub fn progress(&self) -> u32 {
        self.progress.load(Relaxed)
    }
    pub fn reset(&self) {
        self.cancel.store(false, Relaxed);
        self.progress.store(0, Relaxed);
    }
    pub fn check(&self) -> Result<(), String> {
        if self.cancel.load(Relaxed) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
}
#[tauri::command]
pub fn restoration_progress(job: State<Arc<Job>>, cancel: bool) -> u32 {
    if cancel {
        job.cancel();
    }
    job.progress()
}
pub fn path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .resource_dir()
        .ok()
        .map(|p| p.join("models/Renaissance.mlmodelc"))
}
#[tauri::command]
pub fn restoration_available(app: tauri::AppHandle) -> bool {
    path(&app).is_some_and(|p| {
        p.join("coremldata.bin").is_file() && p.join("weights/weight.bin").is_file()
    }) && unsafe { restoration_supported() }
}

extern "C" {
    fn restoration_supported() -> bool;
    fn restoration_open(path: *const c_char) -> *mut c_void;
    fn restoration_predict(handle: *mut c_void, data: *mut f32, count: usize) -> bool;
    fn restoration_close(handle: *mut c_void);
}
struct Model(*mut c_void);
impl Model {
    fn open(path: &Path) -> Result<Self, String> {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
        // The bridge retains the model until Drop, on this same worker thread.
        let handle = unsafe { restoration_open(name.as_ptr()) };
        if handle.is_null() {
            return Err("Couldn’t load AI vocals. Use macOS 13 or newer with a model-enabled build, or choose Vocals.".into());
        }
        Ok(Self(handle))
    }
    fn predict(&self, spectrum: &mut [f32]) -> Result<(), String> {
        // The synchronous bridge checks dimensions and copies back into the same buffer.
        if spectrum.len() != SIZE
            || !unsafe { restoration_predict(self.0, spectrum.as_mut_ptr(), spectrum.len()) }
            || !spectrum.iter().all(|s| s.is_finite())
        {
            return Err(
                "AI restoration failed. Your recording is unchanged. Try Vocals instead.".into(),
            );
        }
        Ok(())
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        unsafe { restoration_close(self.0) }
    }
}

// Flush the converter and remove its delay. Always produce the requested number
// of samples, including when the last block is shorter than the FFT.
fn convert(input: &[f32], from: usize, to: usize, length: usize) -> Result<Vec<f32>, String> {
    if from == to {
        return Ok(input[..length].to_vec());
    }
    let mut converter = FftFixedInOut::<f32>::new(from, to, 2048, 1).map_err(|e| e.to_string())?;
    let skip = converter.output_delay();
    let mut output = Vec::with_capacity(length + skip + converter.output_frames_max());
    let mut scratch = converter.output_buffer_allocate(true);
    let mut block = vec![0.; converter.input_frames_next()];
    let mut chunks = input.chunks(block.len());
    while output.len() < length + skip {
        let data = chunks.next().unwrap_or_default();
        block[..data.len()].copy_from_slice(data);
        block[data.len()..].fill(0.);
        let (_, produced) = converter
            .process_into_buffer(&[&block], &mut scratch, None)
            .map_err(|e| e.to_string())?;
        output.extend_from_slice(&scratch[0][..produced]);
    }
    output.copy_within(skip..skip + length, 0);
    output.truncate(length);
    Ok(output)
}

fn reflect(index: isize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let period = 2 * (len - 1);
    let p = index.rem_euclid(period as isize) as usize;
    p.min(period - p)
}

// 60 Hz Butterworth high-pass, as in Smule's input pipeline.
fn highpass(samples: &mut [f32]) {
    let w = std::f64::consts::TAU * 60. / RATE as f64;
    let scale = 1. / (1. + w.sin() / std::f64::consts::SQRT_2);
    let b = (1. + w.cos()) * 0.5 * scale;
    let a1 = -2. * w.cos() * scale;
    let a2 = 2. * scale - 1.;
    let (mut z1, mut z2) = (0., 0.);
    for x in samples {
        let input = *x as f64;
        let out = input * b + z1;
        z1 = -2. * b * input - a1 * out + z2;
        z2 = b * input - a2 * out;
        *x = out as f32;
    }
}

// Centered periodic Hann STFT with reflected edges and complex values ordered
// [frequency, time, real/imaginary]. Divide by the squared-window sum on return.
fn transform(
    input: &[f32],
    predict: impl FnOnce(&mut [f32]) -> Result<(), String>,
) -> Result<Vec<f32>, String> {
    let mut planner = RealFftPlanner::new();
    let forward = planner.plan_fft_forward(FFT);
    let inverse = planner.plan_fft_inverse(FFT);
    let mut time = forward.make_input_vec();
    let mut freq = forward.make_output_vec();
    let mut scratch = forward.make_scratch_vec();
    let mut inverse_scratch = inverse.make_scratch_vec();
    let mut spectrum = vec![0.; SIZE];
    let window: Vec<_> = (0..FFT)
        .map(|j| 0.5 - 0.5 * (std::f32::consts::TAU * j as f32 / FFT as f32).cos())
        .collect();
    for t in 0..STEPS {
        for (j, x) in time.iter_mut().enumerate() {
            let i = (t * HOP + j) as isize - HOP as isize;
            *x = input[reflect(i, LENGTH)] * window[j];
        }
        forward
            .process_with_scratch(&mut time, &mut freq, &mut scratch)
            .map_err(|e| e.to_string())?;
        for (k, z) in freq.iter().enumerate() {
            let idx = 2 * (k * STEPS + t);
            spectrum[idx] = z.re;
            spectrum[idx + 1] = z.im;
        }
    }
    predict(&mut spectrum)?;
    let mut out = vec![0.; LENGTH];
    for t in 0..STEPS {
        for (k, z) in freq.iter_mut().enumerate() {
            let idx = 2 * (k * STEPS + t);
            z.re = spectrum[idx];
            z.im = spectrum[idx + 1];
        }
        freq[0].im = 0.;
        freq[HOP].im = 0.;
        inverse
            .process_with_scratch(&mut freq, &mut time, &mut inverse_scratch)
            .map_err(|e| e.to_string())?;
        for (j, x) in time.iter().enumerate() {
            if let Some(i) = (t * HOP + j).checked_sub(HOP).filter(|i| *i < LENGTH) {
                out[i] += x * window[j];
            }
        }
    }
    for (i, x) in out.iter_mut().enumerate() {
        let j = i % HOP;
        *x /= FFT as f32 * (window[j].powi(2) + window[j + HOP].powi(2));
    }
    Ok(out)
}

pub fn restore(clip: &Clip, path: &Path, job: &Job) -> Result<Clip, String> {
    job.check()?;
    let model = Model::open(path)?;
    process(clip, job, |s| model.predict(s))
}

fn process(
    clip: &Clip,
    job: &Job,
    predict: impl Fn(&mut [f32]) -> Result<(), String>,
) -> Result<Clip, String> {
    let rate = clip.rate as usize;
    let len = clip.frames.len();
    let peak = clip
        .frames
        .as_flattened()
        .iter()
        .fold(0f32, |m, x| m.max(x.abs()));
    if peak < 1e-6 {
        return Err("No audible signal to restore.".into());
    }
    let mut result = Clip {
        rate: clip.rate,
        channels: clip.channels,
        frames: vec![[0.; 2]; len],
    };
    // Rate-independent alignment. Each 8 s region advances 6 s, crossfading
    // the shared 2 s. Keep guards on both sides for resampling and model edges.
    let span = 8 * rate;
    let overlap = 2 * rate;
    let stride = span - overlap;
    let guard = rate * 60 / 1000;
    let padded = (LENGTH * rate).div_ceil(RATE);
    let blocks = 1 + len.saturating_sub(span).div_ceil(stride);
    for ch in 0..clip.channels {
        for block in 0..blocks {
            job.check()?;
            let start = block * stride;
            let count = (len - start).min(span);
            let samples: Vec<_> = (0..padded)
                .map(|j| {
                    let index = (start + j) as isize - guard as isize;
                    if index >= len as isize + guard as isize {
                        0.
                    } else {
                        clip.frames[reflect(index, len)][ch]
                    }
                })
                .collect();
            let mut input = convert(&samples, rate, RATE, LENGTH)?;
            highpass(&mut input);
            for x in &mut input {
                *x /= peak;
            }
            job.check()?;
            let out = transform(&input, &predict)?;
            job.check()?;
            let native = convert(&out, RATE, rate, guard + count)?;
            for (j, &sample) in native[guard..].iter().enumerate() {
                let factor = if block > 0 && j < overlap {
                    0.5 - 0.5 * (std::f32::consts::PI * j as f32 / overlap as f32).cos()
                } else {
                    1.
                };
                let target = &mut result.frames[start + j][ch];
                *target += factor * (sample * peak - *target);
            }
            job.progress.store(
                ((ch * blocks + block + 1) * 98 / (blocks * clip.channels)) as u32,
                Relaxed,
            );
        }
    }
    if clip.channels == 1 {
        for frame in &mut result.frames {
            frame[1] = frame[0];
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_preserves_stft_boundaries() {
        let input: Vec<_> = (0..LENGTH)
            .map(|i| ((i * 17 % 521) as f32 / 521.) - 0.5)
            .collect();
        let output = transform(&input, |_| Ok(())).unwrap();
        assert!(input.iter().zip(output).all(|(&a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn resample_does_not_move_transients_across_chunks() {
        for rate in [16000, 44100, 48000, 96000] {
            let mut clip = Clip {
                rate,
                channels: 1,
                frames: vec![[0.; 2]; rate as usize * 9 + 17],
            };
            let indices = [45, rate as usize * 7, clip.frames.len() - 45];
            for i in indices {
                clip.frames[i] = [0.6; 2];
            }
            let out = process(&clip, &Job::default(), |_| Ok(())).unwrap();
            assert_eq!(clip.frames.len(), out.frames.len());
            assert_eq!(clip.rate, out.rate);
            for index in indices {
                let arrival = out.frames[index - 40..=index + 40]
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs()))
                    .unwrap();
                assert_eq!(arrival.0, 40, "{rate} Hz, frame {index}");
                assert!(arrival.1[0] > 0.2);
            }
        }
    }

    #[test]
    fn cancel_drops_partial_render() {
        let job = Job::default();
        let clip = Clip {
            rate: 16000,
            channels: 1,
            frames: vec![[0.1; 2]; 160000],
        };
        let err = process(&clip, &job, |_| {
            job.cancel();
            Ok(())
        })
        .err();
        assert_eq!(err.as_deref(), Some(CANCELLED));
        assert_eq!(job.progress.load(Relaxed), 0);
        assert!(clip.frames.iter().all(|f| *f == [0.1; 2]));
    }
}
