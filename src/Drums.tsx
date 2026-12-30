import { invoke } from "@tauri-apps/api/core";
import {
  ChevronDown,
  ChevronUp,
  Drum,
  Play,
  Square,
  Volume2,
  X,
} from "lucide-react";
import { useState, useEffect, useRef } from "react";

export type DrumMix = { enabled: boolean; volume: number };
export const defaultMix: DrumMix = { enabled: true, volume: 35 };

function DrumLevel({
  value,
  change,
  disabled,
}: {
  value: number;
  change: (v: number) => void;
  disabled: boolean;
}) {
  return (
    <label className="drum-level" title="Drum volume">
      <Volume2 />
      <input
        type="range"
        aria-label="Drum volume"
        min={1}
        max={100}
        value={value}
        disabled={disabled}
        style={{
          background:
            "linear-gradient(90deg,#b69aff " +
            value +
            "%,#494558 " +
            value +
            "%)",
        }}
        onChange={(event) => change(Number(event.target.value))}
      />
      <code>{value}%</code>
    </label>
  );
}

const instruments = ["Kick", "Snare", "Hi-hat", "Clap", "Tom"];
const subdivisions = [
  "1",
  "e",
  "&",
  "a",
  "2",
  "e",
  "&",
  "a",
  "3",
  "e",
  "&",
  "a",
  "4",
  "e",
  "&",
  "a",
];
type Beat = { bpm: number; rows: number[] };
const mask = (...steps: number[]) =>
  steps.reduce((bits, n) => bits | (1 << (n - 1)), 0);
const initial: Beat[] = [
  {
    bpm: 96,
    rows: [mask(1, 9), mask(5, 13), mask(1, 3, 5, 7, 9, 11, 13, 15), 0, 0],
  },
  {
    bpm: 78,
    rows: [mask(1, 7, 12), mask(9), mask(1, 4, 7, 11, 15, 16), 0, mask(6, 14)],
  },
  {
    bpm: 124,
    rows: [mask(1, 5, 9, 13), 0, mask(3, 7, 11, 15), mask(5, 13), 0],
  },
  { bpm: 100, rows: [0, 0, 0, 0, 0] },
];
const storageKey = "sedit.beatEditor.v1";
function validTempo(bpm: number) {
  return Number.isInteger(bpm) && bpm >= 50 && bpm <= 200;
}
function readBeats() {
  try {
    const data = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    if (
      Array.isArray(data?.beats) &&
      data.beats.length === initial.length &&
      Number.isInteger(data.index) &&
      data.index >= 0 &&
      data.index < initial.length &&
      data.beats.every(
        (b: Beat) =>
          validTempo(b.bpm) &&
          Array.isArray(b.rows) &&
          b.rows.length === instruments.length &&
          b.rows.every((n) => Number.isInteger(n) && n >= 0 && n <= 65535),
      )
    ) {
      return data as { beats: Beat[]; index: number };
    }
  } catch {
    /* Use the starting grid if preferences are unavailable. */
  }
  return { beats: initial, index: 0 };
}
function grooveOf(b: Beat) {
  return { bpm: b.bpm, pattern: { steps: b.rows } };
}

