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
const MAX_ENTRIES: usize = 256;
const MAX_TRACK_BYTES: usize = 65_536;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    // Each bit selects one sixteenth note, starting at the least significant bit.
    Steps([u16; 5]),
    Bars([[u16; 5]; 4]),
    // Earlier takes store one of these three names. Keep their original sound.
    Pop,
    Rock,
    Dance,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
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
    // Absolute sixteenth numbers within this run, independent of device rate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    edits: Vec<(u32, Groove)>,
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

    fn sample(&self, hits: &[Hit], frame: u64) -> f32 {
        let mut sum = 0.;
        for event in hits.iter().rev().take(4) {
            let Some(hit) = self.hits.get((frame - event.frame) as usize) else {
                break;
            };
            let slot = event.slot;
            match event.pattern {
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

#[derive(Clone, Copy)]
struct Hit {
    frame: u64,
    slot: u32,
    pattern: Pattern,
}

// Both the monitor and offline renderer advance this same sixteenth clock.
// Carry the fractional frame across ticks to avoid drift at non-integer tempos.
#[derive(Default)]
struct Clock {
    step: u32,
    next: u64,
    remainder: u64,
    bpm: u32,
}
impl Clock {
    fn tick(&mut self, groove: Groove, rate: u64) -> Hit {
        let hit = Hit {
            frame: self.next,
            slot: self.step % 16,
            // Resolve a single bar at the onset so tails keep their original kit hits.
            pattern: match groove.pattern {
                Pattern::Bars(bars) => Pattern::Steps(bars[(self.step / 16 % 4) as usize]),
                pattern => pattern,
            },
        };
        if self.bpm != groove.bpm {
            self.remainder = 0;
            self.bpm = groove.bpm;
        }
        let bpm = self.bpm as u64;
        let duration = 15 * rate - self.remainder;
        let frames = duration.div_ceil(bpm);
        self.remainder = frames * bpm - duration;
        self.next += frames;
        self.step += 1;
        hit
    }
}

struct Part {
    start: u32,
    end: u32,
    hits: Vec<Hit>,
}
impl Part {
    fn new(region: Region, rate: u32) -> Self {
        let mut clock = Clock::default();
        let mut hits = Vec::new();
        let mut edits = region.edits.into_iter().peekable();
        let mut groove = region.groove;
        while clock.next < (region.end - region.start) as u64 {
            if edits.peek().is_some_and(|(step, _)| *step == clock.step) {
                groove = edits.next().unwrap().1;
            }
            hits.push(clock.tick(groove, rate as u64));
        }
        Self {
            start: region.start,
            end: region.end,
            hits,
        }
    }
    fn sample(&self, kit: &Kit, frame: u64) -> f32 {
        let n = self.hits.partition_point(|hit| hit.frame <= frame);
        kit.sample(&self.hits[..n], frame)
    }
}

pub struct Track {
    regions: Vec<Part>,
    offset: u32,
    kit: Kit,
}
impl Track {
    pub fn load(file: &Path, rate: u32, start: f64, len: usize) -> Option<Self> {
        if !(8000..=384000).contains(&rate) {
            return None;
        }
        let data = super::names::read_attribute(file, DRUMS, MAX_TRACK_BYTES)?;
        let mut regions: Vec<Region> = serde_json::from_slice(&data).ok()?;
        let offset = (start * rate as f64).round() as u32;
        let mut last = 0;
        if regions.iter().map(|r| 1 + r.edits.len()).sum::<usize>() > MAX_ENTRIES {
            return None;
        }
        for r in &regions {
            if !r.groove.valid() || r.start < last || r.start >= r.end || r.end > 32_000_000 {
                return None;
            }
            if r.edits.iter().any(|(_, g)| !g.valid())
                || r.edits.windows(2).any(|w| w[0].0 >= w[1].0)
            {
                return None;
            }
            last = r.end;
        }
        regions.retain(|r| r.end > offset && r.start < offset.saturating_add(len as u32));
        if regions.is_empty() {
            return None;
        }
        Some(Self {
            regions: regions.into_iter().map(|r| Part::new(r, rate)).collect(),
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
        r.sample(&self.kit, (frame - r.start) as u64) * fade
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

enum Command {
    Set(Option<Groove>),
    Edit(Groove),
}

#[derive(Default)]
pub struct Live {
    commands: Mutex<Option<mpsc::Sender<Command>>>,
    pub received: AtomicU32,
    // 0 stopped, 1–16 sixteenths, 17 starting, 18 playing at the edit limit,
    // -1 output error, -2 no room for another region.
    pub beat: AtomicI32,
    pub(super) volume: AtomicU32,
}

#[tauri::command]
pub fn monitor_beats(
    mic: tauri::State<Mic>,
    groove: Option<Groove>,
    volume: u32,
    change: bool,
    edit: Option<bool>,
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
        let command = if edit.unwrap_or(false) {
            Command::Edit(groove.ok_or("Choose a pattern to edit.")?)
        } else {
            Command::Set(groove)
        };
        tx.send(command)
            .map_err(|_| "Recording has ended.".to_string())?;
    }
    Ok(())
}

// A preview owns only an output clock. No input stream, file or take is opened.
// The worker exits when Tauri drops the last command sender.
pub struct Preview {
    clock: Mic,
    tx: mpsc::Sender<Command>,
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
        .send(Command::Set(groove))
        .map_err(|_| "Could not preview drums.".to_string())
}
#[tauri::command]
pub fn preview_step(preview: tauri::State<Preview>) -> i32 {
    preview.clock.beats.beat.load(SeqCst)
}

struct Voice {
    kit: Kit,
    groove: Groove,
    pending: Option<Groove>,
    clock: Clock,
    hits: Vec<Hit>,
    applied: Option<rtrb::Producer<(u32, Groove)>>,
    frame: u64,
    gain: f32,
}

impl Voice {
    fn new(kit: Kit, groove: Groove, applied: Option<rtrb::Producer<(u32, Groove)>>) -> Self {
        Self {
            kit,
            groove,
            pending: None,
            clock: Clock::default(),
            hits: Vec::with_capacity(4),
            applied,
            frame: 0,
            gain: 0.,
        }
    }
    fn update(&mut self, next: Groove) {
        // Several clicks before a tick become one change, including undoing a hit.
        self.pending = (next != self.groove).then_some(next);
    }
    fn tick(&mut self) {
        // The first entry describes step zero. A full take keeps playing its
        // last saved pattern. Never play a change we can't also save.
        if self.clock.step == 0 || self.pending.is_some() {
            let next = self.pending.take().unwrap_or(self.groove);
            if self
                .applied
                .as_mut()
                .is_none_or(|log| log.push((self.clock.step, next)).is_ok())
            {
                self.groove = next;
            }
        }
        // A hit lasts at most 300 ms, or four sixteenths at 200 BPM.
        if self.hits.len() == 4 {
            self.hits.remove(0);
        }
        self.hits.push(self.clock.tick(self.groove, self.kit.rate));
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
        for samples in out.chunks_exact_mut(channels) {
            if self.frame == self.clock.next {
                self.tick();
                let step = if self.applied.as_ref().is_some_and(|log| log.is_full()) {
                    18
                } else {
                    // One atomic reading keeps the bar and sixteenth in sync.
                    // Leave single-bar positions and special status codes unchanged.
                    let index = self.clock.step - 1;
                    let bar = if matches!(self.groove.pattern, Pattern::Bars(_)) {
                        index / 16 % 4
                    } else {
                        0
                    };
                    ((bar << 8) | (index % 16 + 1)) as i32
                };
                state.beats.beat.store(step, SeqCst);
            }
            self.gain += (target - self.gain).clamp(-slew, slew);
            samples[..channels.min(2)].fill(self.kit.sample(&self.hits, self.frame) * self.gain);
            self.frame += 1;
        }
    }
}

struct Output {
    stream: cpal::Stream,
    edits: rtrb::Producer<Groove>,
    applied: rtrb::Consumer<(u32, Groove)>,
    first: Arc<AtomicU32>,
    failed: Arc<AtomicBool>,
}

impl Output {
    fn open(mic: &Mic, groove: Groove, remaining: Option<usize>) -> Option<Self> {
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
        let (log, applied) = rtrb::RingBuffer::new(remaining.unwrap_or(1));
        let mut voice = Voice::new(kit, groove, remaining.map(|_| log));
        let (edits, mut changes) = rtrb::RingBuffer::new(MAX_ENTRIES);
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
            applied,
            edits,
            first,
            failed,
        })
    }

    fn finish(mut self, mic: &Mic, regions: &mut Vec<Region>) {
        let end = mic.beats.received.load(SeqCst).min(32_000_000);
        drop(self.stream);
        let start = self.first.load(SeqCst);
        if let Some((_, groove)) = self.applied.pop().ok().filter(|_| start < end) {
            let mut edits = Vec::new();
            while let Ok(edit) = self.applied.pop() {
                edits.push(edit);
            }
            regions.push(Region {
                edits,
                start,
                end,
                groove,
            });
        }
        mic.beats.beat.store(0, SeqCst);
    }
}

fn monitor(mic: &Mic, rx: mpsc::Receiver<Command>, preview: bool) -> Vec<Region> {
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
        // An edit racing a stop must never start a new stream. A Set while
        // resuming a paused take still starts the chosen replacement on step 1.
        if !failure {
            let edit = match &request {
                Ok(Command::Edit(next)) => Some(*next),
                Ok(Command::Set(Some(next))) if preview && output.is_some() => Some(*next),
                _ => None,
            };
            if let Some(next) = edit {
                let Some(out) = output.as_mut() else { continue };
                let _ = out.edits.push(next);
                continue;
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
        if let Ok(Command::Set(Some(groove))) = request {
            let used: usize = regions.iter().map(|r| 1 + r.edits.len()).sum();
            if used >= MAX_ENTRIES {
                mic.beats.beat.store(-2, SeqCst);
                continue;
            }
            if !mic.stop.load(SeqCst) {
                mic.beats.beat.store(17, SeqCst);
                output = Output::open(mic, groove, (!preview).then_some(MAX_ENTRIES - used));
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
            let _ = tx.send(Command::Set(Some(groove)));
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

    fn part(groove: Groove, rate: u32, end: u32) -> Part {
        Part::new(
            Region {
                start: 0,
                end,
                groove,
                edits: vec![],
            },
            rate,
        )
    }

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
            let part = part(beat, 16000, 55000);
            assert!((0..22000).all(|i| part.sample(&kit, i) == 0.));
            let hit: Vec<_> = (22000..22500).map(|i| part.sample(&kit, i)).collect();
            assert!(hit.iter().any(|x| x.abs() > 0.08));
            for prior in &prints {
                assert_ne!(prior, &hit);
            }
            prints.push(hit);
            assert_eq!(part.sample(&kit, 22017), part.sample(&kit, 54017));
        }
    }

    #[test]
    fn preview_clock_runs_during_pause_without_saving_or_advancing_the_take() {
        let mic = Mic::default();
        mic.paused.store(true, SeqCst);
        mic.beats.received.store(1234, SeqCst);
        let preview = Preview::default();
        preview.clock.beats.volume.store(50, SeqCst);
        let mut voice = Voice::new(Kit::new(48000), POP, None);
        let start = AtomicU32::new(u32::MAX);
        let mut buf = [0.; 512];
        voice.render(&preview.clock, &start, 1, &mut buf);
        assert!(buf.iter().any(|x| x.abs() > 0.1));
        voice.update(Groove {
            bpm: 60,
            pattern: Pattern::Steps([0; 5]),
        });
        assert_eq!(voice.frame, 512);
        voice.render(&preview.clock, &start, 1, &mut buf);
        assert_eq!(voice.frame, 1024);
        assert!(buf.iter().any(|x| x.abs() > 0.01));
        voice.render(&preview.clock, &start, 1, &mut [0.; 14400]);
        voice.render(&preview.clock, &start, 1, &mut buf);
        assert_eq!(voice.groove.bpm, 60);
        assert_eq!(buf, [0.; 512]);
        assert!(mic.paused.load(SeqCst));
        assert_eq!(mic.beats.received.load(SeqCst), 1234);
        assert_eq!(mic.beats.beat.load(SeqCst), 0);
        assert!(!preview.clock.active.load(SeqCst));
        assert!(preview.clock.result.lock().unwrap().0.is_empty());
    }

    #[test]
    fn live_edits_keep_phase_tails_and_match_saved_playback() {
        let mic = Mic::default();
        mic.beats.volume.store(100, SeqCst);
        let (tx, mut rx) = rtrb::RingBuffer::new(256);
        let mut voice = Voice::new(Kit::new(48000), POP, Some(tx));
        voice.gain = 1.;
        let first = AtomicU32::new(u32::MAX);
        let mut out = vec![0.; 48000];
        let silent = Groove {
            bpm: 120,
            pattern: Pattern::Steps([0; 5]),
        };
        let slow = Groove {
            bpm: 60,
            pattern: Pattern::Steps([0, 0, 0, 4, 8]),
        };
        voice.render(&mic, &first, 1, &mut out[..3000]);
        voice.update(slow);
        voice.update(silent);
        voice.render(&mic, &first, 1, &mut out[3000..8000]);
        assert_eq!(voice.clock.step, 2);
        assert_eq!(out[6500], part(POP, 48000, 8000).sample(&voice.kit, 6500));
        voice.update(slow);
        voice.render(&mic, &first, 1, &mut out[8000..]);
        assert_eq!(rx.pop().unwrap(), (0, POP));
        let edits = vec![rx.pop().unwrap(), rx.pop().unwrap()];
        assert!(rx.pop().is_err());
        assert_eq!(edits, vec![(1, silent), (2, slow)]);
        let region = Region {
            start: 0,
            end: 48000,
            groove: POP,
            edits,
        };
        let bytes = serde_json::to_vec(&region).unwrap();
        let saved = Part::new(serde_json::from_slice(&bytes).unwrap(), 48000);
        for (i, sample) in out.iter().enumerate() {
            assert_eq!(*sample, saved.sample(&voice.kit, i as u64));
        }
        let at_mic_rate = Part::new(
            Region {
                end: 16000,
                ..region
            },
            16000,
        );
        assert_eq!(
            at_mic_rate.hits.iter().map(|h| h.frame).collect::<Vec<_>>(),
            [0, 2000, 4000, 8000, 12000]
        );
        assert!(out[12000..13000].iter().any(|s| s.abs() > 0.1));
        assert!(out[24000..25000].iter().any(|s| s.abs() > 0.1));
    }

    #[test]
    fn full_edit_log_keeps_playing_the_last_saved_pattern() {
        let mic = Mic::default();
        mic.beats.volume.store(100, SeqCst);
        let (tx, mut rx) = rtrb::RingBuffer::new(1);
        let mut voice = Voice::new(Kit::new(16000), POP, Some(tx));
        let first = AtomicU32::new(u32::MAX);
        voice.render(&mic, &first, 1, &mut [0.; 500]);
        assert_eq!(mic.beats.beat.load(SeqCst), 18);
        voice.update(Groove {
            bpm: 200,
            pattern: Pattern::Steps([0; 5]),
        });
        let mut out = [0.; 4500];
        voice.render(&mic, &first, 1, &mut out);
        assert_eq!(voice.groove, POP);
        assert_eq!(rx.pop().unwrap(), (0, POP));
        assert!(out[3500..].iter().any(|v| v.abs() > 0.01));
    }

    #[test]
    fn four_bar_loop_keeps_its_position_through_pause_and_replay() {
        let groove = Groove {
            bpm: 124,
            pattern: Pattern::Bars([[1, 0, 0, 0, 0], [0; 5], [65, 0, 0, 0, 0], [0; 5]]),
        };
        let encoded = serde_json::to_string(&groove).unwrap();
        let decoded: Groove = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, groove);
        let rate = 16000;
        let start = |step: u32| (step * 15 * rate).div_ceil(124);
        let saved = part(decoded, rate, start(65));
        let mic = Mic::default();
        mic.beats.volume.store(100, SeqCst);
        let mut voice = Voice::new(Kit::new(rate), groove, None);
        voice.gain = 1.;
        let first = AtomicU32::new(u32::MAX);
        let mut out = vec![0.; start(65) as usize];
        let mid = start(33) as usize;
        voice.render(&mic, &first, 1, &mut out[..mid]);
        assert_eq!(mic.beats.beat.load(SeqCst), (2 << 8) | 1);
        mic.paused.store(true, SeqCst);
        voice.render(&mic, &first, 1, &mut [0.; 512]);
        assert_eq!(voice.frame, mid as u64);
        mic.paused.store(false, SeqCst);
        voice.render(&mic, &first, 1, &mut out[mid..]);
        for (i, &sample) in out.iter().enumerate() {
            assert_eq!(sample, saved.sample(&voice.kit, i as u64));
        }
        for step in [0, 32, 38, 64] {
            let i = start(step) as usize;
            assert!(out[i..i + 500].iter().any(|s| s.abs() > 0.1));
        }
        for step in [6, 16, 48] {
            let i = start(step) as usize;
            assert!(out[i..i + 500].iter().all(|&s| s == 0.));
        }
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
            edits: vec![],
            start: 31000000,
            end: 32000000,
            groove: Groove {
                bpm: 200,
                pattern: Pattern::Bars([[65535; 5]; 4]),
            },
        };
        assert!(
            (serde_json::to_vec(&largest).unwrap().len() + 1) * MAX_ENTRIES + 1 <= MAX_TRACK_BYTES
        );
    }

    #[test]
    fn monitoring_starts_at_the_mic_clock_and_freezes_during_pause() {
        let mic = Mic::default();
        let mut voice = Voice::new(Kit::new(48000), POP, None);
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
        assert_eq!(out[0], part(POP, 48000, 600).sample(&voice.kit, 512) * 0.5);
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
                let part = part(groove, rate, rate * 242);
                let first = rate as u64;
                for i in first..first + rate as u64 {
                    assert_eq!(
                        part.sample(&kit, i),
                        part.sample(&kit, i + 240 * rate as u64)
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
                edits: vec![(
                    1,
                    Groove {
                        bpm: 80,
                        pattern: Pattern::Steps([2, 0, 4, 0, 0]),
                    },
                )],
                start: 8000,
                end: 16000,
                groove: POP,
            },
            Region {
                edits: vec![],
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
