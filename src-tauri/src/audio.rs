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

// Plucked string delay lines with a low-pass filter in each feedback path.
pub fn demo() -> Clip {
    let mut frames = vec![[0f32; 2]; 44100 * 24];
    let mut seed = 17u32;
    let chords = [
        [45, 52, 57, 60, 64, 71],
        [41, 48, 53, 57, 60, 64],
        [48, 52, 55, 59, 64, 67],
        [43, 50, 55, 57, 62, 67],
    ];
    for bar in 0..8 {
        for (beat, note) in [0, 2, 4, 3, 1, 5, 4, 2].into_iter().enumerate() {
            if (bar == 7 && beat > 3) || (bar % 2 == 1 && beat == 7) {
                continue;
            }
            let pitch = chords[bar % 4][note] as f32;
            let n = (44100. / (440. * 2f32.powf((pitch - 69.) / 12.)) - 0.5).round() as usize;
            let mut line: Vec<f32> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed as f32 / u32::MAX as f32 - 0.5
                })
                .collect();
            let gain = [1., 0.48, 0.74, 0.42, 0.89, 0.73, 0.56, 0.43][beat]
                * [0.76, 0.94, 0.68, 0.81, 1., 0.87, 0.73, 0.6][bar];
            let start = (bar * 8 + beat) * 44100 * 3 / 8;
            let mut smooth = 0.;
            for (i, s) in frames[start..].iter_mut().take(88200).enumerate() {
                let x = line[i % n];
                line[i % n] = 0.498 * (x + line[(i + 1) % n]);
                smooth += 0.23 * (x - smooth);
                let y =
                    smooth * gain * (i as f32 / 130.).min(1.) * (1. - i as f32 / 88200.).powi(2);
                s[0] += y;
                s[1] += y * (0.78 + note as f32 * 0.08);
            }
        }
    }
    let max = frames.iter().flatten().fold(0f32, |p, x| p.max(x.abs()));
    for x in frames.iter_mut().flatten() {
        *x *= 0.85 / max
    }
    Clip {
        frames,
        rate: 44100,
        channels: 2,
    }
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
