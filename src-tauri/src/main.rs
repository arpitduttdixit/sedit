mod recorder;
mod studio;
use tauri::Manager;
mod audio;
use audio::Clip;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::State;

#[derive(Default)]
struct Player {
    audio: Option<Arc<Clip>>,
    enhanced: Option<studio::Version>,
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
    studio: Option<studio::Report>,
    enhanced_peaks: Option<Vec<f32>>,
    name: String,
    duration: f64,
    rate: u32,
    channels: usize,
    peaks: Vec<f32>,
    discardable: bool,
}

#[tauri::command]
async fn save_wav(path: String, session: State<'_, Session>) -> Result<(), String> {
    let player = session.lock().unwrap().clone();
    let clip = player.selected().ok_or("Open a recording first.")?;
    if !path.to_lowercase().ends_with(".wav") {
        return Err("Use a .wav filename.".into());
    }
    recorder::export(Path::new(&path), clip)
}
impl Player {
    fn selected(&self) -> Option<&Clip> {
        if self.use_enhanced.load(SeqCst) {
            self.enhanced.as_ref().map(|v| &v.audio)
        } else {
            self.audio.as_deref()
        }
    }
}
#[tauri::command]
fn audition(session: State<Session>, enhanced: bool, matched: bool) {
    let p = session.lock().unwrap();
    if p.enhanced.is_some() {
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
    current.closed.store(true, SeqCst);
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
    current.closed.store(true, SeqCst);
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
    let (clip, enhanced) = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
        let mut clip = audio::decode(&file)?;
        audio::edit(&mut clip, start, end, clean && settings.is_none())?;
        let enhanced = settings.map(|s| studio::enhance(&clip, s)).transpose()?;
        Ok((clip, enhanced))
    })
    .await
    .map_err(|e| e.to_string())??;
    let info = Info {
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
        match_levels: AtomicBool::new(true),
        mix: AtomicU32::new(if enhanced.is_some() {
            1f32.to_bits()
        } else {
            0
        }),
        level: AtomicU32::new(1f32.to_bits()),
        enhanced,
        audio: Some(clip.clone()),
        source: Mutex::new(Some(p.to_owned())),
        ..Default::default()
    });
    player.volume.store(75, SeqCst);
    {
        let mut current = session.lock().unwrap();
        current.closed.store(true, SeqCst);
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
    let target = if p.use_enhanced.load(SeqCst) { 1. } else { 0. };
    let matched = if p.match_levels.load(SeqCst) { 1. } else { 0. };
    let mut mix = f32::from_bits(p.mix.load(SeqCst));
    let mut level = f32::from_bits(p.level.load(SeqCst));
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
        let frame = |index: usize| {
            let dry = clip.frames[index];
            let Some(v) = &p.enhanced else { return dry };
            let a = (1. - mix) * (1. + level * (v.preview[0] - 1.));
            let b = mix * (1. + level * (v.preview[1] - 1.));
            std::array::from_fn(|ch| dry[ch] * a + v.audio.frames[index][ch] * b)
        };
        let a = frame(i);
        let b = frame(next);
        for (ch, s) in samples.iter_mut().take(2).enumerate() {
            *s = ((a[ch] + (b[ch] - a[ch]) * pos.fract() as f32) * gain).clamp(-1., 1.);
        }
        pos += step;
    }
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
    repeat: Option<bool>,
) -> (f64, bool, bool) {
    let p = session.lock().unwrap();
    if let Some(t) = seek {
        p.pos.store(t.max(0.).to_bits(), SeqCst);
    }
    if let Some(v) = volume {
        p.volume.store(v.min(100), SeqCst);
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
        .manage(recorder::Mic::default())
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
            control,
            save_wav,
            unload,
            discard_take,
            rename_recording,
            recorder::record,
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
