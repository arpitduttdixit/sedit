# SEDIT 0.2.1

Offline macOS recording and editing for voice and guitar.

1. Select an input. Optionally run **Mic check** before you choose **Start recording**. Stay quiet for two seconds after startup, then sing or play for three. The check displays the verified input rate, room level, peak and contrast. It saves no audio. Grant microphone access when prompted. Watch the meter while playing. If the clipping warning appears, reduce the microphone gain.
2. Pause and resume as needed. **Stop & save** opens the take in the editor. Original 24-bit WAV files go into `~/Music/SEDIT/YYYY-MM-DD/` using the local date when recording starts. Older takes in the parent folder remain available. Home shows the last 20 takes.
3. To work on an existing take instead, open or drop a mono or stereo PCM WAV, MP3 or FLAC file.
4. Click the waveform and choose **Set start here** or **Set end here** to keep the desired section. Choose **Studio Enhance** for adaptive processing, or **Clean up** for a simple rumble filter and quieter gaps. Switching effects replaces the previous effect and keeps the trim.
5. **Export WAV** creates a separate file from the selected version. Choose an unused name. Volume, mute and loop affect monitoring only. Resume session restores edits during this run. Export before quitting to keep edits. Reset edits reloads the original.

## Rename a recording

Open **Browse recordings** from Home or use the **Recordings** sidebar in the editor. Click the pencil beside a file, or focus the recording with Tab and press **F2**. Type a name and press **Enter** or click **Rename**. Press **Esc** to cancel.

SEDIT renames the file in its existing folder and keeps its extension. It won't overwrite another file. Playback and edits stay in place, and renamed takes keep their original recording order.

## Studio Enhance

1. Open a take and choose **Studio Enhance**. Select **Vocals**, **Guitar** or **Vocals + guitar**. Start at 65% strength and click **Enhance**. Adjust the settings and press **Update** to reprocess the original trim.
2. Press **A** for Original or **B** for Enhanced during playback. Both share the same playhead and trim. **Match loudness** affects listening only. Turn it off to preview the relative export levels.
3. Select **B** before exporting the enhanced WAV. **Normalize** aims for −18 LUFS with up to 12 dB of boost and a −1 dBTP ceiling. Loud peaks or low input levels may keep the result below target. With Normalize off, the engine aims to retain the input loudness within the same peak and gain limits. Very short or silent clips may have no measurable loudness.

The engine learns noise from steady quiet passages in each take. Leave a little room sound before singing or playing. Noise reduction is skipped if there is no usable quiet passage. Mic check is separate and retains no room recording. Processing uses local signal analysis and cannot recover missing bandwidth, isolate singers or undo severe distortion.

## Development

Use Rust stable, Xcode command line tools and Node 22.12+ with npm. Run npm ci, then npm run tauri dev. For microphone testing use the bundled app so macOS sees the privacy description.

```sh
npm run check
cargo test --release
sh tests/formats.sh
npm run tauri build -- --bundles app
```

The format check uses FFmpeg. The app is built in target/release/bundle/macos. Keep Tauri frontend and Rust dependencies on matching minor versions.

Recordings stop automatically at 32 million frames (11 min 7 s at 48 kHz). Imports have the same limit. Inputs use the first one or two channels of the selected floating-point audio device. Use a local Mac input for best results.

See [architecture](docs/architecture.md).
