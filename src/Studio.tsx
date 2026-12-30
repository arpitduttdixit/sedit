import { useRef, useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Mic, WandSparkles, X } from "lucide-react";

export type Settings = {
  source: "vocals" | "guitar" | "both";
  strength: number;
  normalize: boolean;
  restore: boolean;
};

export type Report = {
  noiseProfile: boolean;
  deEssed: boolean;
  inputLufs: number | null;
  outputLufs: number | null;
  peakDb: number | null;
};

const defaults: Settings = {
  source: "both",
  strength: 65,
  normalize: true,
  restore: false,
};

type Mode = Settings["source"] | "restore";
function preset(mode: Mode): Settings {
  return mode === "restore"
    ? { ...defaults, source: "vocals", restore: true }
    : { ...defaults, source: mode };
}

function ModeSelect({
  value,
  onChange,
  available,
  disabled,
  label,
}: {
  value: Settings;
  onChange: (value: Settings) => void;
  available: boolean;
  disabled: boolean;
  label: string;
}) {
  return (
    <select
      aria-label={label}
      value={value.restore ? "restore" : value.source}
      disabled={disabled}
      onChange={(e) => {
        const { source, restore } = preset(e.target.value as Mode);
        onChange({ ...value, source, restore });
      }}
    >
      <option value="vocals">Vocals</option>
      <option value="restore" disabled={!available}>
        {available ? "AI · Solo vocals" : "AI vocals unavailable"}
      </option>
      <option value="guitar">Guitar</option>
      <option value="both">Vocals + guitar</option>
    </select>
  );
}

const preferenceKey = "sedit.enhanceAfterRecording";

function readPreference() {
  try {
    const mode = localStorage.getItem(preferenceKey);
    if (
      mode === "restore" ||
      mode === "vocals" ||
      mode === "guitar" ||
      mode === "both"
    )
      return { enabled: true, value: preset(mode) };
  } catch {
    // Preferences can still be changed for this session.
  }
  return { enabled: false, value: defaults };
}

export function useRecordingEnhancement() {
  const [choice, setChoice] = useState(readPreference);
  const [available, setAvailable] = useState(false);
  useEffect(() => {
    void invoke<boolean>("restoration_available")
      .catch(() => false)
      .then((supported) => {
        setAvailable(supported);
        if (!supported) {
          // Never silently swap a remembered AI mode for another effect.
          setChoice((prev) =>
            prev.value.restore ? { enabled: false, value: defaults } : prev,
          );
        }
      });
  }, []);
  function change(enabled: boolean, value: Settings) {
    setChoice({ enabled, value });
    try {
      if (enabled)
        localStorage.setItem(
          preferenceKey,
          value.restore ? "restore" : value.source,
        );
      else localStorage.removeItem(preferenceKey);
    } catch {
      // Keep the in-memory preference.
    }
  }
  const enabled = choice.enabled && (!choice.value.restore || available);
  return { enabled, value: choice.value, available, change };
}

export function RecordingEnhancement({
  choice,
  disabled,
}: {
  choice: ReturnType<typeof useRecordingEnhancement>;
  disabled: boolean;
}) {
  const { enabled, value, available, change } = choice;
  const unavailable = value.restore && !available;
  return (
    <div className="recording-enhancement">
      <button
        role="switch"
        aria-label="Enhance after recording"
        aria-checked={enabled}
        disabled={disabled || unavailable}
        onClick={() => change(!enabled, value)}
      >
        <span className="switch-track" />
        <span>
          Enhance after recording
          <small>
            {enabled ? "On · Compare with original" : "Off · Original WAV only"}
          </small>
        </span>
      </button>
      <ModeSelect
        label="Enhancement for new recordings"
        value={value}
        onChange={(next) => change(enabled, next)}
        available={available}
        disabled={disabled || !enabled}
      />
    </div>
  );
}

function level(value: number | null) {
  return value == null ? "—" : value.toFixed(1);
}

