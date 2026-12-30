use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{Manager, State};
type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
pub struct Recorder {
    pub active: AtomicBool,
    beats: beats::Live,
    pub stop: AtomicBool,
    discard: AtomicBool,
    paused: AtomicBool,
    failed: AtomicBool,
    peak: AtomicU32,
    frames: AtomicU32,
    rate: AtomicU32,
    result: Mutex<(String, String)>,
}
pub type Mic = Arc<Recorder>;
pub fn folder(app: &tauri::AppHandle) -> Result<PathBuf> {
    Ok(app
        .path()
        .audio_dir()
        .map_err(|e| e.to_string())?
        .join("SEDIT"))
}
pub mod beats;
mod names;

fn original_timestamp(path: &Path) -> Option<i64> {
    path.file_name()?
        .to_str()?
        .strip_prefix("Take ")?
        .strip_suffix(".wav")?
        .parse()
        .ok()
}

fn take_timestamp(path: &Path) -> Option<i64> {
    original_timestamp(path).or_else(|| names::saved_timestamp(path))
}

fn audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "wav" | "mp3" | "flac"))
}

pub use names::rename_recording;

// Only recordings created in SEDIT's own dated or legacy folder may be discarded.
pub fn managed_take(root: &std::path::Path, path: &std::path::Path) -> bool {
    if take_timestamp(path).is_none() {
        return false;
    }
    if !std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return false;
    }
    let (Ok(root), Some(parent)) = (root.canonicalize(), path.parent()) else {
        return false;
    };
    let Ok(parent) = parent.canonicalize() else {
        return false;
    };
    parent == root
        || (parent.parent() == Some(root.as_path())
            && parent
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.len() == 10 && chrono::NaiveDate::parse_from_str(name, "%Y-%m-%d").is_ok()
                }))
}

pub fn discard_saved(root: &std::path::Path, path: &std::path::Path) -> Result<Vec<String>> {
    if !managed_take(root, path) {
        return Err("Only recordings saved by SEDIT can be discarded.".into());
    }
    let selected = path.canonicalize().map_err(|e| e.to_string())?;
    let mut takes: Vec<_> = library_in(root)?
        .into_iter()
        .flat_map(|group| group.files)
        .filter_map(|file| take_timestamp(std::path::Path::new(&file)).map(|stamp| (stamp, file)))
        .collect();
    // Use numeric capture timestamps across both daily folders and legacy root files.
    takes.sort_unstable();
    let index = takes
        .iter()
        .position(|(_, file)| {
            std::path::Path::new(file)
                .canonicalize()
                .is_ok_and(|candidate| candidate == selected)
        })
        .ok_or("Could not locate the selected recording in the library.")?;
    let neighbors = takes[..index]
        .iter()
        .rev()
        .chain(takes[index + 1..].iter())
        .map(|(_, file)| file.clone())
        .collect();
    std::fs::remove_file(path).map_err(|e| format!("Could not discard recording: {e}"))?;
    Ok(neighbors)
}

#[tauri::command]
pub async fn recent(app: tauri::AppHandle) -> Result<Vec<String>> {
    let dir = folder(&app)?;
    tauri::async_runtime::spawn_blocking(move || recent_in(&dir))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
pub struct RecordingFolder {
    date: Option<String>,
    files: Vec<String>,
}

#[tauri::command]
pub async fn recording_library(app: tauri::AppHandle) -> Result<Vec<RecordingFolder>> {
    let root = folder(&app)?;
    tauri::async_runtime::spawn_blocking(move || library_in(&root))
        .await
        .map_err(|e| e.to_string())?
}

fn audio_files(dir: &std::path::Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        let path = entry.path();
        if audio_file(&path) {
            files.push(path.to_string_lossy().into_owned());
        }
    }
    // Keep takes in capture order even when a custom name sorts differently.
    files.sort_unstable_by(|a, b| b.cmp(a));
    files.sort_by_cached_key(|file| std::cmp::Reverse(take_timestamp(Path::new(file))));
    Ok(files)
}

