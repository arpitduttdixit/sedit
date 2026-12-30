//! A live, sample-clocked drum machine. Only the performance instructions are
//! attached to the raw WAV. Playback and export evaluate the same drum part.
use super::{Mic, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};

const DRUMS: &std::ffi::CStr = c"com.sedit.desktop.drums-v1";
const MAX_REGIONS: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    // Each bit selects one sixteenth note, starting at the least significant bit.
    Steps([u16; 5]),
    // Earlier takes store one of these three names. Keep their original sound.
    Pop,
    Rock,
    Dance,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Groove {
    bpm: u32,
    pattern: Pattern,
}
impl Groove {
    pub(super) fn valid(self) -> bool {
        (50..=200).contains(&self.bpm)
    }
}

#[derive(Serialize, Deserialize, Debug)]
struct Region {
    start: u32,
    end: u32,
    groove: Groove,
}

// Precompute a short kick, snare, hat, clap and tom away from the audio thread.
// The kit is deterministic, including the snare noise, at every output rate.
struct Kit {
    rate: u64,
    hits: Vec<[f32; 5]>,
}
impl Kit {
    fn new(rate: u32) -> Self {
        use std::f32::consts::TAU;
        let mut seed = 0x916ca03du32;
        let mut last = 0.0;
        let hits = (0..rate * 3 / 10)
            .map(|i| {
                let t = i as f32 / rate as f32;
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = seed as i32 as f32 / i32::MAX as f32;
                let high = noise - last;
                last = noise;
                let attack = (t * 1250.).min(1.) * ((0.3 - t) * 120.).clamp(0., 1.);
                let kick =
                    (TAU * (53. * t + 2.2 * (1. - (-60. * t).exp()))).sin() * (-16. * t).exp();
                let snare = 0.36 * (TAU * 181. * t).sin() * (-32. * t).exp()
                    + 0.51 * noise * (-21. * t).exp();
                let hat = 0.18 * high * (-66. * t).exp();
                let slap = (0..3)
                    .map(|n| t - n as f32 * 0.011)
                    .filter(|&time| time >= 0.)
                    .map(|time| (-165. * time).exp())
                    .sum::<f32>();
                let clap = (noise + 0.22 * high) * (0.42 * slap + 0.18 * (-24. * t).exp());
                let tom = (TAU * (108. * t + 1.2 * (1. - (-45. * t).exp()))).sin()
                    + 0.28 * (TAU * 174. * t).sin();
                [
                    0.78 * kick * attack,
                    snare * attack,
                    hat * attack,
                    clap * attack,
                    0.54 * tom * (-13. * t).exp() * attack,
                ]
            })
            .collect();
        Self {
            rate: rate as u64,
            hits,
        }
    }

    fn sample(&self, groove: Groove, frame: u64) -> f32 {
        // Compute phase from the absolute sample index to avoid rounding drift.
        let speed = groove.bpm as u64 * 4;
        let unit = self.rate * 60;
        let phase = frame * speed;
        let step = phase / unit;
        let age = phase % unit;
        let mut sum = 0.;
        // At 200 BPM, a 300 ms tail can overlap three later sixteenths.
        for back in 0..=step.min(3) {
            let Some(hit) = self.hits.get(((age + back * unit) / speed) as usize) else {
                break;
            };
            let slot = (step - back) % 16;
            match groove.pattern {
                Pattern::Steps(rows) => {
                    for (&mask, &sample) in rows.iter().zip(hit) {
                        if mask & (1 << slot) != 0 {
                            sum += sample;
                        }
                    }
                }
                legacy if slot % 2 == 0 => {
                    let eighth = slot / 2;
                    let bass = match legacy {
                        Pattern::Pop => matches!(eighth, 0 | 4),
                        Pattern::Rock => matches!(eighth, 0 | 3 | 4 | 5),
                        _ => eighth % 2 == 0,
                    };
                    if bass {
                        sum += hit[0];
                    }
                    if matches!(eighth, 2 | 6) {
                        sum += hit[1];
                    }
                    let accent = (eighth % 2 == 0) != matches!(legacy, Pattern::Dance);
                    sum += if accent { hit[2] } else { 0.54 * hit[2] };
                }
                _ => {}
            }
        }
        sum.clamp(-1., 1.)
    }
}

