import { invoke } from "@tauri-apps/api/core";
import {
  ChevronDown,
  ChevronUp,
  Library,
  Save,
  Drum,
  Play,
  Square,
  Volume2,
  X,
} from "lucide-react";
import { useState, useEffect, useRef } from "react";

import { BeatLibrary, type LibraryMode } from "./BeatLibrary";
import {
  bankKey,
  barsOf,
  grooveOf,
  hasHits,
  toggleHit,
  samePattern,
  libraryKey,
  builtins,
  initial,
  instruments,
  readBeats,
  readCollection,
  sameBeat,
  snapshot,
  validTempo,
  type Beat,
  type Collection,
  type Entry,
} from "./beats";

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

export function useBeatEditor(
  warn: (message: string) => void,
  recording: boolean,
) {
  const [bank, setBank] = useState(readBeats);
  const { beats, index } = bank;
  const current = beats[index];
  const { volume } = current;
  const [collection, setCollection] = useState(readCollection);
  const [message, setMessage] = useState("");
  const sourceId = beats[initial.length]?.sourceId;
  const working =
    builtins.find((b) => b.id === sourceId) ??
    collection.saved.find((b) => b.id === sourceId);
  const source = index === initial.length ? working : undefined;
  function storeCollection(next: Collection) {
    try {
      localStorage.setItem(libraryKey, JSON.stringify(next));
      setCollection(next);
    } catch {
      throw Error(
        "Couldn’t save the beat library. Check available storage on this Mac.",
      );
    }
  }
  const [preview, setPreview] = useState(false);
  const [step, setStep] = useState(0);
  const [armed, arm] = useState(false);
  const [expanded, expand] = useState(false);
  const [tempoDraft, draft] = useState<string | null>(null);
  const valid = tempoDraft === null;
  const playable = valid && hasHits(current);
  const frozen = useRef<Beat | null>(null);
  useEffect(() => {
    try {
      localStorage.setItem(bankKey, JSON.stringify(bank));
    } catch {
      /* Session only. */
    }
  }, [bank]);
  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => setMessage(""), 2500);
    return () => clearTimeout(timer);
  }, [message]);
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
    setMessage("");
    const updated = [...beats];
    updated[next] = beat;
    setBank({ index: next, beats: updated });
    if (preview) void audition(beat, beat.volume);
    // The monitor ignores edits when stopped, even if the last meter reading
    // still showed a playing step. Only Start beat can open a new stream.
    else if (recording)
      void live(beat, beat.volume, "edit").catch((e) => warn(String(e)));
  }
  function loadEntry(entry: Entry) {
    choose(initial.length, { ...snapshot(entry.beat), sourceId: entry.id });
    expand(true);
  }
  function tempo(text: string) {
    if (validTempo(Number(text)))
      choose(index, { ...current, bpm: Number(text) });
    else draft(text);
  }
  function flip(row: number, column: number, bar: number) {
    choose(index, toggleHit(current, bar, row, column));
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
    setBank({
      index,
      beats: beats.map((b, i) => (i === index ? { ...b, volume: v } : b)),
    });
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
    const previous = frozen.current;
    if (next && previous && samePattern(next, previous))
      await live(null, volume, "volume");
    else if (next || previous) await live(next);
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
    collection,
    storeCollection,
    source,
    working,
    loadEntry,
    audition,
    message,
    setMessage,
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
  const position = previewMode ? e.step : beat;
  const step = position > 0 ? position & 255 : position;
  const [pinned, setPinned] = useState<number | null>(null);
  const multi = !!e.current.extraBars;
  const playingBar = multi && position > 0 ? position >>> 8 : 0;
  const bar = multi ? (pinned ?? playingBar) : 0;
  const rows = barsOf(e.current)[bar];
  useEffect(() => setPinned(null), [e.index, e.current.sourceId]);
  const playing = previewMode ? e.preview : beat > 0;
  const locked = finishing || (recording && !ready) || step === 18;
  const open = e.expanded;
  const [library, setLibrary] = useState<LibraryMode | null>(null);
  const personal = e.source && e.collection.saved.includes(e.source);
  const changed = e.source && !sameBeat(e.current, e.source.beat);
  const slotName = (i: number) =>
    i === initial.length ? (e.working?.name ?? "Unsaved") : "Beat " + (i + 1);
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
          <Drum /> {open ? "Beat editor" : <span>{slotName(e.index)}</span>}{" "}
          {open ? <ChevronUp /> : <ChevronDown />}
        </button>
        <button
          className="open-beat-library"
          disabled={locked}
          onClick={() => {
            void e.stopPreview();
            setLibrary("browse");
          }}
        >
          <Library />
          Beat library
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
          <div
            className={
              "beat-bank" +
              (e.beats.length > initial.length ? " with-copy" : "")
            }
            role="group"
            aria-label="Beat slots"
          >
            {e.beats.map((b, i) => (
              <button
                key={i}
                disabled={locked}
                aria-pressed={i === e.index}
                onClick={() => e.choose(i)}
              >
                <span title={slotName(i)}>
                  {slotName(i)}
                  {i === e.index && changed ? " •" : ""}
                </span>
                <small>{hasHits(b) ? b.bpm + " BPM" : "Empty"}</small>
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
                <span
                  key={i}
                  className={
                    bar === playingBar && step === i + 1 ? "current" : ""
                  }
                >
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
                    aria-pressed={!!(rows[row] & (1 << i))}
                    className={
                      bar === playingBar && step === i + 1 ? "current" : ""
                    }
                    onClick={() => e.flip(row, i, bar)}
                  />
                ))}
              </div>
            ))}
          </div>
        </>
      )}
      <div className="beat-options">
        {open && multi && step >= 0 && step <= 16 && e.valid ? (
          <div className="bar-select" role="group" aria-label="Loop bars">
            Bar
            {[0, 1, 2, 3].map((n) => (
              <button
                key={n}
                aria-label={"Edit bar " + (n + 1)}
                aria-pressed={bar === n}
                aria-current={playing && playingBar === n ? "step" : undefined}
                onClick={() => setPinned(n)}
              >
                {n + 1}
              </button>
            ))}
            <button
              aria-pressed={pinned === null}
              title="Show the bar that’s playing"
              onClick={() => setPinned(null)}
            >
              Follow
            </button>
            {e.message && <span role="status">Saved</span>}
          </div>
        ) : (
          <span className="drum-help" role="status">
            {e.message ||
              (!e.valid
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
                            ? "Live edits start on the next step."
                            : open
                              ? "Click steps to add or remove hits."
                              : "Open the beat editor to customize.")}
          </span>
        )}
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
            disabled={locked || (e.index === initial.length && !e.source)}
            onClick={() =>
              e.source
                ? e.loadEntry(e.source)
                : e.choose(e.index, initial[e.index])
            }
            title="Restore this beat’s starting pattern and tempo"
          >
            Restore pattern
          </button>
        )}
        {open && personal && (
          <button
            disabled={locked || !e.playable || !changed}
            onClick={() => setLibrary("update")}
          >
            Save
          </button>
        )}
        {open && (
          <button
            className="save-beat"
            disabled={locked || !e.playable}
            onClick={() => setLibrary("save")}
          >
            <Save />
            {personal ? "Save as…" : "Save beat"}
          </button>
        )}
      </div>
      {library && (
        <BeatLibrary
          editor={e}
          mode={library}
          previewMode={previewMode}
          locked={locked}
          close={() => setLibrary(null)}
        />
      )}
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
