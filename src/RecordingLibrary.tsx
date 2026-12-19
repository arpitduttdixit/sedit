import { useEffect, useState } from "react";
import {
  AudioLines,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  PanelLeftClose,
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

export function RecordingLibrary({
  groups,
  selected,
  busy,
  loading,
  error,
  onSelect,
  onRefresh,
  onClose,
}: {
  groups: RecordingFolder[];
  selected: string;
  busy: boolean;
  loading: boolean;
  error: string;
  onSelect: (path: string) => void;
  onRefresh: () => void;
  onClose: () => void;
}) {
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
                    <button
                      key={file}
                      className="library-file"
                      title={file}
                      aria-current={file === selected ? "true" : undefined}
                      disabled={busy}
                      onClick={() => onSelect(file)}
                    >
                      <AudioLines />
                      <span>{fileLabel(file, !!group.date)}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </nav>
  );
}