fn library_in(root: &std::path::Path) -> Result<Vec<RecordingFolder>> {
    if !root.exists() {
        return Ok(vec![]);
    }
    let mut groups = Vec::new();
    for entry in std::fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().map_err(|e| e.to_string())?.is_dir()
            && name.len() == 10
            && chrono::NaiveDate::parse_from_str(&name, "%Y-%m-%d").is_ok()
        {
            groups.push(RecordingFolder {
                date: Some(name),
                files: audio_files(&entry.path())?,
            });
        }
    }
    groups.sort_unstable_by(|a, b| b.date.cmp(&a.date));
    let older = audio_files(root)?;
    if !older.is_empty() {
        groups.push(RecordingFolder {
            date: None,
            files: older,
        });
    }
    Ok(groups)
}

fn recent_in(root: &std::path::Path) -> Result<Vec<String>> {
    let mut takes: Vec<_> = library_in(root)?
        .into_iter()
        .flat_map(|group| group.files)
        .filter_map(|path| take_timestamp(std::path::Path::new(&path)).map(|stamp| (stamp, path)))
        .collect();
    takes.sort_unstable_by(|a, b| b.cmp(a));
    Ok(takes.into_iter().take(20).map(|(_, path)| path).collect())
}

fn take_path(
    root: &std::path::Path,
    start: chrono::DateTime<impl chrono::TimeZone>,
) -> Result<PathBuf> {
    let folder = root.join(start.date_naive().to_string());
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Ok(folder.join(format!("Take {}.wav", start.timestamp_millis())))
}
#[tauri::command]
pub async fn inputs() -> Vec<String> {
    // Avoid probing every supported format, which opens audio units on macOS.
    tauri::async_runtime::spawn_blocking(|| {
        cpal::default_host()
            .devices()
            .map(|list| list.filter(usable).filter_map(|d| d.name().ok()).collect())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}
fn usable(device: &cpal::Device) -> bool {
    device
        .default_input_config()
        .is_ok_and(|c| c.channels() > 0 && c.sample_format() == cpal::SampleFormat::F32)
}
#[tauri::command]
pub fn meter(
    mic: State<Mic>,
    pause: Option<bool>,
    stop: Option<bool>,
    discard: Option<bool>,
) -> (bool, f64, f32, String, String, u32, i32) {
    if let Some(b) = pause {
        mic.paused.store(b, SeqCst)
    }
    if discard == Some(true) {
        let result = mic.result.lock().unwrap();
        if mic.active.load(SeqCst) && result.0.is_empty() {
            mic.discard.store(true, SeqCst);
            mic.stop.store(true, SeqCst);
        }
    }
    if stop == Some(true) {
        mic.stop.store(true, SeqCst)
    }
    let active = mic.active.load(SeqCst);
    let (path, err) = mic.result.lock().unwrap().clone();
    (
        active,
        mic.frames.load(SeqCst) as f64 / mic.rate.load(SeqCst).max(1) as f64,
        f32::from_bits(mic.peak.swap(0, SeqCst)),
        path,
        err,
        mic.rate.load(SeqCst),
        mic.beats.beat.load(SeqCst),
    )
}
fn begin(mic: &Mic) -> Result<()> {
    if mic.active.swap(true, SeqCst) {
        return Err("Already recording.".into());
    }
    mic.stop.store(false, SeqCst);
    mic.discard.store(false, SeqCst);
    mic.paused.store(false, SeqCst);
    mic.failed.store(false, SeqCst);
    mic.peak.store(0, SeqCst);
    mic.frames.store(0, SeqCst);
    mic.beats.received.store(0, SeqCst);
    mic.beats.beat.store(0, SeqCst);
    mic.rate.store(0, SeqCst);
    *mic.result.lock().unwrap() = Default::default();
    Ok(())
}
#[tauri::command]
pub async fn record(
    app: tauri::AppHandle,
    mic: State<'_, Mic>,
    device: String,
    requested_rate: Option<u32>,
    groove: Option<beats::Groove>,
    drum_volume: Option<u32>,
) -> Result<()> {
    if groove.is_some_and(|g| !g.valid()) {
        return Err("Choose a tempo between 50 and 200 BPM.".into());
    }
    begin(&mic)?;
    mic.beats
        .volume
        .store(drum_volume.unwrap_or(35).min(100), SeqCst);
    let state = mic.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        capture(&state, device, folder(&app)?, requested_rate, groove)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|x| x);
    if let Err(e) = &result {
        mic.result.lock().unwrap().1 = e.clone()
    }
    mic.active.store(false, SeqCst);
    result
}
fn capture(
    mic: &Mic,
    device: String,
    dir: PathBuf,
    requested_rate: Option<u32>,
    groove: Option<beats::Groove>,
) -> Result<()> {
    let ((stream, rx, rate), channels) = open_input(mic, device, requested_rate)?;
    mic.rate.store(rate, SeqCst);
    let path = take_path(&dir, chrono::Local::now())?;
    beats::during_take(mic, &path, groove, || {
        drain(mic, path.clone(), rate, channels, rx, stream)
    })
}

fn open_input(
    mic: &Mic,
    device: String,
    requested_rate: Option<u32>,
) -> Result<(StartedInput, usize)> {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn microphone_allowed() -> bool;
        }
        // The native helper waits on a worker, never the main or audio thread.
        if !unsafe { microphone_allowed() } {
            return Err("Allow SEDIT in System Settings → Privacy & Security → Microphone, then reopen SEDIT.".into());
        }
    }
    let host = cpal::default_host();
    let input = if device.is_empty() {
        host.default_input_device()
    } else {
        host.devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().ok().as_ref() == Some(&device) && usable(d))
    }
    .ok_or("Microphone unavailable. Choose another input.")?;
    let config = input.default_input_config().map_err(|e| e.to_string())?;
    if config.sample_format() != cpal::SampleFormat::F32 {
        return Err("Choose a Mac input supporting floating-point audio.".into());
    }
    let native_rate = config.sample_rate().0;
    let stride = config.channels() as usize;
    let channels = stride.min(2);
    let config: cpal::StreamConfig = config.into();
    // CPAL verifies nominal rates when opening the selected device. Avoid probing
    // every supported configuration, which can stall on some macOS devices.
    let ((stream, rx, rate), _) = open_preferred_rate(requested_rate, native_rate, |rate| {
        mic.failed.store(false, SeqCst);
        mic.peak.store(0, SeqCst);
        let mut attempt = config.clone();
        attempt.sample_rate = cpal::SampleRate(rate);
        start_input(mic, &input, &attempt)
    })?;
    Ok(((stream, rx, rate), channels))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicReport {
    rate: u32,
    room_db: Option<f32>,
    peak_db: Option<f32>,
    contrast_db: Option<f32>,
}

