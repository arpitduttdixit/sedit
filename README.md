# SEDIT

An offline macOS player and waveform viewer for guitar and vocal takes. Version 0.1.0 is the first step toward a non-destructive audio editor. It opens one recording at a time and never writes to the source.

## Listen

Launch SEDIT and press Space to hear Afterglow, a 24-second plucked-string study synthesized locally. Choose **Open audio** or drop a mono or stereo PCM WAV, MP3 or FLAC file. Click or drag on the waveform to seek. Zoom advances one screen at a time during playback. Loop repeats the whole file.

| Keys | Action |
| --- | --- |
| ⌘ O | Open recording |
| Space | Play or pause |
| ← / → | Seek five seconds |
| L | Toggle loop |
| M | Mute or restore volume |
| Esc | Stop and rewind |

## Develop

Use a Mac with Xcode command line tools, Rust stable and Node 22.12+ with npm. The first build needs network access.

```sh
npm ci
npm run tauri dev
```

Run the desktop development command for native audio and file access. Run each of these from the repository root before a release.

```sh
npm run check
cargo test --release
sh tests/formats.sh
npm run tauri build -- --bundles app
```

The format test requires FFmpeg. The local build appears at `target/release/bundle/macos/SEDIT.app`. Keep Tauri's frontend and Rust dependencies on matching minor versions. Commit both lockfiles.

## Scope

Recordings are decoded into memory with a limit of 32 million frames (about 11 minutes at 48 kHz). Playback targets a floating-point Mac sound device. Switching devices may require pausing and restarting playback. Recording, effects, edits and export are future work.

See [architecture](docs/architecture.md) for playback and testing details.
