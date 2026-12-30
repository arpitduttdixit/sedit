mod recorder;
mod restoration;
mod studio;
use tauri::Manager;
mod audio;
use audio::Clip;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use recorder::beats;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};
use tauri::State;

#[derive(Default)]
struct Player {
    audio: Option<Arc<Clip>>,
    drums: Option<beats::Track>,
    drum_volume: AtomicU32,
    drum_gain: AtomicU32,
    id: u32,
    background: restoration::Job,
    enhanced: OnceLock<studio::Version>,
    use_enhanced: AtomicBool,
    match_levels: AtomicBool,
    mix: AtomicU32,
    level: AtomicU32,
    source: Mutex<Option<std::path::PathBuf>>,
    closed: AtomicBool,
    pos: AtomicU64,
    playing: AtomicBool,
    failed: AtomicBool,
    volume: AtomicU32,
    repeat: AtomicBool,
}
type Session = Mutex<Arc<Player>>;
#[derive(serde::Serialize)]
struct Info {
    player_id: u32,
    studio: Option<studio::Report>,
    enhanced_peaks: Option<Vec<f32>>,
    name: String,
    duration: f64,
    rate: u32,
    channels: usize,
    peaks: Vec<f32>,
    discardable: bool,
    has_drums: bool,
}

#[tauri::command]
async fn save_wav(
    path: String,
    drum_volume: Option<u32>,
    session: State<'_, Session>,
) -> Result<(), String> {
    let player = session.lock().unwrap().clone();
    let clip = player.selected().ok_or("Open a recording first.")?;
    if !path.to_lowercase().ends_with(".wav") {
        return Err("Use a .wav filename.".into());
    }
    match drum_volume {
        Some(volume) => {
            let track = player.drums.as_ref().ok_or("This take has no drum part.")?;
            recorder::export_mix(Path::new(&path), clip, Some(track), volume)
        }
        None => recorder::export(Path::new(&path), clip),
    }
}
impl Player {
    fn close(&self) {
        self.closed.store(true, SeqCst);
        self.background.cancel();
    }

    // Publish the complete version once. The audio callback can keep reading the
    // original without waiting for a lock or replacing the stream or playhead.
    fn enhance(
        &self,
        settings: studio::Settings,
        model: Option<&Path>,
    ) -> Result<Enhancement, String> {
        self.background.check()?;
        let clip = self.audio.as_deref().ok_or("Open a recording first.")?;
        let version = studio::render(clip, settings, model, &self.background)?;
        self.background.check()?;
        let result = Enhancement {
            studio: version.report,
            enhanced_peaks: version.audio.peaks(),
        };
        self.background.check()?;
        self.enhanced
            .set(version)
            .map_err(|_| "This take already has an enhanced version.")?;
        Ok(result)
    }

    fn selected(&self) -> Option<&Clip> {
        if self.use_enhanced.load(SeqCst) {
            self.enhanced.get().map(|v| &v.audio)
        } else {
            self.audio.as_deref()
        }
    }
}
#[derive(serde::Serialize)]
struct Enhancement {
    studio: studio::Report,
    enhanced_peaks: Vec<f32>,
}