pub struct Track {
    regions: Vec<Region>,
    offset: u32,
    kit: Kit,
}
impl Track {
    pub fn load(file: &Path, rate: u32, start: f64, len: usize) -> Option<Self> {
        if !(8000..=384000).contains(&rate) {
            return None;
        }
        let data = super::names::read_attribute(file, DRUMS, 32_768)?;
        let mut regions: Vec<Region> = serde_json::from_slice(&data).ok()?;
        let offset = (start * rate as f64).round() as u32;
        let mut last = 0;
        if regions.len() > MAX_REGIONS {
            return None;
        }
        for r in &regions {
            if !r.groove.valid() || r.start < last || r.start >= r.end || r.end > 32_000_000 {
                return None;
            }
            last = r.end;
        }
        regions.retain(|r| r.end > offset && r.start < offset.saturating_add(len as u32));
        if regions.is_empty() {
            return None;
        }
        Some(Self {
            regions,
            offset,
            kit: Kit::new(rate),
        })
    }

    pub fn sample(&self, index: usize) -> f32 {
        let frame = self.offset + index as u32;
        let i = self.regions.partition_point(|r| r.end <= frame);
        let Some(r) = self.regions.get(i) else {
            return 0.;
        };
        if frame < r.start {
            return 0.;
        }
        let fade = ((r.end - frame) as f32 * 200. / self.kit.rate as f32).min(1.);
        self.kit.sample(r.groove, (frame - r.start) as u64) * fade
    }
}

// Leave normal levels unchanged. Round overloads toward full scale instead of
// hard clipping a mixed voice and kick. Bypass is always sample-transparent.
pub fn mix(dry: f32, drums: f32) -> f32 {
    let x = dry + drums;
    if drums == 0. || x.abs() <= 0.9 {
        return x;
    }
    x.signum() * (1. - 0.1 / (1. + 10. * (x.abs() - 0.9)))
}

#[derive(Default)]
pub struct Live {
    commands: Mutex<Option<mpsc::Sender<Option<Groove>>>>,
    pub received: AtomicU32,
    // 0 stopped, 1–16 sixteenths, 17 starting, -1 output error, -2 region limit.
    pub beat: AtomicI32,
    pub(super) volume: AtomicU32,
}

#[tauri::command]
pub fn monitor_beats(
    mic: tauri::State<Mic>,
    groove: Option<Groove>,
    volume: u32,
    change: bool,
) -> Result<()> {
    if volume > 100 || groove.is_some_and(|g| !g.valid()) {
        return Err("Check drum tempo and level.".into());
    }
    let guard = mic.beats.commands.lock().unwrap();
    let tx = guard
        .as_ref()
        .ok_or("Start recording before starting the drums.")?;
    mic.beats.volume.store(volume, SeqCst);
    if change {
        tx.send(groove)
            .map_err(|_| "Recording has ended.".to_string())?;
    }
    Ok(())
}

// A preview owns only an output clock. No input stream, file or take is opened.
// The worker exits when Tauri drops the last command sender.
pub struct Preview {
    clock: Mic,
    tx: mpsc::Sender<Option<Groove>>,
}
impl Default for Preview {
    fn default() -> Self {
        let clock = Mic::default();
        let (tx, rx) = mpsc::channel();
        let state = clock.clone();
        thread::spawn(move || monitor(&state, rx, true));
        Self { clock, tx }
    }
}
#[tauri::command]
pub fn preview_beats(
    preview: tauri::State<Preview>,
    groove: Option<Groove>,
    volume: u32,
) -> Result<()> {
    if volume > 100 || groove.is_some_and(|g| !g.valid()) {
        return Err("Check drum tempo and level.".into());
    }
    preview.clock.beats.volume.store(volume, SeqCst);
    preview
        .tx
        .send(groove)
        .map_err(|_| "Could not preview drums.".to_string())
}
#[tauri::command]
pub fn preview_step(preview: tauri::State<Preview>) -> i32 {
    preview.clock.beats.beat.load(SeqCst)
}

struct Voice {
    kit: Kit,
    groove: Groove,
    frame: u64,
    gain: f32,
}

impl Voice {
    fn update(&mut self, next: Groove) {
        // Keep the current musical position when adjusting tempo during preview.
        self.frame = (self.frame * self.groove.bpm as u64).div_ceil(next.bpm as u64);
        self.groove = next;
    }

