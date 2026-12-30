// Five masks in kit order. The low bit plays on the first sixteenth.
export type Beat = {
  bpm: number;
  rows: number[];
  // Single-bar entries use rows alone. Four-bar loops store bars 2–4 here.
  extraBars?: number[][];
  volume: number;
  sourceId?: string;
};
export type Entry = { id: string; name: string; beat: Beat };
export type Collection = { saved: Entry[]; favorites: string[] };
export type Bank = { beats: Beat[]; index: number };
export const bankKey = "sedit.beatEditor.v1";
export const libraryKey = "sedit.beatLibrary.v1";
export const instruments = ["Kick", "Snare", "Hi-hat", "Clap", "Tom"];

function pattern(
  bpm: number,
  kick: number[],
  snare: number[],
  hat: number[],
  clap: number[] = [],
  tom: number[] = [],
  volume = 35,
): Beat {
  const rows = [kick, snare, hat, clap, tom].map((steps) =>
    steps.reduce((bits, n) => bits | (1 << (n - 1)), 0),
  );
  return { bpm, rows, volume };
}
export const initial = [
  pattern(96, [1, 9], [5, 13], [1, 3, 5, 7, 9, 11, 13, 15]),
  pattern(78, [1, 7, 12], [9], [1, 4, 7, 11, 15, 16], [], [6, 14]),
  pattern(124, [1, 5, 9, 13], [], [3, 7, 11, 15], [5, 13]),
  pattern(100, [], [], []),
];
// Opening loop from the supplied drum chart. The lower crosses use the snare.
const chartBar = (kick: number[]) =>
  pattern(124, kick, [5, 13], [1, 3, 5, 7, 9, 11, 13, 15]);
export const builtins: Entry[] = [
  {
    id: "sweater-weather",
    name: "Sweater Weather",
    beat: {
      ...chartBar([1]),
      extraBars: [chartBar([]).rows, chartBar([1, 7]).rows, chartBar([]).rows],
    },
  },
  {
    id: "dusk",
    name: "Indie Dusk",
    beat: pattern(
      94,
      [1, 6, 11],
      [5, 13],
      [1, 4, 7, 9, 12, 15, 16],
      [13],
      [8, 10],
      32,
    ),
  },
  {
    id: "porch",
    name: "Acoustic Ballad",
    beat: pattern(72, [1, 12], [], [3, 7, 11, 15], [9], [16], 26),
  },
  {
    id: "city",
    name: "Midnight Drive",
    beat: pattern(110, [1, 5, 9, 13], [5, 13], [3, 7, 11, 15], [8, 16], [], 38),
  },
  {
    id: "halftime",
    name: "Half-time Pocket",
    beat: pattern(
      84,
      [1, 4, 7, 14],
      [9],
      [1, 3, 4, 5, 7, 8, 9, 11, 12, 13, 15, 16],
      [],
      [6],
      34,
    ),
  },
  {
    id: "tom",
    name: "Rolling Toms",
    beat: pattern(
      102,
      [1, 9],
      [7, 15],
      [1, 5, 9, 13],
      [],
      [3, 4, 6, 11, 12, 14, 16],
      31,
    ),
  },
  {
    id: "clap",
    name: "Handclap Shuffle",
    beat: pattern(
      118,
      [1, 8, 11],
      [],
      [1, 4, 5, 8, 9, 12, 13, 16],
      [5, 12, 13],
      [],
      33,
    ),
  },
  {
    id: "sprint",
    name: "Fast Backbeat",
    beat: pattern(
      148,
      [1, 3, 9, 10, 15],
      [5, 13],
      [1, 3, 5, 7, 9, 11, 13, 15],
      [],
      [16],
      30,
    ),
  },
  {
    id: "sparse",
    name: "Bare Pulse",
    beat: pattern(60, [1, 5, 9, 13], [], [], [], [], 24),
  },
];

