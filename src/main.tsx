import { useState, useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AudioLines,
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
} from "lucide-react";
import "@fontsource-variable/manrope";
import "./style.css";
type Info = {
  name: string;
  duration: number;
  rate: number;
  channels: number;
  peaks: number[];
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
  offset,
  zoom,
}: {
  clip: Info;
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
        p = clip.peaks;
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
  }, [clip, offset, zoom]);
  return <canvas ref={ref} />;
}
function App() {
  const [clip, set] = useState<Info>(),
    [demo, isDemo] = useState(true),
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
    help = useRef<HTMLDialogElement>(null);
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
  async function load(path: string | null) {
    if (lock.current) return;
    lock.current = true;
    loading(true);
    warn("");
    try {
      await control({ play: false });
      const data = await invoke<Info>("load", { path });
      set(data);
      isDemo(!path);
      scale(1);
      loop(false);
      vol(75);
      lastVol.current = 75;
      tick(0);
    } catch (e) {
      warn(String(e));
    } finally {
      loading(false);
      lock.current = false;
    }
  }
  async function pick() {
    const path = await open({
      filters: [{ name: "Audio", extensions: ["wav", "mp3", "flac"] }],
    });
    if (path) await load(path);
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
    void load(null);
    const sub = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      hover(p.type === "enter" || p.type === "over");
      if (p.type === "drop") void load(p.paths[0]);
    });
    return () => {
      void sub.then((off) => off());
    };
  }, []);
  useEffect(() => {
    if (!playing) return;
    const id = setInterval(() => void control(), 33);
    return () => clearInterval(id);
  }, [playing]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (help.current?.open || busy) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "o") {
        e.preventDefault();
        void pick();
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey || !clip) return;
      if (e.target instanceof HTMLInputElement && e.key.startsWith("Arrow"))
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
        <div className="fill" />
        <button
          title="Keyboard shortcuts"
          onClick={() => help.current?.showModal()}
        >
          <Keyboard size={21} />
          Shortcuts
        </button>
        <button className="open" disabled={busy} onClick={pick}>
          <FolderOpen />
          Open audio
        </button>
      </header>
      <main>
        <section>
          <div className="tile">
            <Music2 size={25} />
          </div>
          <div className="title">
            <div className="row">
              <h1 title={clip?.name}>{clip?.name || "Open a recording"}</h1>
              {demo && clip && <b>DEMO</b>}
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
        <article>
          <div className="toolbar">
            <AudioLines color="#b99eff" /> Waveform <div className="fill" />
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
            <button title="Fit entire recording" onClick={() => scale(1)}>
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
                    e.nativeEvent.offsetX / e.currentTarget.clientWidth / zoom),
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
              <div key={i} className="mark" style={{ left: i * 12.5 + "%" }}>
                <code style={{ transform: "translateX(" + -i * 12.5 + "%)" }}>
                  {clock(
                    duration * (offset + i / 8 / zoom),
                    duration / zoom < 8,
                  )}
                </code>
              </div>
            ))}
            <div className="wave">
              {clip && <Wave clip={clip} zoom={zoom} offset={offset} />}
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
              <button title="Back 5 seconds" onClick={() => jump(time - 5)}>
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
              <button title="Forward 5 seconds" onClick={() => jump(time + 5)}>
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
      </main>
      <footer>
        <em />
        {busy
          ? "Loading…"
          : playing
            ? "Playing"
            : time > 0 && time < duration
              ? "Paused"
              : "Ready"}
        <div className="fill" />
        {!demo && <button onClick={() => load(null)}>Load demo</button>}Drop a
        WAV, MP3 or FLAC file anywhere
      </footer>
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
