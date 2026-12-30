import { useState, useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  AudioLines,
  Drum,
  ArrowLeft,
  Mic,
  Download,
  ChevronRight,
  Scissors,
  WandSparkles,
  FolderOpen,
  Keyboard,
  Play,
  Pause,
  Square,
  SkipBack,
  Repeat2,
  Volume2,
  VolumeX,
  ZoomIn,
  ZoomOut,
  Maximize2,
  X,
  Music2,
  Upload,
  Trash2,
  PanelLeftOpen,
} from "lucide-react";
import "@fontsource-variable/manrope";
import "./style.css";
import {
  LiveDrums,
  useBeatEditor,
  PlaybackDrums,
  DrumExport,
  type DrumMix,
  defaultMix,
} from "./Drums";
import { RecordingLibrary, type RecordingFolder } from "./RecordingLibrary";
import {
  StudioPanel,
  RecordingEnhancement,
  useRecordingEnhancement,
  MicCheck,
  RestorationProgress,
  type Settings,
  type Report,
} from "./Studio";
type Effect = boolean | (Settings & { enhanced: boolean; matched: boolean });
type PendingEnhancement = { playerId: number; path: string; preset: Settings };
type Info = {
  player_id: number;
  studio: Report | null;
  enhanced_peaks: number[] | null;
  name: string;
  duration: number;
  rate: number;
  channels: number;
  peaks: number[];
  discardable: boolean;
  has_drums: boolean;
};
function clock(t: number, ms = false) {
  const n = Math.round(t * 1000);
  return (
    [Math.floor(n / 60000), Math.floor(n / 1000) % 60]
      .map((x) => String(x).padStart(2, "0"))
      .join(":") + (ms ? "." + String(n % 1000).padStart(3, "0") : "")
  );
}
function Wave({
  clip,
  enhanced,
  offset,
  zoom,
}: {
  clip: Info;
  enhanced: boolean;
  offset: number;
  zoom: number;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const el = ref.current!;
    function draw() {
      const w = (el.width = Math.round(el.clientWidth * devicePixelRatio)),
        h = (el.height = Math.round(el.clientHeight * devicePixelRatio));
      const ctx = el.getContext("2d")!,
        p = (enhanced && clip.enhanced_peaks) || clip.peaks;
      const grad = ctx.createLinearGradient(0, 0, 0, h);
      ["#e3ccff", "#baa1ff", "#9273f9", "#baa1ff", "#e3ccff"].forEach((c, i) =>
        grad.addColorStop(i / 4, c),
      );
      ctx.fillStyle = grad;
      const scale = p.length / zoom / w;
      for (let x = 0; x < w; x++) {
        const start = p.length * offset + x * scale;
        let max = 0;
        for (let i = Math.floor(start); i < start + scale; i++)
          max = Math.max(max, p[i] || 0);
        const a = Math.max(1, Math.min(1, max) ** 0.72 * h * 0.49);
        ctx.fillRect(x, h / 2 - a, 1, 2 * a);
      }
    }
    const obs = new ResizeObserver(draw);
    obs.observe(el);
    draw();
    return () => obs.disconnect();
  }, [clip, enhanced, offset, zoom]);
  return <canvas ref={ref} />;
}
function takeName(path: string) {
  const file = path.split("/").pop()!;
  const match = file.match(/^Take (\d{13})\.wav$/);
  return match ? "Take · " + new Date(Number(match[1])).toLocaleString() : file;
}
function SampleRateSelect({
  value,
  onChange,
}: {
  value: number;
  onChange: (rate: number) => void;
}) {
  return (
    <label className="sample-rate-select">
      <span>Sample rate</span>
      <select
        aria-label="Preferred sample rate"
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
      >
        <option value={48000}>48 kHz (recommended)</option>
        <option value={44100}>44.1 kHz</option>
        <option value={96000}>96 kHz</option>
        <option value={16000}>16 kHz</option>
        <option value={0}>Device default</option>
      </select>
    </label>
  );
}
function App() {
  const [clip, set] = useState<Info>(),
    [playing, run] = useState(false),
    [time, tick] = useState(0),
    [volume, vol] = useState(75),
    [repeat, loop] = useState(false),
    [zoom, scale] = useState(1),
    [error, warn] = useState(""),
    [busy, loading] = useState(false),
    [drag, hover] = useState(false);
  const lock = useRef(false),
    lastVol = useRef(75),
    help = useRef<HTMLDialogElement>(null),
    discardDialog = useRef<HTMLDialogElement>(null),
    discardCancel = useRef<HTMLButtonElement>(null);
  const duration = clip?.duration || 1,
    frac = Math.min(1, time / duration),
    offset = Math.min(1 - 1 / zoom, Math.floor(frac * zoom) / zoom);
  async function control(args: Record<string, unknown> = {}) {
    const [pos, on, fail] = await invoke<[number, boolean, boolean]>(
      "control",
      args,
    );
    tick(pos);
    run(on);
    if (fail)
      warn(
        "Could not play audio. Check your Mac’s sound output and try again.",
      );
  }
  const [path, source] = useState(""),
    [device, select] = useState(""),
    [preferredRate, setPreferredRate] = useState(48000),
    [actualRate, setActualRate] = useState(0),
    [devices, inputs] = useState<string[]>([]),
    [recent, list] = useState<string[]>([]),
    [library, setLibrary] = useState<RecordingFolder[]>([]),
    [libraryOpen, setLibraryOpen] = useState(true),
    [browseHome, setBrowseHome] = useState(false),
    [libraryLoading, setLibraryLoading] = useState(false),
    [libraryError, setLibraryError] = useState(""),
    [editorScreen, setEditorScreen] = useState(false),
    [recordingScreen, setRecordingScreen] = useState(false),
    [recording, rec] = useState(false),
    [paused, pause] = useState(false),
    [micReady, setMicReady] = useState(false),
    [beat, setBeat] = useState(0),
    [drumMix, setDrumMix] = useState(defaultMix),
    [exportDrums, showExportDrums] = useState(false),
    [finishing, setFinishing] = useState<"save" | "discard" | null>(null),
    [elapsed, elapsedSet] = useState(0),
    [peaks, historySet] = useState<number[]>([]),
    [clipped, clipWarn] = useState(false),
    [effect, setEffect] = useState<Effect>(false),
    [studioOpen, showStudio] = useState(false),
    [processing, setProcessing] = useState(false),
    [restoring, setRestoring] = useState(false),
    [from, left] = useState(0),
    [to, right] = useState<number | null>(null),
    [notice, notify] = useState("");
  const settings = typeof effect === "object" ? effect : undefined;
  const clean = effect === true;
  const enhancement = useRecordingEnhancement();
  const drums = useBeatEditor(warn, recording && !paused && micReady);
  // record() waits until capture ends. Use the choice at Stop, even after a mid-take change.
  const enhanceOnSave = useRef<Settings | null>(null);
  const capturing = useRef(false);
  const checking = useRef(false);
  type Reading = [boolean, number, number, string, string, number, number];
  const drumMixes = useRef(new Map<string, DrumMix>());
  const libraryRequest = useRef(0);
  const recentRequest = useRef(0);
  async function refreshLibrary() {
    const request = ++libraryRequest.current;
    setLibraryLoading(true);
    setLibraryError("");
    try {
      const groups = await invoke<RecordingFolder[]>("recording_library");
      if (request === libraryRequest.current) setLibrary(groups);
    } catch (e) {
      if (request === libraryRequest.current) setLibraryError(String(e));
    } finally {
      if (request === libraryRequest.current) setLibraryLoading(false);
    }
  }
  function refresh() {
    void refreshLibrary();
    const request = ++recentRequest.current;
    void invoke<string[]>("recent")
      .then((files) => {
        if (request === recentRequest.current) list(files);
      })
      .catch((e) => warn(String(e)));
    void invoke<string[]>("inputs")
      .then(inputs)
      .catch(() => inputs([]));
  }
  const activeEnhancement = useRef<PendingEnhancement | null>(null);
  const [pending, setPending] = useState<Settings | null>(null);
  const edits = useRef(new Map<string, [Effect, number, number | null]>());
  const [lastPath, setLastPath] = useState(() => {
    try {
      return localStorage.getItem("sedit.lastRecording") ?? "";
    } catch {
      return "";
    }
  });
  function rememberPath(file: string) {
    setLastPath(file);
    try {
      if (file) localStorage.setItem("sedit.lastRecording", file);
      else localStorage.removeItem("sedit.lastRecording");
    } catch {
      // Resume still works within the current session when storage is unavailable.
    }
  }
  async function renameRecording(file: string, name: string) {
    if (lock.current || capturing.current)
      throw new Error("Please wait for the current action to finish.");
    lock.current = true;
    try {
      const next = await invoke<string>("rename_recording", {
        path: file,
        name,
      });
      if (next === file) return;
      const mix = drumMixes.current.get(file);
      drumMixes.current.delete(file);
      if (mix) drumMixes.current.set(next, mix);
      if (activeEnhancement.current?.path === file)
        activeEnhancement.current.path = next;
      const edit = edits.current.get(file);
      edits.current.delete(file);
      if (edit) edits.current.set(next, edit);
      if (lastPath === file) rememberPath(next);
      if (path === file) {
        source(next);
        set(
          (current) => current && { ...current, name: next.split("/").pop()! },
        );
      }
      const replace = (p: string) => (p === file ? next : p);
      recentRequest.current++;
      list((files) => files.map(replace));
      setLibrary((groups) =>
        groups.map((group) => ({ ...group, files: group.files.map(replace) })),
      );
      void refreshLibrary();
      notify("Recording renamed");
    } finally {
      lock.current = false;
    }
  }
  async function resumeSession() {
    if (lock.current || capturing.current) return;
    const candidates = [...new Set([lastPath, ...recent].filter(Boolean))];
    if (!candidates.length) return;
    lock.current = true;
    loading(true);
    warn("");
    notify("");
    try {
      for (const file of candidates) {
        try {
          const [fx, a, b] = edits.current.get(file) ?? [false, 0, null];
          await loadIntoEditor(file, fx, a, b, false);
          return;
        } catch (e) {
          if (String(e) === "Restoration cancelled.") return;
          // The saved recording may have been moved or deleted since the last launch.
        }
      }
      rememberPath("");
      refresh();
      warn(
        "Could not reopen a recording. Choose an audio file or start a new take.",
      );
    } finally {
      lock.current = false;
      loading(false);
    }
  }
  function reopen(file: string) {
    const edit = edits.current.get(file);
    return edit ? load(file, ...edit) : load(file);
  }
  async function home() {
    if (lock.current || capturing.current) return;
    await control({ play: false });
    cancelEnhancement();
    await invoke("unload");
    setEditorScreen(false);
    set(undefined);
    source("");
    warn("");
    notify("");
    refresh();
  }
  function beatEditor() {
    if (lock.current || capturing.current) return;
    warn("");
    setRecordingScreen(true);
    drums.expand(true);
  }
  async function togglePause() {
    try {
      if (paused) await drums.prepareResume();
      await invoke("meter", { pause: !paused });
      if (!paused) drums.enterPause(beat > 0);
      pause(!paused);
    } catch (e) {
      warn(String(e));
    }
  }
  async function start() {
    if (lock.current || capturing.current) return;
    cancelEnhancement();
    capturing.current = true;
    enhanceOnSave.current = null;
    warn("");
    notify("");
    setBeat(0);
    setRecordingScreen(true);
    rec(true);
    setMicReady(false);
    setActualRate(0);
    setFinishing(null);
    pause(false);
    elapsedSet(0);
    historySet([]);
    clipWarn(false);
    let problem = "";
    try {
      await control({ play: false });
      await drums.stopPreview();
      drums.expand(false);
      await invoke("record", {
        device,
        requestedRate: preferredRate || null,
        groove: drums.selected,
        drumVolume: drums.volume,
      });
    } catch (e) {
      problem = String(e);
    } finally {
      const result = await invoke<Reading>("meter");
      capturing.current = false;
      drums.reset();
      rec(false);
      setBeat(0);
      setFinishing(null);
      setMicReady(false);
      setActualRate(0);
      if (result[3]) {
        setRecordingScreen(false);
        void refreshLibrary();
        await openSavedTake(result[3], enhanceOnSave.current);
      } else {
        pause(false);
        elapsedSet(0);
        historySet([]);
        clipWarn(false);
      }
      if (problem) warn(problem);
    }
  }
  useEffect(() => {
    if (!recording) return;
    let cancelled = false;
    const id = setInterval(async () => {
      const [active, t, v, , , rate, pulse] = await invoke<Reading>("meter");
      if (cancelled || !active || !capturing.current) return;
      setBeat(pulse ?? 0);
      setActualRate(rate);
      setMicReady(rate > 0);
      elapsedSet(t);
      if (v >= 0.995) clipWarn(true);
      if (!paused) historySet((old) => [...old.slice(-119), v]);
    }, 50);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [recording, paused]);
  async function finishRecording(action: "save" | "discard") {
    if (finishing || !micReady) return;
    enhanceOnSave.current =
      action === "save" && enhancement.enabled ? enhancement.value : null;
    setFinishing(action);
    try {
      await drums.stopPreview();
      await invoke(
        "meter",
        action === "discard" ? { discard: true } : { stop: true },
      );
    } catch (e) {
      setFinishing(null);
      warn(String(e));
    }
  }
  async function discardTake() {
    if (!clip?.discardable || lock.current || capturing.current) return;
    lock.current = true;
    loading(true);
    try {
      await control({ play: false });
      const dialog = discardDialog.current!;
      const confirmed = await new Promise<boolean>((resolve) => {
        dialog.returnValue = "cancel";
        dialog.addEventListener(
          "close",
          () => resolve(dialog.returnValue === "discard"),
          { once: true },
        );
        dialog.showModal();
        discardCancel.current?.focus();
      });
      if (!confirmed) return;
      cancelEnhancement();
      const neighbors = await invoke<string[]>("discard_take");
      edits.current.delete(path);
      drumMixes.current.delete(path);
      if (lastPath === path) rememberPath("");
      set(undefined);
      source("");
      pause(false);
      elapsedSet(0);
      historySet([]);
      clipWarn(false);
      warn("");
      notify("");
      tick(0);
      run(false);
      setEffect(false);
      showStudio(false);
      left(0);
      right(null);
      scale(1);
      loop(false);
      setLibraryOpen(true);
      refresh();
      for (const file of neighbors) {
        try {
          const [fx, a, b] = edits.current.get(file) ?? [false, 0, null];
          await loadIntoEditor(file, fx, a, b, false);
          return;
        } catch (e) {
          if (String(e) === "Restoration cancelled.") return;
          // A recording may have been moved or damaged since the library was scanned.
        }
      }
      if (neighbors.length) warn("Could not open the remaining recordings.");
    } catch (e) {
      warn(String(e));
    } finally {
      lock.current = false;
      loading(false);
    }
  }
  function changeDrums(mix: DrumMix) {
    if (lock.current) return;
    setDrumMix(mix);
    drumMixes.current.set(path, mix);
    void control({ drumVolume: mix.enabled ? mix.volume : 0 });
  }
  async function save(includeDrums = false) {
    showExportDrums(false);
    if (!clip || lock.current) return;
    lock.current = true;
    loading(true);
    warn("");
    try {
      const dest = await saveDialog({
        defaultPath:
          clip.name.replace(/\.[^.]*$/, "") +
          (includeDrums ? " - drums" : "") +
          (settings?.enhanced
            ? settings.restore
              ? " - restored.wav"
              : " - enhanced.wav"
            : " - edit.wav"),
        filters: [{ name: "WAV", extensions: ["wav"] }],
      });
      if (dest) {
        await invoke("save_wav", {
          path: dest,
          drumVolume: includeDrums ? drumMix.volume : null,
        });
        notify("Saved " + dest.split("/").pop());
      }
    } catch (e) {
      warn(String(e));
    } finally {
      lock.current = false;
      loading(false);
    }
  }
  function cancelEnhancement() {
    const job = activeEnhancement.current;
    if (!job) return;
    activeEnhancement.current = null;
    setPending(null);
    showStudio(false);
    void invoke("enhancement_progress", {
      playerId: job.playerId,
      cancel: true,
    }).catch((e) => warn(String(e)));
  }
  async function enhanceSavedTake(job: PendingEnhancement) {
    activeEnhancement.current = job;
    setPending(job.preset);
    showStudio(true);
    try {
      const result = await invoke<Pick<Info, "studio" | "enhanced_peaks">>(
        "enhance_saved",
        {
          playerId: job.playerId,
          settings: job.preset,
        },
      );
      if (activeEnhancement.current !== job) return;
      // Don't reload, seek, or change the level of an original already playing.
      const fx = { ...job.preset, enhanced: false, matched: false };
      edits.current.set(job.path, [fx, 0, null]);
      set((current) =>
        current?.player_id === job.playerId
          ? { ...current, ...result }
          : current,
      );
      setEffect(fx);
      notify("Enhanced version ready. Press B to listen.");
    } catch (e) {
      if (activeEnhancement.current !== job) return;
      showStudio(false);
      warn("Enhancement failed. Your original is available. " + String(e));
    } finally {
      if (activeEnhancement.current === job) {
        activeEnhancement.current = null;
        setPending(null);
      }
    }
  }
  function openSavedTake(file: string, preset: Settings | null) {
    return withLoading(async () => {
      notify("Original saved in ~/Music/SEDIT/" + file.split("/").at(-2));
      const playerId = await loadIntoEditor(file, false, 0, null, false);
      if (preset) void enhanceSavedTake({ playerId, path: file, preset });
    });
  }
  function load(
    path: string,
    fx: Effect = false,
    a = 0,
    b: number | null = null,
    keep = false,
  ) {
    return withLoading(async () => {
      await loadIntoEditor(path, fx, a, b, keep);
    });
  }
  async function withLoading(task: () => Promise<void>) {
    if (lock.current || capturing.current) return;
    lock.current = true;
    loading(true);
    warn("");
    notify("");
    try {
      await task();
    } catch (e) {
      if (String(e) === "Restoration cancelled.") notify(String(e));
      else warn(String(e));
    } finally {
      loading(false);
      lock.current = false;
    }
  }
  async function loadIntoEditor(
    path: string,
    fx: Effect,
    a: number,
    b: number | null,
    keep: boolean,
  ) {
    await control({ play: false });
    cancelEnhancement();
    const studio = typeof fx === "object" ? fx : undefined;
    setProcessing(!!studio);
    setRestoring(!!studio?.restore);
    const data = await invoke<Info>("load", {
      path,
      clean: fx === true,
      settings: studio ?? null,
      start: a,
      end: b,
    }).finally(() => {
      setProcessing(false);
      setRestoring(false);
    });
    if (studio && (!studio.enhanced || !studio.matched))
      await invoke("audition", {
        enhanced: studio.enhanced,
        matched: studio.matched,
      });
    const mix = drumMixes.current.get(path) ?? defaultMix;
    if (data.has_drums)
      await control({ drumVolume: mix.enabled ? mix.volume : 0 });
    setDrumMix(mix);
    edits.current.set(path, [fx, a, b]);
    rememberPath(path);
    set(data);
    setEditorScreen(true);
    source(path);
    setEffect(fx);
    showStudio(!!studio);
    left(a);
    right(b);
    scale(1);
    if (keep) {
      await control({
        volume,
        repeat,
        seek: Math.min(time, data.duration),
        play: playing,
      });
    } else {
      loop(false);
      vol(75);
      lastVol.current = 75;
      tick(0);
    }
    return data.player_id;
  }
  async function compare(enhanced: boolean, matched: boolean) {
    if (!settings || lock.current) return;
    try {
      await invoke("audition", { enhanced, matched });
      const next = { ...settings, enhanced, matched };
      setEffect(next);
      edits.current.set(path, [next, from, to]);
    } catch (e) {
      warn(String(e));
    }
  }
  async function pick() {
    const path = await open({
      filters: [{ name: "Audio", extensions: ["wav", "mp3", "flac"] }],
    });
    if (path) await reopen(path);
  }
  function toggle() {
    if (!clip || busy) return;
    warn("");
    void control({ play: !playing, seek: time >= duration ? 0 : undefined });
  }
  function jump(t: number) {
    void control({ seek: Math.max(0, Math.min(duration, t)) });
  }
  function sound(v: number) {
    if (v) lastVol.current = v;
    vol(v);
    void control({ volume: v });
  }
  function stop() {
    void control({ play: false, seek: 0 });
  }
  function cycle() {
    loop(!repeat);
    void control({ repeat: !repeat });
  }
  useEffect(() => {
    refresh();
  }, []);
  useEffect(() => {
    if (recordingScreen) return;
    const sub = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (
        capturing.current ||
        checking.current ||
        document.querySelector("dialog[open]")
      )
        return;
      hover(p.type === "enter" || p.type === "over");
      if (p.type === "drop") void reopen(p.paths[0]);
    });
    return () => {
      void sub.then((off) => off());
    };
  }, [recordingScreen]);
  useEffect(() => {
    if (!playing) return;
    const id = setInterval(() => void control(), 33);
    return () => clearInterval(id);
  }, [playing]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        checking.current ||
        exportDrums ||
        help.current?.open ||
        discardDialog.current?.open ||
        busy ||
        recordingScreen
      )
        return;
      if (
        e.target instanceof HTMLElement &&
        e.target.closest(".recording-library")
      )
        return;
      if ((e.metaKey || e.ctrlKey) && e.key === "o") {
        e.preventDefault();
        void pick();
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey || !clip) return;
      if (
        e.target instanceof HTMLSelectElement ||
        (e.target instanceof HTMLInputElement &&
          (e.key.startsWith("Arrow") || e.key === " "))
      )
        return;
      switch (e.key.toLowerCase()) {
        case " ":
          if (!e.repeat) toggle();
          break;
        case "arrowleft":
          jump(time - 5);
          break;
        case "arrowright":
          jump(time + 5);
          break;
        case "a":
        case "b":
          if (!settings) return;
          if (!e.repeat)
            void compare(e.key.toLowerCase() === "b", settings.matched);
          break;
        case "m":
          sound(volume ? 0 : lastVol.current);
          break;
        case "l":
          cycle();
          break;
        case "escape":
          stop();
          break;
        default:
          return;
      }
      e.preventDefault();
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  return (
    <>
      <header>
        <img
          src={new URL("../logo.svg", import.meta.url).href}
          width="38"
          alt=""
        />
        SEDIT
        {editorScreen && !recordingScreen && (
          <>
            <button disabled={busy} onClick={home}>
              <ArrowLeft />
              Home
            </button>
            <button className="redtext" disabled={busy} onClick={start}>
              <Mic />
              New take
            </button>
            {clip?.discardable && (
              <button className="redtext" disabled={busy} onClick={discardTake}>
                <Trash2 />
                Discard take
              </button>
            )}
          </>
        )}
        {recordingScreen && !recording && (
          <button
            onClick={() => {
              drums.reset();
              setRecordingScreen(false);
            }}
          >
            <ArrowLeft />
            Back
          </button>
        )}
        <div className="fill" />
        {(!editorScreen || recordingScreen) && (
          <RecordingEnhancement
            choice={enhancement}
            disabled={busy || !!finishing}
          />
        )}
        {!recordingScreen && (
          <button
            title="Keyboard shortcuts"
            onClick={() => help.current?.showModal()}
          >
            <Keyboard />
            Shortcuts
          </button>
        )}
        {editorScreen && !recordingScreen && (
          <>
            <button disabled={busy} onClick={pick}>
              <FolderOpen />
              Open audio
            </button>
            {clip && (
              <button
                className="open"
                disabled={busy}
                onClick={() =>
                  clip.has_drums ? showExportDrums(true) : void save()
                }
              >
                <Download />
                Export WAV
              </button>
            )}
          </>
        )}
      </header>
      <div
        className={
          "workspace" +
          (!recordingScreen && libraryOpen && (editorScreen || browseHome)
            ? " library-visible"
            : "")
        }
      >
        {!recordingScreen && libraryOpen && (editorScreen || browseHome) && (
          <RecordingLibrary
            groups={library}
            selected={path}
            busy={busy}
            loading={libraryLoading}
            error={libraryError}
            onSelect={(file) => {
              if (file !== path) void reopen(file);
            }}
            onRename={renameRecording}
            onRefresh={() => void refreshLibrary()}
            onClose={() => setLibraryOpen(false)}
          />
        )}
        {recordingScreen ? (
          <main
            className={
              "studio tracking" + (drums.expanded ? " editing-beat" : "")
            }
          >
            <div className="status">
              <em />
              {!recording
                ? "Ready to record"
                : finishing === "discard"
                  ? "Discarding…"
                  : finishing === "save"
                    ? "Saving…"
                    : paused
                      ? "Paused"
                      : elapsed
                        ? "Recording"
                        : "Starting microphone…"}
            </div>
            <h2>{clock(elapsed, true)}</h2>
            <div className="scope">
              {Array.from({ length: 120 }, (_, i) => (
                <span
                  key={i}
                  style={{
                    height:
                      Math.max(
                        2,
                        Math.min(
                          100,
                          Math.sqrt(peaks[i - 120 + peaks.length] || 0) * 110,
                        ),
                      ) + "%",
                  }}
                />
              ))}
            </div>
            <div className="row">
              <Mic />
              {device || "System default"}
              <div className="fill" />
              {recording && actualRate > 0 && (
                <span className="recording-rate">
                  {actualRate / 1000} kHz · 24-bit
                </span>
              )}
              {recording && (
                <span>
                  {peaks.at(-1)
                    ? Math.round(20 * Math.log10(peaks.at(-1)!))
                    : "−∞"}{" "}
                  dBFS
                </span>
              )}
            </div>
            <div className="meter">
              <div
                style={{
                  width:
                    Math.max(
                      0,
                      Math.min(
                        100,
                        100 +
                          (100 / 60) * 20 * Math.log10(peaks.at(-1) || 1e-6),
                      ),
                    ) + "%",
                }}
              />
            </div>
            <div className="hint">
              {clipped
                ? "Peak near clipping. Lower your input level or move back from the mic."
                : elapsed > 2 && !paused && !peaks.some((v) => v > 0.00001)
                  ? "No signal detected. Check your input."
                  : "Aim for peaks between −18 and −6 dBFS."}
            </div>
            {recording &&
              preferredRate > 0 &&
              actualRate > 0 &&
              preferredRate !== actualRate && (
                <p className="hint rate-fallback" role="status">
                  Requested {preferredRate / 1000} kHz unavailable. Recording at{" "}
                  {actualRate / 1000} kHz.
                </p>
              )}
            {!recording && (
              <SampleRateSelect
                value={preferredRate}
                onChange={setPreferredRate}
              />
            )}
            <LiveDrums
              editor={drums}
              recording={recording}
              ready={recording && micReady}
              beat={beat}
              paused={paused}
              finishing={!!finishing}
            />
            <div className="actions">
              {!recording ? (
                <button className="record" onClick={start}>
                  <span className="dot" />
                  Start recording
                </button>
              ) : (
                <>
                  <button
                    disabled={!elapsed || !!finishing}
                    onClick={togglePause}
                  >
                    {paused ? <Play /> : <Pause />}
                    {paused ? "Resume" : "Pause"}
                  </button>
                  <button
                    className="record"
                    disabled={!micReady || !!finishing}
                    onClick={() => finishRecording("save")}
                  >
                    <Square fill="currentColor" />
                    Stop & save
                  </button>
                  <button
                    className="discard"
                    disabled={!micReady || !!finishing}
                    onClick={() => finishRecording("discard")}
                  >
                    <Trash2 />
                    Discard
                  </button>
                </>
              )}
            </div>
            <div className="hint">Saving by start date in ~/Music/SEDIT</div>
          </main>
        ) : !editorScreen ? (
          <main className="studio">
            <div className="row">
              <h2>Start a session</h2>
              <div className="fill" />
              <button
                className="beat-launch"
                disabled={busy}
                onClick={beatEditor}
              >
                <Drum /> Beat editor
              </button>
              <button
                disabled={busy || (!lastPath && recent.length === 0)}
                onClick={resumeSession}
                title={
                  !lastPath && !recent.length
                    ? "Record or open audio first"
                    : "Reopen your previous recording"
                }
              >
                Resume session <ChevronRight />
              </button>
            </div>
            <div className="cards">
              <div className="card live">
                <svg
                  className="lines"
                  viewBox="0 0 420 140"
                  preserveAspectRatio="none"
                  aria-hidden="true"
                >
                  {Array.from({ length: 22 }, (_, i) => (
                    <path
                      key={i}
                      d={Array.from({ length: 141 }, (_, n) => {
                        const x = n * 3;
                        return (
                          (n ? "L" : "M") +
                          x +
                          "," +
                          (70 +
                            (14 + 42 * Math.cos(x / 89) ** 2) *
                              Math.sin(x / 32 + i / 11) +
                            i * 0.6)
                        );
                      }).join(" ")}
                    />
                  ))}
                </svg>
                <div className="recording-options">
                  <label>
                    <Mic />
                    <select
                      aria-label="Microphone"
                      value={device}
                      onChange={(e) => select(e.target.value)}
                      onFocus={() =>
                        void invoke<string[]>("inputs").then(inputs)
                      }
                    >
                      <option value="">System default microphone</option>
                      {devices.map((d, i) => (
                        <option key={i}>{d}</option>
                      ))}
                    </select>
                  </label>
                  <SampleRateSelect
                    value={preferredRate}
                    onChange={setPreferredRate}
                  />
                </div>
                <div className="mic-actions">
                  <MicCheck
                    device={device}
                    rate={preferredRate}
                    busy={busy}
                    onOpen={(open) => {
                      checking.current = open;
                      lock.current = open;
                    }}
                  />
                  <button className="record" disabled={busy} onClick={start}>
                    <span className="dot" />
                    Start recording
                  </button>
                </div>
              </div>
              <button className="card file" disabled={busy} onClick={pick}>
                <FolderOpen />
                <strong>Open audio</strong>
                <span>Choose a file or drop it here</span>
                <code>WAV · MP3 · FLAC</code>
              </button>
            </div>
            <div className="row recentTitle">
              Recent takes
              <div className="fill" />
              <button
                onClick={() => {
                  setBrowseHome(true);
                  setLibraryOpen(true);
                  void refreshLibrary();
                }}
              >
                <PanelLeftOpen /> Browse recordings
              </button>
              <code>~/Music/SEDIT</code>
            </div>
            <div className="takes">
              {recent.length ? (
                recent.map((p) => (
                  <button key={p} disabled={busy} onClick={() => reopen(p)}>
                    <AudioLines />
                    <span title={takeName(p)}>{takeName(p)}</span>
                    <div className="fill" />
                    <code>WAV</code>
                    <ChevronRight />
                  </button>
                ))
              ) : (
                <div className="empty">
                  <AudioLines />
                  Record a take and it will appear here automatically.
                </div>
              )}
            </div>
          </main>
        ) : (
          <main className="editor">
            {!libraryOpen && (
              <button
                className="library-reveal"
                onClick={() => {
                  setLibraryOpen(true);
                  void refreshLibrary();
                }}
              >
                <PanelLeftOpen /> Show recordings
              </button>
            )}
            {!clip ? (
              <article className="editor-empty">
                <div className="editor-empty-icon">
                  <AudioLines />
                </div>
                <h2>{busy ? "Opening recording…" : "No recording selected"}</h2>
                {!busy && (
                  <>
                    <p>
                      Choose a recording from the sidebar or open an audio file.
                    </p>
                    <button className="open" onClick={pick}>
                      <FolderOpen /> Open audio
                    </button>
                  </>
                )}
              </article>
            ) : (
              <>
                <section>
                  <div className="tile">
                    <Music2 size={25} />
                  </div>
                  <div className="title">
                    <div className="row">
                      <h1 title={clip?.name}>{takeName(path)}</h1>
                      {clean && <b>CLEAN</b>}
                      {pending && <b>ORIGINAL</b>}
                      {settings && (
                        <b>
                          {settings.enhanced
                            ? settings.restore
                              ? "AI VOCALS"
                              : "ENHANCED"
                            : "ORIGINAL"}
                        </b>
                      )}
                    </div>
                    <small>
                      {clip
                        ? [
                            clip.channels === 2 ? "Stereo" : "Mono",
                            clip.rate / 1000 + " kHz",
                            clock(duration, true),
                          ].join("   ·   ")
                        : "WAV, MP3 or FLAC"}
                    </small>
                  </div>
                  <div className="fill" />
                  <div className="time">
                    {clock(time, true)} <span>/ {clock(duration, true)}</span>
                  </div>
                </section>
                <div className="editbar">
                  <button
                    className="studio-toggle"
                    disabled={busy || !!pending}
                    aria-expanded={studioOpen}
                    onClick={() => showStudio(!studioOpen)}
                  >
                    <WandSparkles />
                    Studio Enhance
                  </button>
                  <button
                    disabled={busy}
                    aria-pressed={clean}
                    title="Reduce low rumble and soften noise during quiet gaps"
                    onClick={() => load(path, !clean, from, to, true)}
                  >
                    Clean up {clean ? "• On" : ""}
                  </button>
                  <div className="fill" />
                  <Scissors />{" "}
                  <button
                    disabled={busy || time < 0.001 || duration - time < 0.01}
                    onClick={() => load(path, effect, from + time, to)}
                  >
                    Set start here
                  </button>
                  <button
                    disabled={busy || time < 0.01 || duration - time < 0.001}
                    onClick={() => load(path, effect, from, from + time)}
                  >
                    Set end here
                  </button>
                  <i />
                  <button
                    disabled={busy || (!from && to === null && !effect)}
                    onClick={() => load(path)}
                  >
                    Reset edits
                  </button>
                </div>
                {studioOpen && (
                  <StudioPanel
                    key={clip.player_id}
                    pending={pending !== null}
                    playerId={clip.player_id}
                    cancel={() => {
                      cancelEnhancement();
                      notify("Enhancement cancelled. Original saved.");
                    }}
                    available={enhancement.available}
                    settings={settings ?? pending ?? undefined}
                    report={clip.studio}
                    busy={busy || !!pending}
                    enhanced={!!settings?.enhanced}
                    matched={settings?.matched ?? true}
                    compare={compare}
                    apply={(draft) =>
                      load(
                        path,
                        {
                          ...draft,
                          enhanced: true,
                          matched: settings?.matched ?? true,
                        },
                        from,
                        to,
                        true,
                      )
                    }
                  />
                )}
                <article>
                  <div className="toolbar">
                    <AudioLines color="#b99eff" /> Waveform{" "}
                    <div className="fill" />
                    {clip.has_drums && (
                      <PlaybackDrums
                        mix={drumMix}
                        change={changeDrums}
                        busy={busy}
                      />
                    )}
                    <div className="fill" />
                    <button
                      title="Zoom out"
                      disabled={zoom === 1}
                      onClick={() => scale(zoom / 2)}
                    >
                      <ZoomOut />
                    </button>
                    <code>{zoom}×</code>
                    <button
                      title="Zoom in"
                      disabled={zoom >= 32}
                      onClick={() => scale(zoom * 2)}
                    >
                      <ZoomIn />
                    </button>
                    <i />
                    <button
                      title="Fit entire recording"
                      onClick={() => scale(1)}
                    >
                      <Maximize2 size={16} />
                    </button>
                  </div>
                  <div
                    className="plot"
                    role="slider"
                    aria-label="Playback position"
                    tabIndex={0}
                    aria-valuemin={0}
                    aria-valuemax={duration}
                    aria-valuenow={time}
                    onPointerDown={(e) => {
                      e.currentTarget.setPointerCapture(e.pointerId);
                      jump(
                        duration *
                          (offset +
                            e.nativeEvent.offsetX /
                              e.currentTarget.clientWidth /
                              zoom),
                      );
                    }}
                    onPointerMove={(e) => {
                      if (e.currentTarget.hasPointerCapture(e.pointerId))
                        jump(
                          duration *
                            (offset +
                              e.nativeEvent.offsetX /
                                e.currentTarget.clientWidth /
                                zoom),
                        );
                    }}
                  >
                    {Array.from({ length: 9 }, (_, i) => (
                      <div
                        key={i}
                        className="mark"
                        style={{ left: i * 12.5 + "%" }}
                      >
                        <code
                          style={{
                            transform: "translateX(" + -i * 12.5 + "%)",
                          }}
                        >
                          {clock(
                            duration * (offset + i / 8 / zoom),
                            duration / zoom < 8,
                          )}
                        </code>
                      </div>
                    ))}
                    <div className="wave">
                      {clip && (
                        <Wave
                          clip={clip}
                          enhanced={!!settings?.enhanced}
                          zoom={zoom}
                          offset={offset}
                        />
                      )}
                    </div>
                    <div
                      className="played"
                      style={{ width: (frac - offset) * zoom * 100 + "%" }}
                    />
                  </div>
                  <div className="transport">
                    <div>
                      <button
                        title="Loop track (L)"
                        aria-pressed={repeat}
                        onClick={cycle}
                      >
                        <Repeat2 />
                        Loop
                      </button>
                    </div>
                    <div className="buttons">
                      <button title="Go to beginning" onClick={() => jump(0)}>
                        <SkipBack fill="currentColor" />
                      </button>
                      <button
                        title="Back 5 seconds"
                        onClick={() => jump(time - 5)}
                      >
                        −5s
                      </button>
                      <button
                        disabled={!clip || busy}
                        className="play"
                        title={playing ? "Pause (Space)" : "Play (Space)"}
                        onClick={toggle}
                      >
                        {playing ? (
                          <Pause size={24} fill="currentColor" />
                        ) : (
                          <Play size={24} fill="currentColor" />
                        )}
                      </button>
                      <button
                        title="Forward 5 seconds"
                        onClick={() => jump(time + 5)}
                      >
                        +5s
                      </button>
                      <button title="Stop (Esc)" onClick={stop}>
                        <Square fill="currentColor" size={16} />
                      </button>
                    </div>
                    <div className="volume">
                      <button
                        title="Toggle mute (M)"
                        onClick={() => sound(volume ? 0 : lastVol.current)}
                      >
                        {volume ? <Volume2 /> : <VolumeX />}
                      </button>
                      <input
                        type="range"
                        aria-label="Volume"
                        value={volume}
                        style={{
                          background:
                            "linear-gradient(90deg,#b69aff " +
                            volume +
                            "%,#42424f " +
                            volume +
                            "%)",
                        }}
                        onChange={(e) => sound(+e.target.value)}
                      />
                      <code>{volume}%</code>
                    </div>
                  </div>
                </article>
              </>
            )}
          </main>
        )}
      </div>
      <footer>
        <em />
        {busy
          ? processing
            ? "Analyzing and enhancing audio…"
            : "Working…"
          : recording
            ? "Microphone session"
            : playing
              ? "Playing"
              : notice || "Ready"}
        <div className="fill" />
        {clip && !recordingScreen
          ? settings
            ? "A / B to compare · Export " +
              (settings.enhanced ? "enhanced" : "original") +
              " as a copy"
            : pending
              ? "Enhancing · Export saves the original"
              : "Seek on the waveform to trim · Export saves a copy"
          : "Local audio · 24-bit WAV recording"}
      </footer>
      {exportDrums && (
        <DrumExport
          volume={drumMix.volume}
          save={save}
          close={() => showExportDrums(false)}
        />
      )}
      {restoring && <RestorationProgress />}
      {drag && (
        <aside>
          <Upload />
          Drop to open audio
        </aside>
      )}
      {error && (
        <div className="error" role="alert">
          {error}
          <button onClick={() => warn("")} title="Dismiss">
            <X />
          </button>
        </div>
      )}
      <dialog
        ref={discardDialog}
        className="discard-dialog"
        aria-labelledby="discard-title"
        aria-describedby="discard-description"
      >
        <form method="dialog">
          <div className="discard-dialog-icon">
            <Trash2 />
          </div>
          <h2 id="discard-title">Discard recording?</h2>
          <p className="discard-dialog-take">{path ? takeName(path) : ""}</p>
          <p id="discard-description">
            This recording will be permanently deleted. This action cannot be
            undone.
          </p>
          <div className="discard-dialog-actions">
            <button
              ref={discardCancel}
              type="submit"
              value="cancel"
              className="discard-cancel"
            >
              Cancel
            </button>
            <button type="submit" value="discard" className="record">
              Discard
            </button>
          </div>
        </form>
      </dialog>
      <dialog ref={help}>
        <div className="row">
          Keyboard shortcuts
          <div className="fill" />
          <button title="Close" onClick={() => help.current?.close()}>
            <X />
          </button>
        </div>
        {[
          ["Open audio", "⌘ O"],
          ["Play / pause", "Space"],
          ["Seek 5 seconds", "←  →"],
          ["Original / Enhanced", "A / B"],
          ["Loop track", "L"],
          ["Mute / unmute", "M"],
          ["Stop and rewind", "Esc"],
        ].map(([a, b]) => (
          <p key={a}>
            {a}
            <kbd>{b}</kbd>
          </p>
        ))}
      </dialog>
    </>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