export function useBeatEditor(
  warn: (message: string) => void,
  recording: boolean,
) {
  const [bank, setBank] = useState(readBeats);
  const { beats, index } = bank;
  const current = beats[index];
  const [volume, setVolume] = useState(defaultMix.volume);
  const [preview, setPreview] = useState(false);
  const [step, setStep] = useState(0);
  const [armed, arm] = useState(false);
  const [expanded, expand] = useState(false);
  const [tempoDraft, draft] = useState<string | null>(null);
  const valid = tempoDraft === null;
  const playable = valid && current.rows.some(Boolean);
  const frozen = useRef<Beat | null>(null);
  useEffect(() => {
    try {
      localStorage.setItem(storageKey, JSON.stringify(bank));
    } catch {
      /* Session only. */
    }
  }, [bank]);
  useEffect(() => {
    if (!preview) return;
    let cancelled = false;
    const timer = setInterval(async () => {
      try {
        const position = await invoke<number>("preview_step");
        if (cancelled) return;
        setStep(position);
        if (position < 0) setPreview(false);
      } catch (e) {
        if (!cancelled) {
          setPreview(false);
          warn(String(e));
        }
      }
    }, 40);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [preview, warn]);

  function audition(next: Beat | null, level = volume) {
    setPreview(!!next);
    if (!next || !preview) setStep(0);
    return invoke("preview_beats", {
      groove: next ? grooveOf(next) : null,
      volume: level,
    }).catch((e) => {
      setPreview(false);
      warn(String(e));
    });
  }
  function choose(next: number, beat = beats[next]) {
    draft(null);
    setBank({
      index: next,
      beats: beats.map((b, i) => (i === next ? beat : b)),
    });
    if (preview) void audition(beat);
    // The monitor ignores edits when stopped, even if the last meter reading
    // still showed a playing step. Only Start beat can open a new stream.
    else if (recording)
      void live(beat, volume, "edit").catch((e) => warn(String(e)));
  }
  function tempo(text: string) {
    if (validTempo(Number(text)))
      choose(index, { ...current, bpm: Number(text) });
    else draft(text);
  }
  function flip(row: number, column: number) {
    choose(index, {
      ...current,
      rows: current.rows.map((bits, i) =>
        row === i ? bits ^ (1 << column) : bits,
      ),
    });
  }
  function live(
    next: Beat | null,
    level = volume,
    action: "set" | "edit" | "volume" = "set",
  ) {
    return invoke("monitor_beats", {
      groove: next ? grooveOf(next) : null,
      volume: level,
      change: action !== "volume",
      edit: action === "edit",
    });
  }
  function level(v: number, active: boolean) {
    setVolume(v);
    if (preview) void audition(current, v);
    if (active) void live(null, v, "volume").catch((e) => warn(String(e)));
  }
  async function stopPreview() {
    if (preview) await audition(null);
    setStep(0);
  }
  function enterPause(active: boolean) {
    frozen.current = active ? current : null;
    arm(active);
    expand(true);
  }
  async function prepareResume() {
    await stopPreview();
    const next = armed && playable ? current : null;
    if (next !== frozen.current) await live(next);
    else if (next) await live(null, volume, "volume");
    expand(false);
  }
  function reset() {
    void audition(null);
    draft(null);
    arm(false);
    expand(false);
  }
  return {
    beats,
    index,
    current,
    volume,
    preview,
    step,
    armed,
    arm,
    expanded,
    expand,
    tempoDraft,
    valid,
    playable,
    choose,
    tempo,
    flip,
    level,
    enterPause,
    prepareResume,
    reset,
    stopPreview,
    selected: armed && playable ? grooveOf(current) : null,
    togglePreview: () => audition(preview ? null : current),
    toggleLive: (on: boolean) =>
      live(on ? current : null).catch((e) => warn(String(e))),
  };
}

export function LiveDrums({
  editor,
  recording,
  ready,
  paused,
  finishing,
  beat,
}: {
  editor: ReturnType<typeof useBeatEditor>;
  recording: boolean;
  ready: boolean;
  paused: boolean;
  finishing: boolean;
  beat: number;
}) {
  const e = editor;
  const previewMode = !recording || paused;
  const step = previewMode ? e.step : beat;
  const playing = previewMode ? e.preview : beat > 0;
  const locked = finishing || (recording && !ready) || step === 18;
  const open = e.expanded;
  return (
    <div
      className={"live-drums" + (open ? " expanded" : "")}
      role="group"
      aria-label="Drum machine"
    >
      <div className="drum-bar">
        <button
          className="drum-label"
          aria-expanded={open}
          onClick={() => e.expand(!open)}
        >
          <Drum /> {open ? "Beat editor" : "Beat " + (e.index + 1)}{" "}
          {open ? <ChevronUp /> : <ChevronDown />}
        </button>
        <label className="drum-tempo">
          <input
            type="number"
            min={50}
            max={200}
            aria-label="Tempo in beats per minute"
            aria-invalid={!e.valid}
            value={e.tempoDraft ?? e.current.bpm}
            disabled={locked}
            onChange={(ev) => e.tempo(ev.target.value)}
            onBlur={() => {
              if (!e.valid) e.tempo(String(e.current.bpm));
            }}
          />{" "}
          BPM
        </label>
        <div className="pulse" aria-hidden="true">
          {[0, 1, 2, 3].map((n) => (
            <span
              key={n}
              className={n === Math.floor((step - 1) / 4) ? "hit" : ""}
            />
          ))}
        </div>
        <DrumLevel
          value={e.volume}
          change={(v) => e.level(v, !previewMode && playing)}
          disabled={finishing}
        />
        <button
          className="drum-start"
          disabled={
            finishing ||
            (!previewMode && (!ready || beat === -2)) ||
            (!playing && !e.playable)
          }
          aria-pressed={playing}
          onClick={() =>
            previewMode ? e.togglePreview() : e.toggleLive(!playing)
          }
        >
          {playing ? (
            <Square fill="currentColor" />
          ) : (
            <Play fill="currentColor" />
          )}
          {previewMode
            ? playing
              ? "Stop preview"
              : "Preview beat"
            : playing
              ? "Stop beat"
              : "Start beat"}
        </button>
      </div>
      {open && (
        <>
          <div className="beat-bank" role="group" aria-label="Saved beats">
            {e.beats.map((b, i) => (
              <button
                key={i}
                disabled={locked}
                aria-pressed={i === e.index}
                onClick={() => e.choose(i)}
              >
                Beat {i + 1}
                <small>{b.rows.some(Boolean) ? b.bpm + " BPM" : "Empty"}</small>
              </button>
            ))}
          </div>
          <div
            className="step-grid"
            role="group"
            aria-label="16 step drum pattern"
          >
            <div className="step-row counts">
              <span>4 / 4</span>
              {subdivisions.map((label, i) => (
                <span key={i} className={step === i + 1 ? "current" : ""}>
                  {label}
                </span>
              ))}
            </div>
            {instruments.map((name, row) => (
              <div className={"step-row row-" + row} key={name}>
                <span>{name}</span>
                {subdivisions.map((_, i) => (
                  <button
                    key={i}
                    disabled={locked}
                    aria-label={name + " step " + (i + 1)}
                    aria-pressed={!!(e.current.rows[row] & (1 << i))}
                    className={step === i + 1 ? "current" : ""}
                    onClick={() => e.flip(row, i)}
                  />
                ))}
              </div>
            ))}
          </div>
        </>
      )}
      <div className="beat-options">
        <span className="drum-help" role="status">
          {!e.valid
            ? "Choose 50–200 BPM."
            : step === 18
              ? "Change limit reached. The current beat will keep playing."
              : step === -2
                ? "Drum section limit reached."
                : step < 0
                  ? "Check the sound output and try again."
                  : step === 17
                    ? "Starting drums…"
                    : !e.playable
                      ? "Select steps to add hits."
                      : playing && open
                        ? "Edit as you play. Changes start on the next step."
                        : open
                          ? "Click steps to add or remove hits."
                          : "Open the beat editor to customize."}
        </span>
        {previewMode && (
          <label>
            <input
              type="checkbox"
              checked={e.armed && e.playable}
              disabled={finishing || !e.playable}
              onChange={(ev) => e.arm(ev.target.checked)}
            />
            {paused ? "Play on resume" : "Play when recording"}
          </label>
        )}
        {open && (
          <button
            disabled={locked}
            onClick={() => e.choose(e.index, initial[e.index])}
            title="Restore this beat’s starting pattern and tempo"
          >
            Restore pattern
          </button>
        )}
      </div>
    </div>
  );
}

export function PlaybackDrums({
  mix,
  change,
  busy,
}: {
  mix: DrumMix;
  change: (value: DrumMix) => void;
  busy: boolean;
}) {
  return (
    <div className="playback-drums">
      <button
        disabled={busy}
        aria-pressed={mix.enabled}
        title="Toggle drums for playback"
        onClick={() => change({ ...mix, enabled: !mix.enabled })}
      >
        <Drum />
        Drums {mix.enabled ? "on" : "off"}
      </button>
      <DrumLevel
        value={mix.volume}
        disabled={busy}
        change={(volume) => change({ ...mix, volume })}
      />
    </div>
  );
}

export function DrumExport({
  volume,
  save,
  close,
}: {
  volume: number;
  save: (include: boolean) => void;
  close: () => void;
}) {
  return (
    <dialog
      className="drum-export"
      aria-labelledby="export-title"
      ref={(node) => {
        if (node && !node.open) node.showModal();
      }}
      onCancel={close}
    >
      <div className="row">
        <Drum />
        <h2 id="export-title">Export WAV</h2>
        <div className="fill" />
        <button aria-label="Cancel export" onClick={close}>
          <X />
        </button>
      </div>
      <p>Include drums at {volume}% in the exported copy?</p>
      <div className="row">
        <button className="discard-cancel" onClick={() => save(false)}>
          Without drums
        </button>
        <button className="open" onClick={() => save(true)}>
          With drums
        </button>
      </div>
    </dialog>
  );
}