#[derive(Default)]
struct MicLevels {
    room: f64,
    performance: f64,
    peak: f32,
}

impl MicLevels {
    fn add(&mut self, frame: [f32; 2], quiet: bool) {
        let peak = frame[0].abs().max(frame[1].abs());
        self.peak = self.peak.max(peak);
        let energy = (frame[0] as f64).powi(2) + (frame[1] as f64).powi(2);
        if quiet {
            self.room += energy;
        } else {
            self.performance += energy;
        }
    }
    fn report(self, rate: u32) -> MicReport {
        let rms_db = |energy: f64, seconds: f64| {
            (energy > 0.).then(|| (10. * (energy / (2. * seconds * rate as f64)).log10()) as f32)
        };
        let room_db = rms_db(self.room, 2.);
        let contrast_db = rms_db(self.performance, 3.)
            .zip(room_db)
            .map(|(a, b)| a - b);
        MicReport {
            rate,
            room_db,
            peak_db: (self.peak > 0.).then(|| 20. * self.peak.log10()),
            contrast_db,
        }
    }
}

// Only keep aggregate levels. Skip the startup buffer while the device settles.
#[tauri::command]
pub async fn mic_check(
    mic: State<'_, Mic>,
    device: String,
    requested_rate: Option<u32>,
) -> Result<MicReport> {
    begin(&mic)?;
    let state = mic.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let ((_stream, mut rx, rate), _) = open_input(&state, device, requested_rate)?;
        for _ in 0..rx.slots() {
            let _ = rx.pop();
        }
        state.peak.store(0, SeqCst);
        state.rate.store(rate, SeqCst);
        let mut levels = MicLevels::default();
        let mut count = 0;
        let started = std::time::Instant::now();
        while count < 5 * rate {
            if state.stop.load(SeqCst) {
                return Err("Mic check cancelled.".into());
            }
            if state.failed.load(SeqCst) || started.elapsed() > Duration::from_secs(8) {
                return Err("Microphone interrupted. Check your input and try again.".into());
            }
            while count < 5 * rate {
                let Ok(frame) = rx.pop() else { break };
                levels.add(frame, count < 2 * rate);
                count += 1;
            }
            state.frames.store(count, SeqCst);
            thread::sleep(Duration::from_millis(10));
        }
        Ok(levels.report(rate))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|x| x);
    mic.active.store(false, SeqCst);
    result
}

