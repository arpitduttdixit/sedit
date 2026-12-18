# Audio path

1. React requests an audio path through the native picker or a webview drop event. The Rust load command probes the file and decodes packets with Symphonia. Mono is duplicated into two channels.
2. The decoder keeps stereo f32 frames in Rust. It sends metadata and at most 32,000 absolute peaks to the canvas. The canvas compresses the display amplitude for readability. Its height is not a calibrated level meter.
3. A worker owns the current clip and opens the default CPAL output on play. The callback reads immutable frames and uses atomics for transport controls. It performs linear interpolation when sample rates differ. Avoid allocation, I/O and locks in the callback.
4. The UI polls the position while playing. A compare-and-exchange prevents a stale playback position from overwriting a concurrent seek. Replacing a clip closes the prior worker. Failed imports leave the previous clip available.

## Development checks

Use rustfmt, Clippy, strict TypeScript and Prettier. Keep DSP independently testable with sample buffers. Verify the demo plays, the clock pauses, the cursor follows a seek, and Stop returns to zero. Check both opening and dropping a real file before release.

The first effect should have an instant bypass for listening comparisons. Keep the decoded source immutable and place effects before output volume so future offline export can reuse the same processing.
