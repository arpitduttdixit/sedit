# SEDIT 0.2.1

Offline macOS recording and editing for voice and guitar.

1. Select an input. Optionally run **Mic check** before you choose **Start recording**. Stay quiet for two seconds after startup, then sing or play for three. The check displays the verified input rate, room level, peak and contrast. It saves no audio. Grant microphone access when prompted. Watch the meter while playing. If the clipping warning appears, reduce the microphone gain.
2. Pause and resume as needed. **Stop & save** opens the take in the editor. Original 24-bit WAV files go into `~/Music/SEDIT/YYYY-MM-DD/` using the local date when recording starts. Older takes in the parent folder remain available. Home shows the last 20 takes.
3. To work on an existing take instead, open or drop a mono or stereo PCM WAV, MP3 or FLAC file.
4. Click the waveform and choose **Set start here** or **Set end here** to keep the desired section. Choose **Studio Enhance** for adaptive processing, or **Clean up** for a simple rumble filter and quieter gaps. Switching effects replaces the previous effect and keeps the trim.
5. **Export WAV** creates a separate file from the selected version. Choose an unused name. Master volume, mute and loop affect monitoring only. Resume session restores edits during this run. Export before quitting to keep edits. Reset edits reloads the original.

## Beat library

Open **Beat editor → Beat library**. Pick **Built-in**, **My beats** or **Favorites**, then search by name. Press the play icon to preview a pattern before recording or while paused. **Use** loads a working copy beside your four original slots. During recording, **Use** switches a running beat on the next step. When drums are stopped, press **Start beat** to hear your choice.

Choose **Save beat** to name a pattern after a song and keep its 16 steps, BPM and drum monitor volume on this Mac. A dot marks changes to a library copy. **Save** updates a personal beat, **Save as…** keeps a variation, and **Restore pattern** reloads the saved version. You can star, rename or delete entries in **My beats**. Previously recorded drum parts keep their own patterns.

The **Sweater Weather** preset loops the first four bars of the supplied chart at 124 BPM. Choose a bar number to edit that bar or **Follow** to display the bar currently playing. Saving a variation keeps all four bars together.

Try **Indie Dusk** for an original 94 BPM groove, or **Bare Pulse** for a simple kick to practice with.

## Play along with drums

1. Connect headphones and select them as the Mac sound output. Wired headphones help keep the timing tight. Speakers can leak drum sounds into the microphone.
2. Open **Beat editor** from Home. Use **Preview beat** to listen without starting a recording. Each of the four slots remembers its own tempo (50–200 BPM) and pattern on this Mac. The fourth starts empty. Click any square to add or remove a kick, snare, hi-hat, clap or tom. Each group of four squares spans one beat. Try editing while the preview plays.
3. Check **Play when recording** to start your beat once the mic is ready, or use **Start beat** during a take. **Pause** freezes the take and opens the editor. Preview freely without adding audio to the take. Check **Play on resume** to continue with drums. An unchanged beat resumes where it paused, and a new pattern starts on its first step. During recording, open the beat editor to add or remove hits, change BPM or switch patterns while the beat plays. Changes take effect on the next sixteenth note, keeping your place in the bar. Clearing the grid makes the drums silent until you add a hit. Earlier parts of the take keep the pattern you played.
4. For a take with drums, use **Drums on/off** above the waveform to compare, and adjust the drum mix level separately from the recording monitor. Trimming the audio keeps the drum part aligned with the remaining section.
5. **Export WAV** offers **With drums** at the displayed drum level or **Without drums**, independently of the playback switch. The original WAV contains only the mic signal. Takes with no recorded drum part use the ordinary export flow.

Each take can store up to 256 drum starts and pattern or tempo changes combined. At the limit, the current beat keeps playing until you stop it. SEDIT keeps drum timing in Mac file metadata. It stays with the original when you rename a take. Copying through a service that strips extended attributes can remove the drum part. Export a mixed WAV to share the result.

## Rename a recording

Open **Browse recordings** from Home or use the **Recordings** sidebar in the editor. Click the pencil beside a file, or focus the recording with Tab and press **F2**. Type a name and press **Enter** or click **Rename**. Press **Esc** to cancel.

SEDIT renames the file in its existing folder and keeps its extension. It won't overwrite another file. Playback and edits stay in place, and renamed takes keep their original recording order.