    fn render(&mut self, state: &Mic, start: &AtomicU32, channels: usize, out: &mut [f32]) {
        out.fill(0.);
        if state.paused.load(SeqCst) || state.stop.load(SeqCst) || state.failed.load(SeqCst) {
            return;
        }
        if self.frame == 0 {
            start.store(state.beats.received.load(SeqCst), SeqCst);
        }
        let target = state.beats.volume.load(SeqCst) as f32 / 100.;
        let slew = 200. / self.kit.rate as f32;
        state.beats.beat.store(
            1 + ((self.frame * self.groove.bpm as u64 / (15 * self.kit.rate)) % 16) as i32,
            SeqCst,
        );
        for samples in out.chunks_exact_mut(channels) {
            self.gain += (target - self.gain).clamp(-slew, slew);
            samples[..channels.min(2)].fill(self.kit.sample(self.groove, self.frame) * self.gain);
            self.frame += 1;
        }
    }
}

struct Output {
    stream: cpal::Stream,
    edits: rtrb::Producer<Groove>,
    groove: Groove,
    first: Arc<AtomicU32>,
    failed: Arc<AtomicBool>,
}

impl Output {
    fn open(mic: &Mic, groove: Groove) -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        let rate = config.sample_rate().0;
        let channels = config.channels() as usize;
        if channels == 0
            || config.sample_format() != cpal::SampleFormat::F32
            || !(8000..=384000).contains(&rate)
        {
            return None;
        }
        let kit = Kit::new(rate);
        let first = Arc::new(AtomicU32::new(u32::MAX));
        let failed = Arc::new(AtomicBool::new(false));
        let start = first.clone();
        let error = failed.clone();
        let state = mic.clone();
        let mut voice = Voice {
            kit,
            groove,
            frame: 0,
            gain: 0.,
        };
        let (edits, mut changes) = rtrb::RingBuffer::new(128);
        let stream = device
            .build_output_stream(
                &config.into(),
                move |out: &mut [f32], _| {
                    while let Ok(next) = changes.pop() {
                        voice.update(next);
                    }
                    voice.render(&state, &start, channels, out);
                },
                move |_| error.store(true, SeqCst),
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Self {
            stream,
            edits,
            groove,
            first,
            failed,
        })
    }

    fn finish(self, mic: &Mic, regions: &mut Vec<Region>) {
        let end = mic.beats.received.load(SeqCst).min(32_000_000);
        drop(self.stream);
        let start = self.first.load(SeqCst);
        if start < end {
            regions.push(Region {
                start,
                end,
                groove: self.groove,
            });
        }
        mic.beats.beat.store(0, SeqCst);
    }
}

