import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Mic, WandSparkles, X } from "lucide-react";

export type Settings = {
  source: "vocals" | "guitar" | "both";
  strength: number;
  normalize: boolean;
};

export type Report = {
  noiseProfile: boolean;
  deEssed: boolean;
  inputLufs: number | null;
  outputLufs: number | null;
  peakDb: number | null;
};

const defaults: Settings = { source: "both", strength: 65, normalize: true };

function level(value: number | null) {
  return value == null ? "—" : value.toFixed(1);
}

export function StudioPanel({
  settings,
  report,
  busy,
  enhanced,
  matched,
  apply,
  compare,
}: {
  settings?: Settings;
  report: Report | null;
  busy: boolean;
  enhanced: boolean;
  matched: boolean;
  apply: (settings: Settings) => void;
  compare: (wet: boolean, match: boolean) => void;
}) {
  const [draft, setDraft] = useState(settings ?? defaults);
  const changed =
    !settings ||
    draft.source !== settings.source ||
    draft.strength !== settings.strength ||
    draft.normalize !== settings.normalize;
  const measurable = report?.inputLufs != null && report.outputLufs != null;
  return (
    <div className="enhancer" aria-label="Studio Enhance" role="region">
      <div className="fx-controls">
        <select
          aria-label="Recording type"
          value={draft.source}
          disabled={busy}
          onChange={(e) =>
            setDraft({ ...draft, source: e.target.value as Settings["source"] })
          }
        >
          <option value="vocals">Vocals</option>
          <option value="guitar">Guitar</option>
          <option value="both">Vocals + guitar</option>
        </select>
        <label className="intensity">
          Strength
          <input
            type="range"
            min={1}
            max={100}
            disabled={busy}
            value={draft.strength}
            aria-label="Enhancement strength"
            style={{
              background:
                "linear-gradient(90deg,#b69aff " +
                draft.strength +
                "%,#494558 " +
                draft.strength +
                "%)",
            }}
            onChange={(e) =>
              setDraft({ ...draft, strength: Number(e.target.value) })
            }
          />
          <code>{draft.strength}%</code>
        </label>
        <label title="Aim for −18 LUFS with up to 12 dB of boost and 1 dB of peak headroom">
          <input
            type="checkbox"
            disabled={busy}
            checked={draft.normalize}
            onChange={(e) =>
              setDraft({ ...draft, normalize: e.target.checked })
            }
          />
          Normalize
        </label>
        <button
          className="open"
          disabled={busy || !changed}
          onClick={() => apply(draft)}
        >
          <WandSparkles />
          {settings ? "Update" : "Enhance"}
        </button>
      </div>
      {report && (
        <div className="fx-controls compare">
          <div className="versions">
            <button
              disabled={busy}
              aria-pressed={!enhanced}
              onClick={() => compare(false, matched)}
            >
              A · Original
            </button>
            <button
              disabled={busy}
              aria-pressed={enhanced}
              onClick={() => compare(true, matched)}
            >
              B · Enhanced
            </button>
          </div>
          {measurable && (
            <label title="Match playback loudness for comparison. Export uses the selected version at its own level.">
              <input
                type="checkbox"
                disabled={busy}
                checked={matched}
                onChange={(e) => compare(enhanced, e.target.checked)}
              />
              Match loudness
            </label>
          )}
          {measurable && (
            <code title="Original → enhanced loudness and enhanced true peak">
              {level(report.inputLufs)} → {level(report.outputLufs)} LUFS ·{" "}
              {level(report.peakDb)} dBTP
            </code>
          )}
        </div>
      )}
      <div className="fx-hint" role="status">
        {changed
          ? (settings ? "Press Update to hear your changes. " : "") +
            {
              vocals:
                "Noise reduction, adaptive EQ, compression and de-essing for solo vocals.",
              guitar:
                "Light noise reduction and slower compression to preserve string attacks.",
              both: "Gentle noise reduction, EQ and compression for voice and guitar together.",
            }[draft.source]
          : report &&
            [
              report.noiseProfile
                ? "Noise profile applied"
                : "No clear room tone. Noise reduction skipped",
              report.deEssed ? "Sibilance softened" : "",
              !measurable
                ? "Loudness unavailable for short or silent audio"
                : "",
              "Export uses " + (enhanced ? "Enhanced" : "Original"),
            ]
              .filter(Boolean)
              .join(" · ")}
      </div>
    </div>
  );
}