function EnhancementStatus({
  playerId,
  ai,
  cancel,
}: {
  playerId: number;
  ai: boolean;
  cancel: () => void;
}) {
  const [progress, setProgress] = useState(0);
  useEffect(() => {
    if (!ai) return;
    const id = setInterval(() => {
      void invoke<number>("enhancement_progress", { playerId, cancel: false })
        .then(setProgress)
        .catch(() => clearInterval(id));
    }, 400);
    return () => clearInterval(id);
  }, [ai, playerId]);
  return (
    <div className="fx-controls compare">
      <div className="versions">
        <button aria-pressed="true" disabled>
          A · Original
        </button>
        <button aria-pressed="false" disabled>
          B · Enhanced
        </button>
      </div>
      <span className="enhancement-status" role="status">
        <progress
          aria-label="Enhancement progress"
          max={100}
          value={progress || undefined}
        />
        {progress ? "Enhancing " + progress + "%" : "Enhancing…"}
      </span>
      <button className="cancel-enhancement" onClick={cancel}>
        Cancel
      </button>
    </div>
  );
}

export function StudioPanel({
  playerId,
  pending,
  cancel,
  available,
  settings,
  report,
  busy,
  enhanced,
  matched,
  apply,
  compare,
}: {
  playerId: number;
  pending: boolean;
  cancel: () => void;
  available: boolean;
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
    draft.restore !== settings?.restore ||
    !settings ||
    draft.source !== settings.source ||
    draft.strength !== settings.strength ||
    draft.normalize !== settings.normalize;
  const measurable = report?.inputLufs != null && report.outputLufs != null;
  return (
    <div className="enhancer" aria-label="Studio Enhance" role="region">
      <div className="fx-controls">
        <ModeSelect
          label="Recording type"
          value={draft}
          onChange={setDraft}
          available={available}
          disabled={busy}
        />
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
          {settings ? "Update" : draft.restore ? "Restore" : "Enhance"}
        </button>
      </div>
      {pending && (
        <EnhancementStatus
          playerId={playerId}
          ai={!!settings?.restore}
          cancel={cancel}
        />
      )}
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
        {pending
          ? "You can play or export the original now. Editing the audio cancels enhancement."
          : changed
            ? (settings ? "Press Update to hear your changes. " : "") +
              (draft.restore
                ? "AI guides noise reduction on your original voice. Higher strength can also soften breaths and guitar."
                : {
                    vocals:
                      "Noise reduction, adaptive EQ, compression and de-essing for solo vocals.",
                    guitar:
                      "Light noise reduction and slower compression to preserve string attacks.",
                    both: "Gentle noise reduction, EQ and compression for voice and guitar together.",
                  }[draft.source])
            : report &&
              [
                settings?.restore
                  ? "AI-guided noise reduction"
                  : report.noiseProfile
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

export function RestorationProgress() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [progress, update] = useState(0),
    [stopping, stop] = useState(false);
  useEffect(() => {
    const modal = dialog.current!;
    modal.showModal();
    const timer = setInterval(() => {
      void invoke<number>("restoration_progress", { cancel: false }).then(
        update,
      );
    }, 250);
    return () => {
      clearInterval(timer);
      modal.close();
    };
  }, []);
  function cancel() {
    stop(true);
    void invoke("restoration_progress", { cancel: true }).catch(() =>
      stop(false),
    );
  }
  return (
    <dialog
      className="check-dialog ai-progress"
      aria-label="AI vocal restoration"
      ref={dialog}
      onCancel={(e) => {
        e.preventDefault();
        cancel();
      }}
    >
      <div className="row">
        <WandSparkles />
        Restoring solo vocals
        <div className="fill" />
        <code>{progress ? progress + "%" : "On device"}</code>
      </div>
      <progress max={100} value={progress || undefined} />
      <p role="status">
        {stopping
          ? "Stopping after the current section…"
          : progress === 0
            ? "Preparing the model and first section. The first run can take a little longer."
            : progress >= 98
              ? "Checking loudness and peaks…"
              : "Processing overlapping sections on this Mac."}
      </p>
      <div className="row">
        <div className="fill" />
        <button className="discard-cancel" disabled={stopping} onClick={cancel}>
          Cancel
        </button>
      </div>
    </dialog>
  );
}
