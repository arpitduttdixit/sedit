import { useEffect, useRef, useState } from "react";
import {
  AudioLines,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  PanelLeftClose,
  Pencil,
  RefreshCw,
} from "lucide-react";

export type RecordingFolder = { date: string | null; files: string[] };

function fileLabel(path: string, dated: boolean) {
  const name = path.split("/").pop() ?? path;
  const timestamp = name.match(/^Take (\d{13})\.wav$/);
  if (!timestamp) return name;
  const time = new Date(Number(timestamp[1]));
  return dated
    ? "Take · " + time.toLocaleTimeString()
    : "Take · " + time.toLocaleString();
}

type Rename = (path: string, name: string) => Promise<void>;

function RenameDialog({
  file,
  onRename,
  close,
}: {
  file: string;
  onRename: Rename;
  close: () => void;
}) {
  const filename = file.split("/").pop()!;
  const dot = filename.lastIndexOf(".");
  const stem = filename.slice(0, dot);
  const [name, setName] = useState(stem);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);

  function dismiss() {
    dialog.current?.close();
    close();
  }

  useEffect(() => {
    dialog.current!.showModal();
    input.current!.select();
  }, []);

  return (
    <dialog
      ref={dialog}
      className="rename-dialog"
      aria-labelledby="rename-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!saving) dismiss();
      }}
    >
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          if (saving || !name.trim() || name.trim() === stem) return;
          setSaving(true);
          try {
            await onRename(file, name.trim());
            dismiss();
          } catch (e) {
            setSaving(false);
            setError(String(e));
            input.current?.focus();
          }
        }}
      >
        <h2 id="rename-title">
          <Pencil />
          Rename recording
        </h2>
        <p>{fileLabel(file, false)}</p>
        <label className="rename-field">
          <input
            aria-label="Recording name"
            ref={input}
            type="text"
            value={name}
            readOnly={saving}
            autoComplete="off"
            spellCheck={false}
            aria-invalid={!!error}
            aria-describedby={error ? "rename-error" : undefined}
            onChange={(e) => {
              setName(e.target.value);
              setError("");
            }}
          />
          <span>{filename.slice(dot)}</span>
        </label>
        {error && (
          <p role="alert" id="rename-error">
            {error}
          </p>
        )}
        <div className="rename-actions">
          <button type="button" disabled={saving} onClick={dismiss}>
            Cancel
          </button>
          <button
            className="open"
            type="submit"
            disabled={saving || !name.trim() || name.trim() === stem}
          >
            Rename
          </button>
        </div>
      </form>
    </dialog>
  );
}

export function RecordingLibrary({
  groups,
  selected,
  busy,
  loading,
  error,
  onSelect,
  onRename,
  onRefresh,
  onClose,
}: {
  groups: RecordingFolder[];
  selected: string;
  busy: boolean;
  loading: boolean;
  error: string;
  onSelect: (path: string) => void;
  onRename: Rename;
  onRefresh: () => void;
  onClose: () => void;
}) {
  const [renaming, setRenaming] = useState("");
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const selectedFolder = groups.find((group) => group.files.includes(selected));
  const activeKey = selectedFolder
    ? (selectedFolder.date ?? "older")
    : (groups[0]?.date ?? "older");

  useEffect(() => {
    setExpanded((previous) => ({ ...previous, [activeKey]: true }));
  }, [activeKey, selected]);

  return (
    <nav className="recording-library" aria-label="Recordings library">
      <div className="library-header">
        <FolderOpen />
        <strong>Recordings</strong>
        <div className="fill" />
        <button
          title="Refresh recordings"
          aria-label="Refresh recordings"
          disabled={loading}
          onClick={onRefresh}
        >
          <RefreshCw />
        </button>
        <button
          title="Hide recordings"
          aria-label="Hide recordings"
          onClick={onClose}
        >
          <PanelLeftClose />
        </button>
      </div>
      <div className="library-root" title="~/Music/SEDIT">
        ~/Music/SEDIT
      </div>
      <div className="library-tree">
        {error && (
          <p role="alert" className="library-message">
            {error}
          </p>
        )}
        {!groups.length && !error && (
          <p className="library-message">
            {loading
              ? "Loading recordings…"
              : "Your recordings will appear here."}
          </p>
        )}
        {groups.map((group) => {
          const key = group.date ?? "older";
          const open = expanded[key] ?? false;
          return (
            <div className="library-group" key={key}>
              <button
                className="library-folder"
                aria-expanded={open}
                onClick={() =>
                  setExpanded((previous) => ({ ...previous, [key]: !open }))
                }
              >
                {open ? <ChevronDown /> : <ChevronRight />}
                {open ? <FolderOpen /> : <Folder />}
                <span>{group.date ?? "Earlier recordings"}</span>
                <code>{group.files.length}</code>
              </button>
              {open && (
                <div className="library-files">
                  {group.files.length === 0 && (
                    <p className="library-message">No audio files</p>
                  )}
                  {group.files.map((file) => (
                    <div key={file} className="library-entry">
                      <button
                        className="library-file"
                        onKeyDown={(event) => {
                          if (event.key === "F2") {
                            event.preventDefault();
                            setRenaming(file);
                          }
                        }}
                        title={file}
                        aria-current={file === selected ? "true" : undefined}
                        disabled={busy}
                        onClick={() => onSelect(file)}
                      >
                        <AudioLines />
                        <span>{fileLabel(file, !!group.date)}</span>
                      </button>
                      <button
                        className="library-rename"
                        title="Rename recording (F2)"
                        aria-label={"Rename " + fileLabel(file, false)}
                        disabled={busy}
                        onClick={() => setRenaming(file)}
                      >
                        <Pencil />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
      {renaming && (
        <RenameDialog
          file={renaming}
          onRename={onRename}
          close={() => setRenaming("")}
        />
      )}
    </nav>
  );
}