fn monitor(mic: &Mic, rx: mpsc::Receiver<Option<Groove>>, preview: bool) -> Vec<Region> {
    let mut regions = Vec::new();
    let mut output: Option<Output> = None;
    loop {
        let request = if output.is_some() {
            rx.recv_timeout(Duration::from_millis(30))
        } else {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        let failure = output.as_ref().is_some_and(|o| o.failed.load(SeqCst));
        if !failure && matches!(request, Err(mpsc::RecvTimeoutError::Timeout)) {
            continue;
        }
        if preview && !failure {
            if let (Some(out), Ok(Some(next))) = (&mut output, &request) {
                // Preview edits can cross the audio callback boundary without
                // rebuilding the device or creating any recorded regions.
                if out.edits.push(*next).is_ok() {
                    continue;
                }
            }
        }
        if let Some(out) = output.take() {
            if !preview {
                out.finish(mic, &mut regions);
            }
        }
        if matches!(request, Err(mpsc::RecvTimeoutError::Disconnected)) {
            break;
        }
        if let Ok(Some(groove)) = request {
            if regions.len() >= MAX_REGIONS {
                mic.beats.beat.store(-2, SeqCst);
                continue;
            }
            if !mic.stop.load(SeqCst) {
                mic.beats.beat.store(17, SeqCst);
                output = Output::open(mic, groove);
            }
            if output.is_none() {
                mic.beats.beat.store(-1, SeqCst);
            }
        } else {
            mic.beats.beat.store(if failure { -1 } else { 0 }, SeqCst);
        }
    }
    regions
}

pub fn during_take(
    mic: &Mic,
    path: &Path,
    initial: Option<Groove>,
    record: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // Disconnect the monitor even when the capture worker unwinds.
    struct Disconnect<'a>(&'a Live);
    impl Drop for Disconnect<'_> {
        fn drop(&mut self) {
            self.0.commands.lock().unwrap().take();
        }
    }
    let (tx, rx) = mpsc::channel();
    let (result, regions) = thread::scope(|scope| {
        let worker = scope.spawn(move || monitor(mic, rx, false));
        if let Some(groove) = initial {
            let _ = tx.send(Some(groove));
        }
        *mic.beats.commands.lock().unwrap() = Some(tx);
        let disconnect = Disconnect(&mic.beats);
        let result = record();
        drop(disconnect);
        (result, worker.join())
    });
    let regions = regions.map_err(|_| "Drum output stopped unexpectedly.".to_string())?;
    if !regions.is_empty() && !mic.result.lock().unwrap().0.is_empty() {
        let data = serde_json::to_vec(&regions).map_err(|e| e.to_string())?;
        super::names::write_attribute(path, DRUMS, &data)
            .map_err(|e| format!("Microphone recording saved. Could not save drums. {e}"))?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio, recorder, render, Clip, Player};

    const POP: Groove = Groove {
        bpm: 120,
        pattern: Pattern::Pop,
    };

    #[test]
    fn custom_hits_have_distinct_voices_and_exact_sixteenth_positions() {
        let kit = Kit::new(16000);
        let mut prints = Vec::new();
        // At 120 BPM a sixteenth is exactly 2,000 frames at 16 kHz.
        for row in 0..5 {
            let mut rows = [0; 5];
            rows[row] = 1 << 11;
            let beat = Groove {
                bpm: 120,
                pattern: Pattern::Steps(rows),
            };
            assert!((0..22000).all(|i| kit.sample(beat, i) == 0.));
            let hit: Vec<_> = (22000..22500).map(|i| kit.sample(beat, i)).collect();
            assert!(hit.iter().any(|x| x.abs() > 0.08));
            for prior in &prints {
                assert_ne!(prior, &hit);
            }
            prints.push(hit);
            assert_eq!(kit.sample(beat, 22017), kit.sample(beat, 54017));
        }
    }

    #[test]
    fn preview_clock_runs_during_pause_without_saving_or_advancing_the_take() {
        let mic = Mic::default();
        mic.paused.store(true, SeqCst);
        mic.beats.received.store(1234, SeqCst);
        let preview = Preview::default();
        preview.clock.beats.volume.store(50, SeqCst);
        let mut voice = Voice {
            kit: Kit::new(48000),
            groove: POP,
            frame: 0,
            gain: 0.,
        };
        let start = AtomicU32::new(u32::MAX);
        let mut buf = [0.; 512];
        voice.render(&preview.clock, &start, 1, &mut buf);
        assert!(buf.iter().any(|x| x.abs() > 0.1));
        voice.update(Groove {
            bpm: 60,
            pattern: Pattern::Steps([0; 5]),
        });
        assert_eq!(voice.frame, 1024);
        voice.render(&preview.clock, &start, 1, &mut buf);
        assert_eq!(buf, [0.; 512]);
        assert!(mic.paused.load(SeqCst));
        assert_eq!(mic.beats.received.load(SeqCst), 1234);
        assert_eq!(mic.beats.beat.load(SeqCst), 0);
        assert!(!preview.clock.active.load(SeqCst));
        assert!(preview.clock.result.lock().unwrap().0.is_empty());
    }

    #[test]
    fn old_and_custom_beats_can_share_a_take() {
        let regions:Vec<Region>=serde_json::from_str(r#"[{"start":0,"end":4000,"groove":{"pattern":"rock","bpm":98}},{"start":4000,"end":8000,"groove":{"pattern":{"steps":[0,256,1,32,8]},"bpm":132}}]"#).unwrap();
        assert!(matches!(regions[0].groove.pattern, Pattern::Rock));
        assert!(matches!(
            regions[1].groove.pattern,
            Pattern::Steps([0, 256, 1, 32, 8])
        ));
        let largest = Region {
            start: 31000000,
            end: 32000000,
            groove: Groove {
                bpm: 200,
                pattern: Pattern::Steps([65535; 5]),
            },
        };
        assert!((serde_json::to_vec(&largest).unwrap().len() + 1) * MAX_REGIONS + 1 <= 32768);
    }

    #[test]
    fn monitoring_starts_at_the_mic_clock_and_freezes_during_pause() {
        let mic = Mic::default();
        let mut voice = Voice {
            kit: Kit::new(48000),
            groove: POP,
            frame: 0,
            gain: 0.,
        };
        let first = AtomicU32::new(u32::MAX);
        let mut out = [0.; 1024];
        mic.beats.received.store(16000, SeqCst);
        mic.beats.volume.store(50, SeqCst);
        voice.render(&mic, &first, 2, &mut out);
        assert_eq!(first.load(SeqCst), 16000);
        assert_eq!(voice.frame, 512);
        assert!(out.iter().any(|x| x.abs() > 0.1));
        assert!(out.chunks_exact(2).all(|s| s[0] == s[1]));
        mic.paused.store(true, SeqCst);
        voice.render(&mic, &first, 2, &mut out);
        assert_eq!(voice.frame, 512);
        assert_eq!(out, [0.; 1024]);
        mic.paused.store(false, SeqCst);
        voice.render(&mic, &first, 2, &mut out);
        assert_eq!(out[0], voice.kit.sample(POP, 512) * 0.5);
        mic.stop.store(true, SeqCst);
        voice.render(&mic, &first, 2, &mut out);
        assert_eq!(out, [0.; 1024]);
    }

    #[test]
    fn drum_clock_stays_in_time_over_long_takes() {
        for rate in [16000, 44100, 48000, 96000] {
            let kit = Kit::new(rate);
            for pattern in [
                Pattern::Pop,
                Pattern::Rock,
                Pattern::Dance,
                Pattern::Steps([257, 4112, 21845, 16384, 10]),
            ] {
                let groove = Groove { pattern, bpm: 137 };
                // 137 bars at 137 BPM are exactly four minutes. Compare two
                // running passages so both have the preceding hi-hat tail.
                let first = rate as u64;
                for i in first..first + rate as u64 {
                    assert_eq!(
                        kit.sample(groove, i),
                        kit.sample(groove, i + 240 * rate as u64)
                    );
                }
            }
        }
    }

    #[test]
    fn drums_survive_rename_trim_and_seek_but_only_mix_into_requested_exports() {
        let root = std::env::temp_dir().join(format!(
            "sedit-drums-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        std::fs::create_dir(&root).unwrap();
        let raw = root.join("Take 1234.wav");
        let rate = 16000;
        let dry = Clip {
            rate,
            channels: 2,
            frames: vec![[0.125, -0.125]; 32000],
        };
        recorder::export(&raw, &dry).unwrap();
        let original = std::fs::read(&raw).unwrap();
        let regions = vec![
            Region {
                start: 8000,
                end: 16000,
                groove: POP,
            },
            Region {
                start: 24200,
                end: 31000,
                groove: Groove {
                    pattern: Pattern::Steps([1, 4, 128, 256, 8]),
                    bpm: 83,
                },
            },
        ];
        super::super::names::write_attribute(&raw, DRUMS, &serde_json::to_vec(&regions).unwrap())
            .unwrap();
        let renamed = recorder::rename_recording(&root, &raw, "Guitar").unwrap();
        assert_eq!(std::fs::read(&renamed).unwrap(), original);
        let drums = Track::load(&renamed, rate, 0., 32000).unwrap();
        assert!(Track::load(&renamed, rate, 0., 7000).is_none());
        let trim = Track::load(&renamed, rate, 0.505, 14000).unwrap();
        assert_eq!(trim.sample(0), drums.sample(8080));
        assert!(drums.sample(8080).abs() > 0.01);
        let with = root.join("with.wav");
        let without = root.join("without.wav");
        recorder::export_mix(&with, &dry, Some(&drums), 40).unwrap();
        recorder::export(&without, &dry).unwrap();
        assert_eq!(std::fs::read(&without).unwrap(), original);
        let mix = audio::decode(&with).unwrap();
        assert_eq!(mix.frames.len(), dry.frames.len());
        for range in [0..8000, 16000..24200, 31000..32000] {
            assert_eq!(mix.frames[range.clone()], dry.frames[range]);
        }
        assert_ne!(mix.frames[24200..31000], dry.frames[24200..31000]);
        let player = Player {
            drums: Some(drums),
            ..Default::default()
        };
        player.volume.store(100, SeqCst);
        player.drum_volume.store(40, SeqCst);
        player.drum_gain.store(0.4f32.to_bits(), SeqCst);
        player.pos.store(0.5f64.to_bits(), SeqCst);
        player.playing.store(true, SeqCst);
        let mut out = vec![0.; 4096];
        render(&dry, &player, &mut out, 2, 1.);
        assert!(out
            .iter()
            .zip(mix.frames[8000..].as_flattened())
            .all(|(x, y)| (x - y).abs() < 1e-6));
        player.drum_volume.store(0, SeqCst);
        render(&dry, &player, &mut out, 2, 1.);
        assert_eq!(&out[512..], dry.frames[0..1792].as_flattened());
        assert!(super::mix(0.95, 0.75) < 1.);
        std::fs::remove_dir_all(root).unwrap();
    }
}
