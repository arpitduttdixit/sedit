# SEDIT 0.2.1

Offline macOS recording and editing for voice and guitar.

1. Select an input and choose **Start recording**. Grant microphone access when prompted. Watch the meter while playing. If the clipping warning appears, reduce the microphone gain.
2. Pause and resume as needed. **Stop & save** opens the take in the editor. Original 24-bit WAV files go into `~/Music/SEDIT/YYYY-MM-DD/` using the local date when recording starts. Older takes in the parent folder remain available. Home shows the last 20 takes.
3. To work on an existing take instead, open or drop a mono or stereo PCM WAV, MP3 or FLAC file.
4. Click the waveform and choose **Set start here** or **Set end here** to keep the desired section. Toggle **Clean up** during playback to compare. It rolls off low rumble and reduces background sound during quiet gaps. It cannot restore clipped peaks or isolate vocals.
5. **Export WAV** creates a separate file. Choose an unused name. Volume, mute and loop affect monitoring only. Resume session restores edits during this run. Export before quitting to keep edits. Reset edits reloads the original.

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
