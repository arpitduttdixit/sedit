# Audio path

1. React requests an audio path through the native picker or a webview drop event. The Rust load command probes the file and decodes packets with Symphonia. Mono is duplicated into two channels.
2. The decoder keeps stereo f32 frames in Rust. It sends metadata and at most 32,000 absolute peaks to the canvas. The canvas compresses the display amplitude for readability. Its height is not a calibrated level meter.
3. A worker owns the current clip and opens the default CPAL output on play. The callback reads immutable frames and uses atomics for transport controls. It performs linear interpolation when sample rates differ. Avoid allocation, I/O and locks in the callback.
4. The UI polls the position while playing. A compare-and-exchange prevents a stale playback position from overwriting a concurrent seek. Replacing a clip closes the prior worker. Failed imports leave the previous clip available.

## Capture and editing

AVFoundation checks permission when the user starts recording or runs the optional mic check. CPAL sends samples through a bounded single-producer, single-consumer buffer. A blocking worker writes to a new WAV file, refreshing the header every second. On stop, the worker releases the device, drains the buffer, and finalizes the file before opening the editor. A stopped or disconnected stream preserves collected frames.

Edits reload the original file with absolute trim positions, then optionally apply a 70 Hz high-pass filter and attenuate quiet gaps with a stereo-linked envelope. The export command writes the same processed clip heard during playback, before monitor volume. It refuses to replace an existing file.

Test the recording pipeline with cargo test, including synthetic pause and resume, final buffer draining and WAV decoding. Also check microphone consent, live levels, pause and stop on hardware before shipping.


## Recording names

The sidebar renames WAV, MP3 and FLAC files in the library root or its dated folders. The Rust command checks the source location and file type, accepts only a filename stem and uses macOS exclusive rename to prevent overwrites. Renaming updates the player path without replacing its audio buffers. The UI moves the edit history and resume pointer to the new path.

A new take uses its original filename timestamp until its first rename. Before changing the filename, SEDIT saves that timestamp as a big-endian 64-bit integer in the macOS extended attribute `com.sedit.desktop.capture-ms`. The library uses it for sorting, Recent takes and discard navigation. Audio samples are untouched. Copying a renamed take through a tool that strips extended attributes leaves playable audio but removes its managed take status.

## Studio Enhance

The optional mic check shares the recording device negotiation and verified clock. It drops startup audio, accumulates two seconds of room energy and three seconds of performance energy, and reports their RMS difference, plus the overall sample peak. The check never creates a take.

Studio renders run on a blocking worker after decoding and trimming, independently of CPAL capture. The Rust engine keeps the trimmed original and an equal-length processed buffer. It looks for runs of at least six nonzero quiet frames near the 10th percentile, at least 10 dB below the 90th percentile. It averages up to 48 representative windows. When that estimate is unavailable the noise mask stays at unity.

RealFFT analysis uses overlapping Hann windows, padded boundaries and a quarter-window hop. A common mask preserves stereo balance. Band energy controls broad EQ. Vocal mode attenuates excess high-frequency bursts. Guitar mode uses less suppression, a lower rumble cutoff and a slower compressor attack. EBU R128 metering supplies integrated loudness and estimated true peaks. The processor preserves the input rate and channels. No neural model is bundled.

The callback reads version and level-match flags once per buffer and ramps gains over 10 ms. Switching versions does not reload the source, seek or restart the stream. Export reads the selected clip directly, bypassing monitor gain and level matching. Settings are remembered per path for the current run. Clean up and Studio Enhance are mutually exclusive.

Run the full Rust tests with cargo test --release. Set SEDIT_STUDIO_FIXTURE to a local input path to exercise the optional additional decode, enhance and 24-bit WAV round trip. For hardware checks, test cancelling during mic startup and each phase, then record a new take and compare A and B over a sustained phrase.
