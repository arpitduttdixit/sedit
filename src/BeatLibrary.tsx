import { useEffect, useRef, useState } from "react";
import {
  Library,
  Pencil,
  Play,
  Save,
  Search,
  Square,
  Star,
  Trash2,
  X,
} from "lucide-react";
import type { useBeatEditor } from "./Drums";
import {
  builtins,
  checkedName,
  initial,
  sameBeat,
  snapshot,
  type Entry,
} from "./beats";
import "./beat-library.css";

export type LibraryMode = "browse" | "save" | "update";
type Form = { kind: "rename" | "delete" | "replace"; entry: Entry };
const tabs = ["Built-in", "My beats", "Favorites"] as const;

function Fingerprint({ rows }: { rows: number[] }) {
  return (
    <svg className="beat-print" viewBox="0 0 127 34" aria-hidden="true">
      {rows.map((bits, row) =>
        Array.from({ length: 16 }, (_, n) => (
          <rect
            key={row * 16 + n}
            className={"row-" + row}
            x={n * 8}
            y={row * 7}
            width="6"
            height="5"
            rx="1.3"
            fill={bits & (1 << n) ? "var(--hit)" : "#35323f"}
          />
        )),
      )}
    </svg>
  );
}

export function BeatLibrary({
  editor: e,
  mode,
  previewMode,
  locked,
  close,
}: {
  editor: ReturnType<typeof useBeatEditor>;
  mode: LibraryMode;
  previewMode: boolean;
  locked: boolean;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [tab, setTab] = useState<(typeof tabs)[number]>(
    e.source?.id.startsWith("user-") ? "My beats" : "Built-in",
  );
  const [search, setSearch] = useState("");
  const [audible, setAudible] = useState("");
  const [form, setForm] = useState<Form | null>(null);
  const [name, setName] = useState(
    mode === "save" && e.source ? e.source.name.slice(0, 55) + " copy" : "",
  );
  const [error, setError] = useState("");
  const { saved, favorites } = e.collection;
  const browsing = mode === "browse" && !form;
  const kind = form?.kind ?? mode;
  const title = {
    save: e.source ? "Save as new beat" : "Save beat",
    update: "Update saved beat?",
    delete: "Delete beat?",
    replace: "Replace working copy?",
    rename: "Rename beat",
    browse: "Beat library",
  }[kind];
  const nameField = kind === "save" || kind === "rename";
  const entries =
    tab === "Built-in"
      ? builtins
      : tab === "My beats"
        ? saved
        : [...builtins, ...saved].filter((item) => favorites.includes(item.id));
  const filtered = entries.filter((item) =>
    item.name.toLowerCase().includes(search.trim().toLowerCase()),
  );
  const copy = e.beats[initial.length];
  const modified = copy && (!e.working || !sameBeat(copy, e.working.beat));

  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);
  useEffect(() => {
    if (nameField) dialog.current?.querySelector("input")?.select();
  }, [nameField]);
  function attempt(task: () => void) {
    setError("");
    try {
      task();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }
  function stop() {
    setAudible("");
    if (audible) void e.stopPreview();
  }
  function cancel() {
    stop();
    setError("");
    if (form) setForm(null);
    else close();
  }
  function play(entry: Entry) {
    if (audible === entry.id && e.preview) return stop();
    setAudible(entry.id);
    void e.audition(entry.beat, entry.beat.volume);
  }
  function selectEntry(entry: Entry) {
    if (locked) return;
    e.loadEntry(entry);
    close();
  }
  function manage(next: Form) {
    stop();
    setError("");
    setName(next.entry.name);
    setForm(next);
  }
  function submit() {
    if (locked) return;
    if (form) {
      const { entry } = form;
      if (form.kind === "replace") return selectEntry(entry);
      if (form.kind === "delete") {
        e.storeCollection({
          saved: saved.filter((b) => b.id !== entry.id),
          favorites: favorites.filter((id) => id !== entry.id),
        });
      } else {
        const next = checkedName(name, saved, entry.id);
        e.storeCollection({
          saved: saved.map((b) =>
            b.id === entry.id ? { ...b, name: next } : b,
          ),
          favorites,
        });
      }
      setForm(null);
      setSearch("");
      return;
    }
    const update = mode === "update" ? e.source : undefined;
    const entry: Entry = {
      id:
        update?.id ??
        "user-" + crypto.getRandomValues(new Uint32Array(4)).join("-"),
      name: update?.name ?? checkedName(name, saved),
      beat: snapshot(e.current),
    };
    e.storeCollection({
      saved: update
        ? saved.map((b) => (b.id === entry.id ? entry : b))
        : [entry, ...saved],
      favorites,
    });
    // Saving a quick slot must not replace unrelated edits in the library slot.
    if (!modified || e.index === initial.length) e.loadEntry(entry);
    e.setMessage("Saved to My beats");
    close();
  }

  return (
    <dialog
      ref={dialog}
      className={"beat-dialog" + (browsing ? " browsing" : "")}
      aria-labelledby="beat-title"
      onCancel={(ev) => {
        ev.preventDefault();
        cancel();
      }}
    >
      <div className="beat-heading">
        {browsing ? <Library /> : kind === "delete" ? <Trash2 /> : <Save />}
        <h3 id="beat-title">{title}</h3>
        <button aria-label="Close beat dialog" onClick={cancel}>
          <X />
        </button>
      </div>
      {browsing ? (
        <>
          <div className="beat-navigation">
            <div role="group" aria-label="Beat collections">
              {tabs.map((t) => (
                <button
                  key={t}
                  aria-pressed={tab === t}
                  onClick={() => {
                    stop();
                    setTab(t);
                    setSearch("");
                    setError("");
                  }}
                >
                  {t}
                </button>
              ))}
            </div>
            <label>
              <Search />
              <input
                aria-label="Search beats"
                placeholder="Search beats"
                type="search"
                value={search}
                onChange={(ev) => {
                  stop();
                  setSearch(ev.target.value);
                }}
              />
            </label>
          </div>
          <div className="beat-scroll">
            {filtered.length === 0 && (
              <p className="beat-empty">
                {search.trim()
                  ? "No matching beats."
                  : tab === "Favorites"
                    ? "Star a beat to find it here."
                    : "Choose Save beat in the editor to keep a pattern here."}
              </p>
            )}
            {filtered.map((entry) => {
              const { id, name, beat } = entry;
              const favorite = favorites.includes(id);
              const playing = audible === id && e.preview;
              return (
                <div
                  key={id}
                  className={"beat-item" + (playing ? " listening" : "")}
                >
                  {previewMode && (
                    <button
                      className="listen-beat"
                      aria-label={
                        (playing ? "Stop preview of " : "Preview ") + name
                      }
                      aria-pressed={playing}
                      onClick={() => play(entry)}
                    >
                      {playing ? (
                        <Square fill="currentColor" />
                      ) : (
                        <Play fill="currentColor" />
                      )}
                    </button>
                  )}
                  <div className="beat-description">
                    <strong title={name}>{name}</strong>
                    <small>
                      {beat.bpm} BPM ·{" "}
                      {beat.extraBars ? "4 bars" : beat.volume + "% volume"}
                    </small>
                  </div>
                  <Fingerprint rows={beat.rows} />
                  <div className="beat-item-actions">
                    {id.startsWith("user-") && (
                      <>
                        <button
                          aria-label={"Rename " + name}
                          title="Rename beat"
                          onClick={() => manage({ kind: "rename", entry })}
                        >
                          <Pencil />
                        </button>
                        <button
                          aria-label={"Delete " + name}
                          title="Delete beat"
                          onClick={() => manage({ kind: "delete", entry })}
                        >
                          <Trash2 />
                        </button>
                      </>
                    )}
                    <button
                      className="star-beat"
                      aria-label={"Favorite " + name}
                      aria-pressed={favorite}
                      title={
                        favorite ? "Remove from favorites" : "Add to favorites"
                      }
                      onClick={() =>
                        attempt(() => {
                          if (tab === "Favorites" && playing) stop();
                          e.storeCollection({
                            saved,
                            favorites: favorite
                              ? favorites.filter((v) => v !== id)
                              : [...favorites, id],
                          });
                        })
                      }
                    >
                      <Star fill={favorite ? "currentColor" : "none"} />
                    </button>
                  </div>
                  <button
                    className="use-beat"
                    aria-label={"Use " + name}
                    disabled={locked}
                    onClick={() =>
                      modified
                        ? manage({ kind: "replace", entry })
                        : selectEntry(entry)
                    }
                  >
                    Use
                  </button>
                </div>
              );
            })}
          </div>
          <p className="beat-foot">
            {previewMode
              ? "Preview a beat, then choose Use to open a copy in the editor."
              : "Pause recording to preview. Use changes a running beat on the next step."}
          </p>
        </>
      ) : (
        <form
          onSubmit={(ev) => {
            ev.preventDefault();
            attempt(submit);
          }}
        >
          <p>
            {kind === "delete"
              ? "Remove “" +
                form?.entry.name +
                "” from My beats and Favorites? Your recordings stay unchanged."
              : kind === "replace"
                ? "Using “" +
                  form?.entry.name +
                  "” will replace unsaved changes in the library slot. Your four beat slots stay intact."
                : kind === "update"
                  ? "Replace “" +
                    e.source?.name +
                    "” with the current pattern, tempo and volume?"
                  : kind === "rename"
                    ? "Choose a name for this saved beat."
                    : "Save the current pattern, " +
                      e.current.bpm +
                      " BPM and " +
                      e.volume +
                      "% volume on this Mac."}
          </p>
          {nameField && (
            <input
              autoFocus
              aria-label="Beat name"
              placeholder="Song or beat name"
              value={name}
              maxLength={60}
              onChange={(ev) => {
                setName(ev.target.value);
                setError("");
              }}
            />
          )}
          <div className="beat-form-actions">
            <button type="button" onClick={cancel}>
              Cancel
            </button>
            <button
              className={kind === "delete" ? "delete-beat" : "open"}
              disabled={locked}
              type="submit"
            >
              {kind === "delete"
                ? "Delete beat"
                : kind === "rename"
                  ? "Rename"
                  : kind === "replace"
                    ? "Replace"
                    : kind === "update"
                      ? "Update beat"
                      : "Save beat"}
            </button>
          </div>
        </form>
      )}
      {error && <p role="alert">{error}</p>}
    </dialog>
  );
}
