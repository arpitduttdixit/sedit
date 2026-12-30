import test from "node:test";
import assert from "node:assert/strict";
import {
  bankKey,
  barsOf,
  toggleHit,
  grooveOf,
  hasHits,
  libraryKey,
  initial,
  builtins,
  checkedName,
  snapshot,
  sameBeat,
  readBeats,
  readCollection,
  validTempo,
} from "../src/beats.ts";

const storage = new Map();
Object.defineProperty(globalThis, "localStorage", {
  value: { getItem: (key) => storage.get(key) ?? null },
});

test("all built-ins have distinct playable grids and stable unique IDs", () => {
  assert.equal(new Set(builtins.map((e) => e.id)).size, builtins.length);
  assert.equal(
    new Set(builtins.map((e) => e.beat.rows.join())).size,
    builtins.length,
  );
  for (const { beat } of builtins) {
    assert.ok(validTempo(beat.bpm));
    assert.ok(beat.volume >= 1 && beat.volume <= 100);
    assert.equal(beat.rows.length, 5);
    assert.ok(beat.rows.some(Boolean));
    assert.ok(
      beat.rows.every((n) => Number.isInteger(n) && n >= 0 && n <= 65535),
    );
  }
});

test("upgrade preserves four custom slots and selected tempo", () => {
  const beats = initial.map(({ rows, bpm }) => ({ rows, bpm }));
  beats[3] = { rows: [1, 2, 4, 8, 16], bpm: 117 };
  storage.set(bankKey, JSON.stringify({ beats, index: 3 }));
  const bank = readBeats();
  assert.equal(bank.index, 3);
  assert.deepEqual(bank.beats[3], { ...beats[3], volume: 35 });
});

test("reopen a modified copy and its independent saved version", () => {
  const entry = {
    id: "user-a",
    name: "Night walk",
    beat: snapshot(builtins[0].beat),
  };
  const working = { ...snapshot(entry.beat), sourceId: entry.id };
  working.rows[0] ^= 1;
  working.bpm = 133;
  working.volume = 78;
  storage.set(
    bankKey,
    JSON.stringify({ beats: [...initial, working], index: 4 }),
  );
  const library = { saved: [entry], favorites: [entry.id, builtins[0].id] };
  storage.set(libraryKey, JSON.stringify(library));
  assert.deepEqual(readCollection(), library);
  assert.deepEqual(readBeats().beats[4], working);
  assert.ok(sameBeat(readCollection().saved[0].beat, builtins[0].beat));
  assert.ok(!sameBeat(working, entry.beat));
});

test("names are unique, trimmed and editable", () => {
  const entries = [{ id: "user-a", name: "Test Song" }];
  assert.throws(() => checkedName("  ", entries));
  assert.throws(() => checkedName(" test song ", entries));
  assert.throws(() => checkedName(builtins[0].name, entries));
  assert.equal(checkedName(" Test song ", entries, "user-a"), "Test song");
});

test("bad entries and removed favorites do not break the collection", () => {
  const entry = { id: "user-ok", name: "Keep", beat: initial[1] };
  storage.set(
    libraryKey,
    JSON.stringify({
      saved: [
        entry,
        null,
        { ...entry, id: "user-bad", beat: { ...entry.beat, bpm: 0 } },
      ],
      favorites: ["user-bad", entry.id, "removed"],
    }),
  );
  assert.deepEqual(readCollection(), { saved: [entry], favorites: [entry.id] });
  storage.set(bankKey, "bad json");
  assert.deepEqual(readBeats(), { index: 0, beats: initial });
});

test("chart uses the supplied tempo and keeps the third-bar kick variation", () => {
  const beat = builtins.find((entry) => entry.id === "sweater-weather").beat;
  const bars = barsOf(beat);
  assert.equal(beat.bpm, 124);
  assert.deepEqual(
    bars.map((b) => b[0]),
    [1, 0, 65, 0],
  );
  for (const row of bars) assert.deepEqual(row.slice(1), [4112, 21845, 0, 0]);
  assert.deepEqual(grooveOf(beat).pattern.bars, bars);
  assert.deepEqual(grooveOf(initial[0]).pattern.steps, initial[0].rows);
});
test("a four-bar copy can change one bar and still play when bar one is empty", () => {
  const original = builtins.find(
    (entry) => entry.id === "sweater-weather",
  ).beat;
  const copy = snapshot(original);
  const edit = toggleHit(copy, 3, 4, 5);
  assert.equal(barsOf(edit)[3][4], 32);
  assert.equal(barsOf(original)[3][4], 0);
  assert.equal(barsOf(edit)[1][4], 0);
  assert.ok(!sameBeat(copy, edit));
  assert.ok(hasHits({ ...edit, rows: [0, 0, 0, 0, 0] }));
});