export function validTempo(bpm: number) {
  return Number.isInteger(bpm) && bpm >= 50 && bpm <= 200;
}
function validRows(rows: number[]) {
  return (
    Array.isArray(rows) &&
    rows.length === instruments.length &&
    rows.every((n) => Number.isInteger(n) && n >= 0 && n <= 65535)
  );
}
export function barsOf(beat: Beat) {
  return [beat.rows, ...(beat.extraBars ?? [])];
}
export function hasHits(beat: Beat) {
  return barsOf(beat).some((rows) => rows.some(Boolean));
}
export function grooveOf(b: Beat) {
  return {
    bpm: b.bpm,
    pattern: b.extraBars ? { bars: barsOf(b) } : { steps: b.rows },
  };
}
export function toggleHit(
  beat: Beat,
  bar: number,
  row: number,
  column: number,
): Beat {
  const bars = barsOf(beat);
  bars[bar] = bars[bar].map((bits, i) =>
    i === row ? bits ^ (1 << column) : bits,
  );
  return beat.extraBars
    ? { ...beat, rows: bars[0], extraBars: bars.slice(1) }
    : { ...beat, rows: bars[0] };
}
function validBeat(b: Beat) {
  return (
    b &&
    validTempo(b.bpm) &&
    validRows(b.rows) &&
    (b.extraBars === undefined ||
      (Array.isArray(b.extraBars) &&
        b.extraBars.length === 3 &&
        b.extraBars.every(validRows))) &&
    Number.isInteger(b.volume) &&
    b.volume >= 1 &&
    b.volume <= 100
  );
}
export function samePattern(a: Beat, b: Beat) {
  const bars = barsOf(a),
    other = barsOf(b);
  return (
    a.bpm === b.bpm &&
    bars.length === other.length &&
    bars.every((rows, bar) => rows.every((v, i) => v === other[bar][i]))
  );
}
export function sameBeat(a: Beat, b: Beat) {
  return a.volume === b.volume && samePattern(a, b);
}
export function readBeats(): Bank {
  try {
    const data = JSON.parse(localStorage.getItem(bankKey) ?? "null");
    if (
      Array.isArray(data?.beats) &&
      [initial.length, initial.length + 1].includes(data.beats.length) &&
      Number.isInteger(data.index) &&
      data.index >= 0 &&
      data.index < data.beats.length
    ) {
      // Earlier versions stored four patterns without monitor levels.
      const beats: Beat[] = data.beats.map((b: Beat) => ({
        ...b,
        volume: b.volume ?? 35,
      }));
      if (beats.every(validBeat)) return { beats, index: data.index };
    }
  } catch {
    /* Keep a usable bank even without storage. */
  }
  return { beats: initial, index: 0 };
}

export function readCollection(): Collection {
  try {
    const data = JSON.parse(localStorage.getItem(libraryKey) ?? "null");
    if (Array.isArray(data?.saved) && Array.isArray(data.favorites)) {
      const saved = data.saved.filter(
        (entry: Entry) =>
          entry &&
          typeof entry.id === "string" &&
          entry.id.startsWith("user-") &&
          typeof entry.name === "string" &&
          entry.name.trim() &&
          validBeat(entry.beat) &&
          hasHits(entry.beat),
      );
      const ids = new Set([...builtins, ...saved].map((entry) => entry.id));
      return {
        saved,
        favorites: data.favorites.filter((id: string) => ids.has(id)),
      };
    }
  } catch {
    /* Built-in patterns remain available. */
  }
  return { saved: [], favorites: [] };
}
export function checkedName(name: string, saved: Entry[], except?: string) {
  const value = name.trim().normalize();
  if (!value || value.length > 60)
    throw Error("Enter a name between 1 and 60 characters.");
  if (
    [...builtins, ...saved].some(
      (e) => e.id !== except && e.name.toLowerCase() === value.toLowerCase(),
    )
  )
    throw Error("A beat already has that name. Choose a different one.");
  return value;
}
export function snapshot(beat: Beat): Beat {
  return {
    rows: [...beat.rows],
    bpm: beat.bpm,
    volume: beat.volume,
    ...(beat.extraBars
      ? { extraBars: beat.extraBars.map((rows) => [...rows]) }
      : {}),
  };
}
