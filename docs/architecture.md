# Audio path

1. React requests an audio path through the native picker or a webview drop event. The Rust load command probes the file and decodes packets with Symphonia. Mono is duplicated into two channels.
2. The decoder keeps stereo f32 frames in Rust. It sends metadata and at most 32,000 absolute peaks to the canvas. The canvas compresses the display amplitude for readability. Its height is not a calibrated level meter.
3. A worker owns the current clip and opens the default CPAL output on play. The callback reads immutable frames and uses atomics for transport controls. It performs linear interpolation when sample rates differ. Avoid allocation, I/O and locks in the callback.
4. The UI polls the position while playing. A compare-and-exchange prevents a stale playback position from overwriting a concurrent seek. Replacing a clip closes the prior worker. Failed imports leave the previous clip available.

## Capture and editing

AVFoundation checks permission when the user starts recording or runs the optional mic check. CPAL sends samples through a bounded single-producer, single-consumer buffer. A blocking worker writes to a new WAV file, refreshing the header every second. On stop, the worker releases the device, drains the buffer, and finalizes the file before opening the editor. A stopped or disconnected stream preserves collected frames.

Edits reload the original file with absolute trim positions, then optionally apply a 70 Hz high-pass filter and attenuate quiet gaps with a stereo-linked envelope. The export command writes the same processed clip heard during playback, before monitor volume. It refuses to replace an existing file.

Test the recording pipeline with cargo test, including synthetic pause and resume, final buffer draining and WAV decoding. Also check microphone consent, live levels, pause and stop on hardware before shipping.


## Live drums

The Beat editor keeps four quick slots and an optional working copy in `sedit.beatEditor.v1`. Old slots without a monitor level default to 35%. The separate `sedit.beatLibrary.v1` stores named snapshots and favorite IDs locally. Built-in IDs are stable, and changing a working copy leaves the library entry intact until an explicit save. The audio engine receives the selected pattern and volume independently of its library name. Each pattern has a BPM and one or four bars. Each bar has five 16-bit masks for kick, snare, hi-hat, clap and tom. A low bit marks the first sixteenth of the bar. The clock selects the bar at each step for both monitoring and replay. A positive position encodes the zero-based bar in the upper byte and the one-based step in the lower byte. Single-bar positions and status codes are unchanged. The original named drum patterns remain readable for previously saved takes.

Preview has its own output clock and never opens the microphone. Changes reach the running preview through a single-producer queue. Both preview and recording apply the latest pending grid or BPM change at the next sixteenth, preserving the step number. The clock carries fractional frames between steps. Four recent hits retain their original sounds until their tails finish. The preview stops before starting or resuming a take. Only the recording monitor contributes saved regions, so auditioning a pattern while paused cannot advance the recorded part.

The recording worker sends start and stop requests to a dedicated monitor thread. It opens a separate default output stream only for a requested groove. Its callback reads atomic recording state and a precomputed percussion kit. A paused recording freezes the groove. The first active output buffer anchors each region to the number of frames accepted by the microphone callback. No monitor samples enter the WAV writer. A separate output clock or Bluetooth buffering can introduce a timing offset, so check latency with real hardware.

A second bounded queue logs the initial groove and each applied change by step number. Only the latest edit before a tick counts, and reverting to the currently playing groove adds no entry. A full queue keeps the last saved groove playing. On save SEDIT stores up to 256 starts and edits combined as JSON in the macOS extended attribute `com.sedit.desktop.drums-v1`. Each region has a start and exclusive end in source frames, pattern, tempo and optional step changes. Older regions default to no changes. Playback and export reconstruct the steps at the source sample rate. Discard drops the regions with the take. The app validates and bounds the metadata when opening a recording.

The editor evaluates each pattern by absolute frame including the original trim offset. Both playback and export use the same drum generator and soft overload protection after the selected voice processing. The monitor level, playback drum switch and export choice are independent. The export dialog uses the editor drum slider for the mixed version. An export is a standalone WAV without drum metadata.

## Recording names

The sidebar renames WAV, MP3 and FLAC files in the library root or its dated folders. The Rust command checks the source location and file type, accepts only a filename stem and uses macOS exclusive rename to prevent overwrites. Renaming updates the player path without replacing its audio buffers. The UI moves the edit history and resume pointer to the new path.

A new take uses its original filename timestamp until its first rename. Before changing the filename, SEDIT saves that timestamp as a big-endian 64-bit integer in the macOS extended attribute `com.sedit.desktop.capture-ms`. The library uses it for sorting, Recent takes and discard navigation. Audio samples are untouched. Copying a renamed take through a tool that strips extended attributes leaves playable audio but removes its managed take status.