#[tauri::command]
async fn enhance_saved(
    app: tauri::AppHandle,
    session: State<'_, Session>,
    player_id: u32,
    settings: studio::Settings,
) -> Result<Enhancement, String> {
    let player = session.lock().unwrap().clone();
    if player.id != player_id {
        return Err(restoration::CANCELLED.into());
    }
    let model = restoration::path(&app);
    tauri::async_runtime::spawn_blocking(move || player.enhance(settings, model.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn enhancement_progress(session: State<Session>, player_id: u32, cancel: bool) -> u32 {
    let player = session.lock().unwrap();
    if player.id != player_id {
        return 0;
    }
    if cancel {
        player.background.cancel();
    }
    player.background.progress()
}

#[tauri::command]
fn audition(session: State<Session>, enhanced: bool, matched: bool) {
    let p = session.lock().unwrap();
    if p.enhanced.get().is_some() {
        p.match_levels.store(matched, SeqCst);
        p.use_enhanced.store(enhanced, SeqCst);
        if !p.playing.load(SeqCst) {
            p.mix.store((enhanced as u8 as f32).to_bits(), SeqCst);
            p.level.store((matched as u8 as f32).to_bits(), SeqCst);
        }
    }
}
#[tauri::command]
fn unload(session: State<Session>) {
    let mut current = session.lock().unwrap();
    current.close();
    *current = Arc::default();
}
#[tauri::command]
fn rename_recording(
    app: tauri::AppHandle,
    session: State<Session>,
    path: String,
    name: String,
) -> Result<String, String> {
    let current = session.lock().unwrap();
    let old = Path::new(&path);
    let new = recorder::rename_recording(&recorder::folder(&app)?, old, &name)?;
    // The decoder and playback worker can keep their buffers and playhead.
    let mut source = current.source.lock().unwrap();
    if source.as_deref() == Some(old) {
        *source = Some(new.clone());
    }
    Ok(new.to_string_lossy().into_owned())
}
#[tauri::command]
fn discard_take(app: tauri::AppHandle, session: State<Session>) -> Result<Vec<String>, String> {
    let mut current = session.lock().unwrap();
    let path = current
        .source
        .lock()
        .unwrap()
        .clone()
        .ok_or("Open a recording first.")?;
    current.playing.store(false, SeqCst);
    let neighbors = recorder::discard_saved(&recorder::folder(&app)?, &path)?;
    current.close();
    *current = Arc::default();
    Ok(neighbors)
}
#[tauri::command]
async fn load(
    app: tauri::AppHandle,
    path: String,
    clean: bool,
    settings: Option<studio::Settings>,
    start: f64,
    end: Option<f64>,
    session: State<'_, Session>,
) -> Result<Info, String> {
    let p = Path::new(&path);
    let name = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let file = p.to_owned();
    let model = restoration::path(&app);
    let job = app.state::<Arc<restoration::Job>>().inner().clone();
    job.reset();
    let (clip, enhanced, drums) =
        tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
            let mut clip = audio::decode(&file)?;
            audio::edit(&mut clip, start, end, clean && settings.is_none())?;
            let enhanced = settings
                .map(|s| studio::render(&clip, s, model.as_deref(), &job))
                .transpose()?;
            job.check()?;
            let drums = beats::Track::load(&file, clip.rate, start, clip.frames.len());
            Ok((clip, enhanced, drums))
        })
        .await
        .map_err(|e| e.to_string())??;
    static NEXT_PLAYER: AtomicU32 = AtomicU32::new(1);
    let info = Info {
        player_id: NEXT_PLAYER.fetch_add(1, SeqCst),
        has_drums: drums.is_some(),
        studio: enhanced.as_ref().map(|v| v.report),
        enhanced_peaks: enhanced.as_ref().map(|v| v.audio.peaks()),
        name,
        duration: clip.frames.len() as f64 / clip.rate as f64,
        rate: clip.rate,
        channels: clip.channels,
        peaks: clip.peaks(),
        discardable: recorder::folder(&app).is_ok_and(|root| recorder::managed_take(&root, p)),
    };
    let clip = Arc::new(clip);
    let player = Arc::new(Player {
        use_enhanced: AtomicBool::new(enhanced.is_some()),
        match_levels: AtomicBool::new(enhanced.is_some()),
        mix: AtomicU32::new(if enhanced.is_some() {
            1f32.to_bits()
        } else {
            0
        }),
        level: AtomicU32::new(if enhanced.is_some() {
            1f32.to_bits()
        } else {
            0
        }),
        id: info.player_id,
        enhanced: enhanced.map(OnceLock::from).unwrap_or_default(),
        drums,
        audio: Some(clip.clone()),
        source: Mutex::new(Some(p.to_owned())),
        ..Default::default()
    });
    player.volume.store(75, SeqCst);
    {
        let mut current = session.lock().unwrap();
        current.close();
        *current = player.clone();
    }
    thread::spawn(move || {
        let mut stream = None;
        while !player.closed.load(SeqCst) {
            if player.playing.load(SeqCst) && stream.is_none() {
                match output(clip.clone(), player.clone()) {
                    Ok(s) => stream = Some(s),
                    Err(_) => {
                        player.failed.store(true, SeqCst);
                        player.playing.store(false, SeqCst);
                    }
                }
            } else if !player.playing.load(SeqCst) {
                stream = None;
            }
            thread::sleep(Duration::from_millis(30));
        }
    });
    Ok(info)
}
fn output(clip: Arc<Clip>, p: Arc<Player>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("No audio output")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    if config.sample_format() != cpal::SampleFormat::F32 {
        return Err("Expected float output".into());
    }
    let step = clip.rate as f64 / config.sample_rate().0 as f64;
    let channels = config.channels() as usize;
    let errors = p.clone();
    let stream = device
        .build_output_stream(
            &config.into(),
            move |buf: &mut [f32], _| render(&clip, &p, buf, channels, step),
            move |_| {
                errors.failed.store(true, SeqCst);
                errors.playing.store(false, SeqCst);
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
fn render(clip: &Clip, p: &Player, buf: &mut [f32], channels: usize, step: f64) {
    buf.fill(0.);
    if !p.playing.load(SeqCst) {
        return;
    }
    let start = p.pos.load(SeqCst);
    let mut pos = f64::from_bits(start) * clip.rate as f64;
    let gain = p.volume.load(SeqCst) as f32 / 100.;
    let end = clip.frames.len() as f64;
    let enhanced = p.enhanced.get();
    let target = if p.use_enhanced.load(SeqCst) { 1. } else { 0. };
    let matched = if p.match_levels.load(SeqCst) { 1. } else { 0. };
    let mut mix = f32::from_bits(p.mix.load(SeqCst));
    let mut level = f32::from_bits(p.level.load(SeqCst));
    let drum_target = p.drum_volume.load(SeqCst) as f32 / 100.;
    let mut drum_gain = f32::from_bits(p.drum_gain.load(SeqCst));
    let ramp = (step * 100. / clip.rate as f64) as f32;
    for samples in buf.chunks_exact_mut(channels) {
        if pos >= end {
            if p.repeat.load(SeqCst) {
                pos %= end
            } else {
                pos = end;
                break;
            }
        }
        let i = pos as usize;
        let next = (i + 1).min(clip.frames.len() - 1);
        mix += (target - mix).clamp(-ramp, ramp);
        level += (matched - level).clamp(-ramp, ramp);
        drum_gain += (drum_target - drum_gain).clamp(-ramp, ramp);
        let frame = |index: usize| {
            let dry = clip.frames[index];
            let audio = if let Some(v) = enhanced {
                let a = (1. - mix) * (1. + level * (v.preview[0] - 1.));
                let b = mix * (1. + level * (v.preview[1] - 1.));
                std::array::from_fn(|ch| dry[ch] * a + v.audio.frames[index][ch] * b)
            } else {
                dry
            };
            if let Some(track) = &p.drums {
                if drum_gain > 0. {
                    let drums = track.sample(index) * drum_gain;
                    return audio.map(|x| beats::mix(x, drums));
                }
            }
            audio
        };
        let a = frame(i);
        let b = frame(next);
        for (ch, s) in samples.iter_mut().take(2).enumerate() {
            *s = ((a[ch] + (b[ch] - a[ch]) * pos.fract() as f32) * gain).clamp(-1., 1.);
        }
        pos += step;
    }
    p.drum_gain.store(drum_gain.to_bits(), SeqCst);
    p.mix.store(mix.to_bits(), SeqCst);
    p.level.store(level.to_bits(), SeqCst);
    if p.pos
        .compare_exchange(start, (pos / clip.rate as f64).to_bits(), SeqCst, SeqCst)
        .is_ok()
        && pos >= end
        && !p.repeat.load(SeqCst)
    {
        p.playing.store(false, SeqCst);
    }
}
#[tauri::command]
fn control(
    session: State<Session>,
    seek: Option<f64>,
    play: Option<bool>,
    volume: Option<u32>,
    drum_volume: Option<u32>,
    repeat: Option<bool>,
) -> (f64, bool, bool) {
    let p = session.lock().unwrap();
    if let Some(t) = seek {
        p.pos.store(t.max(0.).to_bits(), SeqCst);
    }
    if let Some(v) = volume {
        p.volume.store(v.min(100), SeqCst);
    }
    if let Some(v) = drum_volume {
        let v = v.min(100);
        p.drum_volume.store(v, SeqCst);
        if !p.playing.load(SeqCst) {
            p.drum_gain.store((v as f32 / 100.).to_bits(), SeqCst);
        }
    }
    if let Some(r) = repeat {
        p.repeat.store(r, SeqCst);
    }
    if let Some(b) = play {
        p.playing.store(b, SeqCst);
    }
    (
        f64::from_bits(p.pos.load(SeqCst)),
        p.playing.load(SeqCst),
        p.failed.swap(false, SeqCst),
    )
}
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Session::default())
        .manage(Arc::<restoration::Job>::default())
        .manage(recorder::Mic::default())
        .manage(beats::Preview::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let mic = window.state::<recorder::Mic>();
                if mic.active.load(SeqCst) {
                    api.prevent_close();
                    mic.stop.store(true, SeqCst);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            load,
            audition,
            enhance_saved,
            enhancement_progress,
            restoration::restoration_available,
            restoration::restoration_progress,
            control,
            save_wav,
            unload,
            discard_take,
            rename_recording,
            recorder::record,
            beats::monitor_beats,
            beats::preview_beats,
            beats::preview_step,
            recorder::mic_check,
            recorder::meter,
            recorder::inputs,
            recorder::recording_library,
            recorder::recent
        ])
        .run(tauri::generate_context!())
        .expect("SEDIT could not start");
}
#[test]
fn resample_loop_and_end() {
    let c = Clip {
        frames: vec![[0.; 2], [1.; 2]],
        rate: 2,
        channels: 2,
    };
    let p = Player::default();
    p.playing.store(true, SeqCst);
    p.volume.store(50, SeqCst);
    let mut out = [0.; 6];
    render(&c, &p, &mut out, 1, 0.5);
    assert_eq!(out, [0., 0.25, 0.5, 0.5, 0., 0.]);
    assert!(!p.playing.load(SeqCst));
    p.repeat.store(true, SeqCst);
    p.playing.store(true, SeqCst);
    render(&c, &p, &mut out, 1, 1.);
    assert_eq!(out, [0., 0.5, 0., 0.5, 0., 0.5]);
}