fn open_preferred_rate<T>(
    requested_rate: Option<u32>,
    native_rate: u32,
    mut open: impl FnMut(u32) -> Result<T>,
) -> Result<(T, u32)> {
    let preferred = requested_rate.unwrap_or(native_rate);
    if !matches!(preferred, 16000 | 44100 | 48000 | 96000) && preferred != native_rate {
        return Err("Choose a supported sample rate option.".into());
    }
    match open(preferred) {
        Ok(stream) => Ok((stream, preferred)),
        Err(_) if preferred != native_rate => open(native_rate).map(|stream| (stream, native_rate)),
        Err(error) => Err(error),
    }
}

// Core Audio can deliver frames at a different rate than the stream configuration
// after switching a Bluetooth headset between listening and microphone modes.
const RATE_WINDOW: Duration = Duration::from_secs(1);
const RATE_TIMEOUT: Duration = Duration::from_secs(4);
const COMMON_SAMPLE_RATES: [u32; 12] = [
    8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 192000,
];

fn identify_rate(frames: usize, elapsed: Duration, configured: u32) -> Option<u32> {
    let measured = frames as f64 / elapsed.as_secs_f64();
    COMMON_SAMPLE_RATES
        .into_iter()
        .chain([configured])
        .filter(|&rate| rate > 0 && (measured - rate as f64).abs() <= rate as f64 * 0.03)
        .min_by(|a, b| {
            (measured - *a as f64)
                .abs()
                .total_cmp(&(measured - *b as f64).abs())
        })
}

#[derive(Default)]
struct RateProbe {
    start: Option<cpal::StreamInstant>,
    frames: usize,
}

impl RateProbe {
    fn observe(
        &mut self,
        timestamp: cpal::StreamInstant,
        frames: usize,
        configured: u32,
    ) -> Option<u32> {
        let start = *self.start.get_or_insert(timestamp);
        // The interval ends at the start of this callback. Only frames received
        // before this callback belong to the measurement.
        let rate = timestamp
            .duration_since(&start)
            .filter(|&elapsed| elapsed >= RATE_WINDOW)
            .and_then(|elapsed| identify_rate(self.frames, elapsed, configured));
        if rate.is_some() {
            self.start = Some(timestamp);
            self.frames = 0;
        }
        self.frames += frames;
        rate
    }
}

type StartedInput = (cpal::Stream, rtrb::Consumer<[f32; 2]>, u32);