## Studio Enhance

**Enhance after recording** stores an enabled preset in local storage. A missing preference means off. The recorder snapshots the current selection at **Stop & save** because the asynchronous capture command can outlive changes to the switch. Only a completed save with a returned path can trigger automatic processing. The editor loads the original first. A separate worker renders from the player’s immutable clip and publishes a complete version through a OnceLock. The callback reads it once per buffer. Playback stays on A with loudness matching off until the listener chooses otherwise. Player IDs scope cancellation and progress to one load, even if the file is renamed or reopened. The UI ignores stale results after navigation, edits or cancellation. Failure leaves the original playing. Capture, mic checks, discarded takes and opening unrelated files remain independent of the preference.

For a regression check, start with the switch off and verify a saved take opens unprocessed. Enable AI while paused and save, then compare A and B without moving the playhead. Start a new take, disable enhancement and save. Verify that the new take opens unprocessed and that the previous one retains both versions during the session. Repeat with AI enabled and cancel during playback. Check that playback continues on the original. Switch takes mid-render and verify the earlier result never appears on the new player.

The optional mic check shares the recording device negotiation and verified clock. It drops startup audio, accumulates two seconds of room energy and three seconds of performance energy, and reports their RMS difference, plus the overall sample peak. The check never creates a take.

Studio renders run on a blocking worker after decoding and trimming, independently of CPAL capture. The Rust engine keeps the trimmed original and an equal-length processed buffer. It looks for runs of at least six nonzero quiet frames near the 10th percentile, at least 10 dB below the 90th percentile. It averages up to 48 representative windows. When that estimate is unavailable the noise mask stays at unity.

RealFFT analysis uses overlapping Hann windows, padded boundaries and a quarter-window hop. A common mask preserves stereo balance. Band energy controls broad EQ. Vocal mode attenuates excess high-frequency bursts. Guitar mode uses less suppression, a lower rumble cutoff and a slower compressor attack. EBU R128 metering supplies integrated loudness and estimated true peaks. The processor preserves the input rate and channels. The standard modes work without the optional neural model.

The callback reads version and level-match flags once per buffer and ramps gains over 10 ms. Switching versions does not reload the source, seek or restart the stream. Export reads the selected clip directly, bypassing monitor gain and level matching. Settings are remembered per path for the current run. Clean up and Studio Enhance are mutually exclusive.

Run the full Rust tests with cargo test --release. Set SEDIT_STUDIO_FIXTURE to a local input path to exercise the optional additional decode, enhance and 24-bit WAV round trip. For hardware checks, test cancelling during mic startup and each phase, then record a new take and compare A and B over a sustained phrase.


## AI solo vocals

The optional resource comes from [Smule Renaissance Small](https://huggingface.co/smulelabs/Smule-Renaissance-Small/tree/12024e3250ace99e566662a2963e6158d104e69c). The build script converts only the spectral prediction network to a fixed Core ML shape of 1 × 2,049 × 192 × 2. The app loads that compiled model from its resources on demand. The Objective-C bridge retains one model per render and checks the returned layout before copying float samples. Python and the source checkpoint are absent from the app.

Rust reads eight seconds per section with additional boundary samples, advances six seconds and blends the shared two seconds with a raised cosine. Each channel uses delay-compensated resampling to 48 kHz, a 60 Hz high-pass, peak scaling and a centered 4,096-sample Hann transform with a 2,048-sample hop. After inference, inverse transforms divide by the squared-window sum. Resampling back and cropping at native sample indices preserve the recording clock. The model does not run in the CPAL callback.

The AI prediction guides a noise filter. Its waveform never enters the playback mix. SEDIT compares the loudness-adjusted prediction and the original in five-bin neighborhoods at the source rate. A shared positive gain attenuates the original complex spectra, preserving their phase and stereo balance. Gains return to unity with a 9 ms time constant and move toward attenuation over 85 ms. At maximum strength, attenuation is capped at about 16 dB. The standard EQ, compressor and de-esser stay off in this mode. Normalization, the true-peak guard, A/B controls and WAV export work as in the standard modes. The UI serializes loads. Cancellation is cooperative, checked between sections and before replacing the player.

For the local integration test, set SEDIT_VOCAL_FIXTURE to a non-silent solo vocal WAV and run `cargo test --release native_vocal_roundtrip -- --ignored --nocapture`. Set SEDIT_MODEL to a compiled Renaissance.mlmodelc directory to test a bundled model instead of the development copy. The test decodes a temporary export and checks timing, channels, peak bounds and sample agreement. Review musical quality with a level-matched listening comparison.