type MicReport = {
  rate: number;
  roomDb: number | null;
  peakDb: number | null;
  contrastDb: number | null;
};
function guidance(r: MicReport) {
  if (r.peakDb === null)
    return "No input detected. Check your microphone and try again.";
  if (r.peakDb >= -1)
    return "Very little headroom. Lower the input level or move back.";
  if (r.contrastDb === null)
    return "Couldn’t compare the two parts. Stay quiet first, then sing or play.";
  if (r.contrastDb < 10)
    return "The performance barely rises above the room. Move closer or reduce background noise.";
  if (r.peakDb < -24)
    return "Low input level. Move closer to the mic or raise the input gain.";
  if (r.peakDb > -6)
    return "Leave more room for loud notes. Try moving back a little.";
  return "Your level looks good. Keep this distance for the take.";
}

export function MicCheck({
  device,
  rate,
  busy,
  onOpen,
}: {
  device: string;
  rate: number;
  busy: boolean;
  onOpen: (open: boolean) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null),
    cancel = useRef(false);
  const [elapsed, setElapsed] = useState(0),
    [running, setRunning] = useState(false),
    [report, setReport] = useState<MicReport>(),
    [error, setError] = useState("");
  async function check() {
    cancel.current = false;
    setReport(undefined);
    setError("");
    setElapsed(0);
    setRunning(true);
    const timer = setInterval(async () => {
      const [active, t] = await invoke<[boolean, number]>("meter");
      if (active) setElapsed(t);
    }, 60);
    try {
      const result = await invoke<MicReport>("mic_check", {
        device,
        requestedRate: rate || null,
      });
      if (!cancel.current) setReport(result);
    } catch (e) {
      if (!cancel.current) setError(String(e));
    } finally {
      clearInterval(timer);
      setRunning(false);
      if (cancel.current) dialog.current?.close();
    }
  }
  function close() {
    if (running) {
      cancel.current = true;
      void invoke("meter", { stop: true });
    } else dialog.current?.close();
  }
  return (
    <>
      <button
        className="check-mic"
        disabled={busy}
        onClick={() => {
          setReport(undefined);
          setError("");
          onOpen(true);
          dialog.current?.showModal();
        }}
      >
        <Mic />
        Mic check
      </button>
      <dialog
        className="check-dialog"
        ref={dialog}
        aria-label="Mic check"
        onCancel={(e) => {
          e.preventDefault();
          close();
        }}
        onClose={() => onOpen(false)}
      >
        <div className="row">
          <Mic /> Mic check
          <div className="fill" />
          <button onClick={close} aria-label="Close mic check">
            <X />
          </button>
        </div>
        <p>
          {device || "System default microphone"}
          {report ? " · " + report.rate / 1000 + " kHz" : ""}
        </p>
        {running ? (
          <div className="check-progress">
            <strong role="status">
              {!elapsed
                ? "Starting microphone…"
                : elapsed < 2
                  ? "Stay quiet"
                  : "Sing or play now"}
            </strong>
            <progress max={5} value={elapsed} />
            <small>
              {elapsed
                ? Math.ceil((elapsed < 2 ? 2 : 5) - elapsed) + " seconds left"
                : "Checking the sample rate"}
            </small>
          </div>
        ) : report ? (
          <div>
            <div className="check-stats">
              <span>
                Room RMS<code>{level(report.roomDb)} dBFS</code>
              </span>
              <span>
                Peak<code>{level(report.peakDb)} dBFS</code>
              </span>
              <span>
                Above room<code>{level(report.contrastDb)} dB</code>
              </span>
            </div>
            <p role="status">{guidance(report)}</p>
            {report.rate <= 16000 && (
              <p className="rate-fallback">
                Limited bandwidth. Try the Mac’s built-in microphone for music.
              </p>
            )}
          </div>
        ) : (
          <p>
            Stay quiet for two seconds, then sing or play a loud phrase for
            three seconds. No recording is saved.
          </p>
        )}
        {error && <p role="alert">{error}</p>}
        <div className="row">
          <div className="fill" />
          <button onClick={close}>
            {running ? "Cancel" : report ? "Done" : "Close"}
          </button>
          {!running && (
            <button className="open" onClick={check}>
              {report || error ? "Check again" : "Start check"}
            </button>
          )}
        </div>
      </dialog>
    </>
  );
}