## Enhance after recording

The switch in the top bar starts off. Leave it off to hear the original WAV, or turn it on before **Stop & save**. You can change it during a take, even while paused. SEDIT remembers the setting for future recordings.

Choose **AI · Solo vocals** for a voice alone, **Vocals + guitar** for both together, or one of the other standard modes. The default is **Vocals + guitar**. SEDIT opens the saved WAV for playback and prepares the enhanced version in the background at 65% strength with normalization on. You can listen, seek, adjust drums or export the original while it works. Cancel, edit the audio, open another take or start recording to stop the pending enhancement. The original WAV stays untouched.

When enhancement finishes, **A · Original** stays selected at the current playback position and volume. Press **B** to hear **Enhanced**, or **A** to return to the original. Turn on **Match loudness** to compare the sound at similar volumes. To keep the enhanced copy, select **B** and choose **Export WAV** before quitting.

## Studio Enhance

1. Open a take and choose **Studio Enhance**. Select **Vocals**, **Guitar** or **Vocals + guitar**. Start at 65% strength and click **Enhance**. Adjust the settings and press **Update** to reprocess the original trim.
2. Press **A** for Original or **B** for Enhanced during playback. Both share the same playhead and trim. **Match loudness** affects listening only. Turn it off to preview the relative export levels.
3. Select **B** before exporting the enhanced WAV. **Normalize** aims for −18 LUFS with up to 12 dB of boost and a −1 dBTP ceiling. Loud peaks or low input levels may keep the result below target. With Normalize off, the engine aims to retain the input loudness within the same peak and gain limits. Very short or silent clips may have no measurable loudness.

The three standard modes learn noise from steady quiet passages in each take. Leave a little room sound before singing or playing. Noise reduction is skipped if there is no usable quiet passage. Mic check is separate and retains no room recording. Processing uses local signal analysis and cannot recover missing bandwidth, isolate singers or undo severe distortion.

### Optional AI restoration for solo vocals

On macOS 13 or newer, a build with the bundled model offers **Studio Enhance → AI · Solo vocals**. Try **Restore** at 65% strength, then compare with A and B. If an effect is already active, click **Update**. Strength controls how much background sound to reduce. AI estimates which frequencies contain voice. SEDIT applies gentle cuts to the original recording, preserving its phase. Try reducing strength if a breath or note sounds too quiet. Use **Vocals + guitar** for a shared microphone because the model may suppress instruments or alter the singer’s tone. The first run may take longer while Core ML prepares the model. Cancel stops after the current operation and leaves the previous edit in place.

This mode runs [Smule Renaissance Small](https://huggingface.co/smulelabs/Smule-Renaissance-Small) on the Mac. It requires no account, network access or Python at runtime. It keeps the source sample rate, length and channel count. The AI analyzes each channel and the filter applies the same gain to both channels to preserve stereo balance. Original recordings remain untouched.

## Development

Use Rust stable, Xcode command line tools and Node 22.12+ with npm. Run npm ci, then npm run tauri dev. For microphone testing use the bundled app so macOS sees the privacy description.

```sh
npm run check
node --experimental-strip-types --test tests/beats.mjs
cargo test --release
sh tests/formats.sh
npm run tauri build -- --bundles app
```

The model is optional and kept out of Git. To prepare it from a fresh checkout, install Xcode and run the following from the project root before the Tauri build. The example uses uv with an isolated Python environment. The script downloads the pinned model definition and weights and verifies both digests before conversion.

```sh
uv run --python 3.12 --with torch==2.8.0 --with numpy==2.2.6 --with coremltools==9.0 python scripts/prepare_vocals.py
npm run tauri build -- --bundles app
```

Without the compiled resource, AI vocals is disabled and the standard modes still work. The model license is included in [Smule-LICENSE.txt](src-tauri/models/Smule-LICENSE.txt).

The format check uses FFmpeg. The app is built in target/release/bundle/macos. Keep Tauri frontend and Rust dependencies on matching minor versions.

Recordings stop automatically at 32 million frames (11 min 7 s at 48 kHz). Imports have the same limit. Inputs use the first one or two channels of the selected floating-point audio device. Use a local Mac input for best results.

See [architecture](docs/architecture.md).
