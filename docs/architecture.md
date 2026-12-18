# Audio path

1. React requests an audio path through the native picker or a webview drop event. The Rust load command probes the file and decodes packets with Symphonia. Mono is duplicated into two channels.
2. The decoder keeps stereo f32 frames in Rust. It sends metadata and at most 32,000 absolute peaks to the canvas. The canvas compresses the display amplitude for readability. Its height is not a calibrated level meter.
3. A worker owns the current clip and opens the default CPAL output on play. The callback reads immutable frames and uses atomics for transport controls. It performs linear interpolation when sample rates differ. Avoid allocation, I/O and locks in the callback.
4. The UI polls the position while playing. A compare-and-exchange prevents a stale playback position from overwriting a concurrent seek. Replacing a clip closes the prior worker. Failed imports leave the previous clip available.

## Capture and editing

AVFoundation prompts only on record. CPAL sends samples through a bounded single-producer, single-consumer buffer. A blocking worker writes to a new WAV file, refreshing the header every second. On stop, the worker releases the device, drains the buffer, and finalizes the file before opening the editor. A stopped or disconnected stream preserves collected frames.

Edits reload the original file with absolute trim positions, then optionally apply a 70 Hz high-pass filter and attenuate quiet gaps with a stereo-linked envelope. The export command writes the same processed clip heard during playback, before monitor volume. It refuses to replace an existing file.

Test the recording pipeline with cargo test, including synthetic pause and resume, final buffer draining and WAV decoding. Also check microphone consent, live levels, pause and stop on hardware before shipping.