fn start_input(
    mic: &Mic,
    input: &cpal::Device,
    config: &cpal::StreamConfig,
) -> Result<StartedInput> {
    let stride = config.channels as usize;
    let nominal_rate = config.sample_rate.0;
    // Retain the audio received while the callback clock is being measured.
    // The buffer must hold a higher hardware rate even when the driver reports 16 kHz.
    let capacity = nominal_rate.max(192000) as usize * 5;
    let (mut tx, rx) = rtrb::RingBuffer::new(capacity);
    let p = mic.clone();
    let fail = mic.clone();
    let verified_rate = Arc::new(AtomicU32::new(0));
    let callback_rate = verified_rate.clone();
    let mut probe = RateProbe::default();
    let mut last_verified = 0;
    let mut mismatched_windows = 0;
    let stream = input
        .build_input_stream(
            config,
            move |data: &[f32], info| {
                if let Some(rate) =
                    probe.observe(info.timestamp().callback, data.len() / stride, nominal_rate)
                {
                    if last_verified == 0 {
                        last_verified = rate;
                        callback_rate.store(rate, SeqCst);
                    } else if rate == last_verified {
                        mismatched_windows = 0;
                    } else {
                        mismatched_windows += 1;
                        if mismatched_windows >= 2 {
                            p.failed.store(true, SeqCst);
                        }
                    }
                }
                accept(&p, &mut tx, stride, data);
            },
            move |_| fail.failed.store(true, SeqCst),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    while started.elapsed() < RATE_TIMEOUT {
        if mic.failed.load(SeqCst) {
            return Err("Audio input was interrupted while checking its sample rate.".into());
        }
        if mic.stop.load(SeqCst) {
            return Err("Recording stopped before the input rate was verified.".into());
        }
        let rate = verified_rate.load(SeqCst);
        if rate > 0 {
            return Ok((stream, rx, rate));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err("Could not verify the microphone's actual sample rate. Try another input.".into())
}

fn accept(p: &Recorder, tx: &mut rtrb::Producer<[f32; 2]>, stride: usize, data: &[f32]) {
    let channels = stride.min(2);
    if p.paused.load(SeqCst) || p.stop.load(SeqCst) {
        return;
    }
    let mut peak = 0f32;
    let mut accepted = 0;
    for frame in data.chunks_exact(stride) {
        let pair = [frame[0], frame[channels - 1]];
        peak = peak.max(pair[0].abs()).max(pair[1].abs());
        if tx.push(pair).is_err() {
            p.failed.store(true, SeqCst);
            break;
        }
        accepted += 1;
    }
    p.beats.received.fetch_add(accepted, SeqCst);
    p.peak.fetch_max(peak.to_bits(), SeqCst);
}
fn drain<T>(
    mic: &Mic,
    path: PathBuf,
    rate: u32,
    channels: usize,
    mut rx: rtrb::Consumer<[f32; 2]>,
    stream: T,
) -> Result<()> {
    let mut stream = Some(stream);
    let mut file = writer(&path, rate, channels)?;
    let mut count = 0u32;
    let mut last_flush = 0;
    let mut last_input = std::time::Instant::now();
    loop {
        if mic.paused.load(SeqCst) {
            last_input = std::time::Instant::now()
        }
        if last_input.elapsed() > Duration::from_secs(5) {
            mic.failed.store(true, SeqCst)
        }
        if mic.stop.load(SeqCst) || mic.failed.load(SeqCst) || count >= 32_000_000 {
            stream.take();
        }
        let before = count;
        while count < 32_000_000 {
            let Ok(frame) = rx.pop() else { break };
            write_frame(&mut file, frame, channels)?;
            count += 1;
        }
        if count > before {
            last_input = std::time::Instant::now()
        }
        mic.frames.store(count, SeqCst);
        if count - last_flush >= rate {
            file.flush().map_err(|e| e.to_string())?;
            last_flush = count;
        }
        if stream.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    file.finalize().map_err(|e| e.to_string())?;
    let mut result = mic.result.lock().unwrap();
    if mic.discard.load(SeqCst) {
        std::fs::remove_file(&path).map_err(|e| format!("Could not discard recording: {e}"))?;
        return Ok(());
    }
    if count == 0 {
        let _ = std::fs::remove_file(path);
        return Err("No audio received. Check your microphone and try again.".into());
    }
    result.0 = path.to_string_lossy().into_owned();
    if mic.failed.load(SeqCst) {
        return Err(
            "Input interrupted or its sample rate changed. The captured audio was saved.".into(),
        );
    }
    if count >= 32_000_000 {
        return Err("Take saved at the recording length limit.".into());
    }
    Ok(())
}
type Writer = hound::WavWriter<std::io::BufWriter<std::fs::File>>;
fn writer(path: &std::path::Path, rate: u32, channels: usize) -> Result<Writer> {
    let out = std::fs::File::create_new(path).map_err(|e| format!("Choose a new filename. {e}"))?;
    hound::WavWriter::new(
        std::io::BufWriter::new(out),
        hound::WavSpec {
            channels: channels as u16,
            sample_rate: rate,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .map_err(|e| e.to_string())
}
fn write_frame(out: &mut Writer, frame: [f32; 2], channels: usize) -> Result<()> {
    for x in &frame[..channels] {
        out.write_sample((x.clamp(-1., 1.) * 8388607.).round() as i32)
            .map_err(|e| e.to_string())?
    }
    Ok(())
}
pub fn export(path: &std::path::Path, clip: &crate::Clip) -> Result<()> {
    export_mix(path, clip, None, 0)
}
pub fn export_mix(
    path: &Path,
    clip: &crate::Clip,
    track: Option<&beats::Track>,
    volume: u32,
) -> Result<()> {
    let mut out = writer(path, clip.rate, clip.channels)?;
    let gain = volume.min(100) as f32 / 100.;
    for (i, frame) in clip.frames.iter().enumerate() {
        let drums = track.map_or(0., |t| t.sample(i) * gain);
        write_frame(&mut out, frame.map(|x| beats::mix(x, drums)), clip.channels)?
    }
    out.finalize().map_err(|e| e.to_string())
}
#[test]
fn paused_samples_are_skipped_and_stop_saves_the_tail() {
    let mic = Mic::default();
    let (mut tx, rx) = rtrb::RingBuffer::new(96000);
    let path = std::env::temp_dir().join(format!("capture-test-{}.wav", std::process::id()));
    accept(&mic, &mut tx, 1, &vec![0.1; 24000]);
    mic.paused.store(true, SeqCst);
    accept(&mic, &mut tx, 1, &[1.; 128]);
    mic.paused.store(false, SeqCst);
    accept(&mic, &mut tx, 1, &vec![-0.6; 24032]);
    assert_eq!(f32::from_bits(mic.peak.load(SeqCst)), 0.6);
    mic.stop.store(true, SeqCst);
    accept(&mic, &mut tx, 1, &[1.; 128]);
    drain(&mic, path.clone(), 48000, 1, rx, tx).unwrap();
    let audio = crate::audio::decode(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(audio.frames.len(), 48032);
    assert!((audio.frames[23999][0] - 0.1).abs() < 0.0001);
    assert!((audio.frames[24000][0] + 0.6).abs() < 0.0001);
}

#[test]
fn takes_follow_local_midnight_and_include_legacy_files() {
    use chrono::{DateTime, Duration};
    let root = std::env::temp_dir().join(format!(
        "sedit-calendar-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    std::fs::create_dir(&root).unwrap();
    let t = DateTime::parse_from_rfc3339("2026-12-20T23:59:58+05:30").unwrap();
    let first = take_path(&root, t).unwrap();
    let second = take_path(&root, t + Duration::seconds(1)).unwrap();
    let next = take_path(&root, t + Duration::seconds(2)).unwrap();
    assert_eq!(first.parent().unwrap(), root.join("2026-12-20"));
    assert_eq!(first.parent(), second.parent());
    assert_eq!(next.parent().unwrap(), root.join("2026-12-21"));
    let old = root.join("Take 1700000000000.wav");
    let files = [next, second, first, old];
    for f in &files {
        std::fs::File::create_new(f).unwrap();
    }
    assert_eq!(
        recent_in(&root).unwrap(),
        files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn discard_removes_only_the_current_take() {
    let root = std::env::temp_dir().join(format!(
        "sedit-discard-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    std::fs::create_dir(&root).unwrap();
    let existing = root.join("Take 1000.wav");
    std::fs::write(&existing, b"previous take").unwrap();

    for paused in [false, true] {
        let mic = Mic::default();
        let (mut tx, rx) = rtrb::RingBuffer::new(48000);
        let path = root.join("Take 2000.wav");
        accept(&mic, &mut tx, 1, &[0.5; 128]);
        mic.paused.store(paused, SeqCst);
        mic.discard.store(true, SeqCst);
        mic.stop.store(true, SeqCst);
        drain(&mic, path.clone(), 48000, 1, rx, tx).unwrap();
        assert!(!path.exists());
        assert!(mic.result.lock().unwrap().0.is_empty());
        assert_eq!(std::fs::read(&existing).unwrap(), b"previous take");
        assert_eq!(recent_in(&root).unwrap().len(), 1);
    }
    std::fs::remove_file(existing).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn discard_saved_accepts_managed_takes_and_rejects_other_files() {
    let root = std::env::temp_dir().join(format!(
        "sedit-review-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let library = root.join("SEDIT");
    let day = library.join("2026-12-20");
    std::fs::create_dir_all(&day).unwrap();
    let take = day.join("Take 1000.wav");
    let legacy = library.join("Take 2000.wav");
    let imported = day.join("song.wav");
    let outside = root.join("Take 3000.wav");
    for path in [&take, &legacy, &imported, &outside] {
        std::fs::write(path, b"audio").unwrap();
    }
    assert!(discard_saved(&library, &outside).is_err());
    assert!(discard_saved(&library, &imported).is_err());
    discard_saved(&library, &take).unwrap();
    assert!(!take.exists());
    assert!(legacy.exists());
    discard_saved(&library, &legacy).unwrap();
    assert!(outside.exists());
    assert!(imported.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn library_lists_all_supported_audio_in_date_folders_and_root() {
    let root = std::env::temp_dir().join(format!(
        "sedit-library-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let today = root.join("2026-12-20");
    let yesterday = root.join("2026-12-19");
    let unrelated = root.join("other");
    for dir in [&today, &yesterday, &unrelated] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for i in 0..25 {
        std::fs::write(today.join(format!("Take {i:04}.wav")), []).unwrap();
    }
    std::fs::write(today.join("guitar.MP3"), []).unwrap();
    std::fs::write(today.join("notes.txt"), []).unwrap();
    std::fs::write(yesterday.join("song.flac"), []).unwrap();
    std::fs::write(unrelated.join("hidden.wav"), []).unwrap();
    std::fs::write(root.join("Take 0000.wav"), []).unwrap();
    let groups = library_in(&root).unwrap();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].date.as_deref(), Some("2026-12-20"));
    assert_eq!(groups[0].files.len(), 26);
    assert_eq!(groups[1].date.as_deref(), Some("2026-12-19"));
    assert_eq!(groups[1].files.len(), 1);
    assert_eq!(groups[2].date, None);
    assert_eq!(groups[2].files.len(), 1);
    assert_eq!(recent_in(&root).unwrap().len(), 20);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn discard_selects_previous_across_dates_and_falls_forward_at_oldest() {
    let root = std::env::temp_dir().join(format!(
        "sedit-neighbors-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let today = root.join("2026-12-20");
    let yesterday = root.join("2026-12-19");
    let gap = root.join("2026-12-18");
    for dir in [&today, &yesterday, &gap] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let files = [
        root.join("Take 99.wav"),
        yesterday.join("Take 100.wav"),
        yesterday.join("Take 110.wav"),
        today.join("Take 120.wav"),
        today.join("Take 130.wav"),
    ];
    for file in &files {
        std::fs::write(file, []).unwrap();
    }
    std::fs::write(today.join("import.wav"), []).unwrap();
    let names = |indices: &[usize]| {
        indices
            .iter()
            .map(|&i| files[i].to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        discard_saved(&root, &files[4]).unwrap(),
        names(&[3, 2, 1, 0])
    );
    assert_eq!(discard_saved(&root, &files[3]).unwrap(), names(&[2, 1, 0]));
    assert_eq!(discard_saved(&root, &files[1]).unwrap(), names(&[0, 2]));
    assert_eq!(discard_saved(&root, &files[0]).unwrap(), names(&[2]));
    assert!(discard_saved(&root, &files[2]).unwrap().is_empty());
    assert!(today.join("import.wav").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn preferred_sample_rate_falls_back_only_when_needed() {
    let mut attempted = Vec::new();
    let result = open_preferred_rate(Some(48000), 16000, |rate| {
        attempted.push(rate);
        if rate == 48000 {
            Err("unsupported".into())
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(result.1, 16000);
    assert_eq!(attempted, [48000, 16000]);
    assert_eq!(
        open_preferred_rate(Some(48000), 16000, |_| Ok(()))
            .unwrap()
            .1,
        48000
    );
    assert_eq!(
        open_preferred_rate(None, 44100, |_| Ok(())).unwrap().1,
        44100
    );
    assert!(
        open_preferred_rate(Some(96000), 16000, |_| Err::<(), _>("unavailable".into())).is_err()
    );
    assert!(open_preferred_rate(Some(99999), 16000, |_| Ok(())).is_err());
}

#[test]
fn recording_wav_contains_the_actual_sample_rate() {
    for rate in [16000, 44100, 48000, 96000] {
        let mic = Mic::default();
        let (mut tx, rx) = rtrb::RingBuffer::new(rate as usize);
        let path =
            std::env::temp_dir().join(format!("sedit-rate-{}-{rate}.wav", std::process::id()));
        accept(&mic, &mut tx, 1, &vec![0.1; rate as usize]);
        mic.stop.store(true, SeqCst);
        drain(&mic, path.clone(), rate, 1, rx, tx).unwrap();
        let clip = crate::audio::decode(&path).unwrap();
        assert_eq!(clip.rate, rate);
        assert_eq!(clip.frames.len(), rate as usize);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn measured_input_rate_overrides_a_wrong_nominal_rate() {
    assert_eq!(
        identify_rate(48000, Duration::from_secs(1), 16000),
        Some(48000)
    );
    assert_eq!(
        identify_rate(48000 * 3, Duration::from_secs(3), 16000),
        Some(48000)
    );
    assert_eq!(
        identify_rate(16000, Duration::from_secs(1), 48000),
        Some(16000)
    );
    assert_eq!(
        identify_rate(44100, Duration::from_secs(1), 48000),
        Some(44100)
    );
    assert_eq!(
        identify_rate(22000, Duration::from_millis(500), 48000),
        Some(44100)
    );
    assert_eq!(identify_rate(40000, Duration::from_secs(1), 16000), None);
}

#[test]
fn fallback_with_48_khz_frames_produces_a_one_second_wav() {
    let measured = identify_rate(48000, Duration::from_secs(1), 16000).unwrap();
    let mic = Mic::default();
    let (mut tx, rx) = rtrb::RingBuffer::new(48000);
    let path = std::env::temp_dir().join(format!("sedit-rate-mismatch-{}.wav", std::process::id()));
    accept(&mic, &mut tx, 1, &vec![0.1; 48000]);
    mic.stop.store(true, SeqCst);
    drain(&mic, path.clone(), measured, 1, rx, tx).unwrap();
    let clip = crate::audio::decode(&path).unwrap();
    assert_eq!(clip.rate, 48000);
    assert_eq!(clip.frames.len() as f64 / clip.rate as f64, 1.);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn mic_check_compares_rms_and_handles_silence() {
    let silence = MicLevels::default().report(16000);
    assert!(silence.peak_db.is_none() && silence.contrast_db.is_none());
    let mut levels = MicLevels::default();
    for t in 0..80000 {
        levels.add([if t < 32000 { 0.001 } else { 0.1 }; 2], t < 32000);
    }
    let r = levels.report(16000);
    assert!((r.contrast_db.unwrap() - 40.).abs() < 0.01);
    assert!((r.peak_db.unwrap() + 20.).abs() < 0.01);
    assert!((r.room_db.unwrap() + 60.).abs() < 0.01);
}
