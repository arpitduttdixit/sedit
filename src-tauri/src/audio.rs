use std::{fs::File, io::ErrorKind, path::Path};
use symphonia::core::{audio::SampleBuffer, errors::Error, io::MediaSourceStream, probe::Hint};

pub struct Clip {
    pub frames: Vec<[f32; 2]>,
    pub rate: u32,
    pub channels: usize,
}
impl Clip {
    pub fn peaks(&self) -> Vec<f32> {
        self.frames
            .chunks(self.frames.len().div_ceil(32000).max(1))
            .map(|chunk| chunk.iter().flatten().fold(0f32, |p, s| p.max(s.abs())))
            .collect()
    }
}
pub fn decode(path: &Path) -> Result<Clip, String> {
    if !path.is_file() {
        return Err("Choose a local audio file.".into());
    }
    let stream = MediaSourceStream::new(
        Box::new(File::open(path).map_err(|e| e.to_string())?),
        Default::default(),
    );
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe()
        .format(&hint, stream, &Default::default(), &Default::default())
        .map_err(|_| "Try a PCM WAV, MP3 or FLAC recording.")?
        .format;
    let track = reader.default_track().ok_or("Missing audio track.")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|_| "Unsupported audio codec.")?;
    let mut clip = Clip {
        frames: vec![],
        rate: 0,
        channels: 0,
    };
    loop {
        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id() != id {
            continue;
        }
        let audio = decoder.decode(&packet).map_err(|e| e.to_string())?;
        let spec = *audio.spec();
        if !(1..=2).contains(&spec.channels.count())
            || spec.rate == 0
            || (clip.rate != 0 && clip.rate != spec.rate)
        {
            return Err("Choose mono or stereo audio with a fixed sample rate.".into());
        }
        clip.rate = spec.rate;
        clip.channels = spec.channels.count();
        if clip.frames.len() + audio.frames() > 32_000_000 {
            return Err("Recording too long. Try a shorter clip (about 11 min at 48 kHz).".into());
        }
        let mut buf = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
        buf.copy_interleaved_ref(audio);
        for s in buf.samples().chunks_exact(clip.channels) {
            if !s.iter().all(|x| x.is_finite()) {
                return Err("Invalid audio samples.".into());
            }
            clip.frames.push([s[0], s[clip.channels - 1]]);
        }
    }
    if clip.frames.is_empty() {
        return Err("Recording is empty.".into());
    }
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn peak_keeps_negative_transients() {
        let clip = Clip {
            frames: vec![[0.1, -0.9]; 64000],
            rate: 44100,
            channels: 2,
        };
        assert_eq!(clip.peaks(), vec![0.9; 32000]);
    }
    #[test]
    fn file_check() {
        if let Ok(files) = std::env::var("SEDIT_FIXTURES") {
            for f in files.split(',') {
                let c = decode(Path::new(f)).unwrap();
                assert!((c.frames.len() as f64 / c.rate as f64 - 1.).abs() < 0.1);
                assert!(c.peaks().iter().any(|x| *x > 0.01));
            }
        }
    }
}

pub fn edit(clip: &mut Clip, start: f64, end: Option<f64>, clean: bool) -> Result<(), String> {
    let rate = clip.rate as f64;
    let first = (start * rate).round() as usize;
    let last = end
        .map(|e| (e * rate).round() as usize)
        .unwrap_or(clip.frames.len());
    if first >= last || last > clip.frames.len() {
        return Err("Choose a longer section to keep.".into());
    }
    clip.frames.truncate(last);
    clip.frames.drain(..first);
    if !clean {
        return Ok(());
    }
    // High-pass at 70 Hz, then gently attenuate quiet gaps with a linked envelope.
    let pole = (-std::f32::consts::TAU * 70. / clip.rate as f32).exp();
    let release = (-1. / (0.12 * clip.rate as f32)).exp();
    let attack = 1. - (-1. / (0.002 * clip.rate as f32)).exp();
    let mut low = [0.; 2];
    let mut env = 0f32;
    let mut gain = 1.;
    for f in &mut clip.frames {
        for ch in 0..2 {
            low[ch] += (1. - pole) * (f[ch] - low[ch]);
            f[ch] -= low[ch]
        }
        env = (env * release).max(f[0].abs()).max(f[1].abs());
        let target = 0.25 + 0.75 * ((env - 0.002) / 0.012).clamp(0., 1.);
        gain += (target - gain) * attack;
        for x in f {
            *x = (*x * gain).clamp(-1., 1.)
        }
    }
    Ok(())
}
#[test]
fn take_roundtrip() {
    for channels in [1, 2] {
        let path =
            std::env::temp_dir().join(format!("sedit-test-{}-{channels}.wav", std::process::id()));
        let mut clip = Clip {
            frames: vec![[0.3, -0.2]; 48000],
            channels,
            rate: 48000,
        };
        crate::recorder::export(&path, &clip).unwrap();
        assert!(crate::recorder::export(&path, &clip).is_err());
        let read = decode(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(read.frames.len(), 48000);
        assert_eq!(read.channels, channels);
        assert!((read.frames[0][0] - 0.3).abs() < 0.0001);
        edit(&mut clip, 0.1, Some(0.6), true).unwrap();
        assert_eq!(clip.frames.len(), 24000);
        assert!(clip.frames[23999][0].abs() < 0.0001);
    }
}
