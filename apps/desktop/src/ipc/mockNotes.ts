import type {
  NoteFile,
  NoteFormat,
  NoteHit,
  NoteSummary,
  NotesBackend,
  NotesChanged,
} from "../notes/backend";
import { countTasks, titleOf } from "../notes/markdown";

export interface MockNote {
  id: string;
  text: string;
  modifiedMs: number;
  pinned?: boolean;
}

export interface MockNotesOptions {
  /** Delay of every call, in milliseconds. */
  latencyMs?: number;
  notes?: MockNote[];
  /** What `takeTarget` answers first. */
  target?: string | null;
}

/** The mock's state, for tests to change and look into. */
export interface MockNotesBackend extends NotesBackend {
  notes: Map<string, MockNote>;
  copied: { text: string; format: NoteFormat }[];
  saves: { id: string; text: string }[];
  showing: NotesBackend["showing"] & { last: string | null };
  /** Changes a note as another program would and reports it. */
  editOnDisk(id: string, text: string): void;
  /** Removes a note as another program would and reports it. */
  removeOnDisk(id: string): void;
}

const HOUR = 3_600_000;

export const SAMPLE_NOTES: MockNote[] = [
  {
    id: "Launch checklist.md",
    text: "# Launch checklist\n\nShip the **1.0** build on Friday.\n\n- [x] Release notes\n- [x] Screenshots for the website\n- [ ] Tag the release\n- [ ] Announce in the forum\n\n> Keep the changelog short.\n",
    modifiedMs: Date.now() - 5 * 60_000,
    pinned: true,
  },
  {
    id: "Daily/2026-12-13.md",
    text: "# Sunday, December 13, 2026\n\n- [x] Review pull requests\n- [ ] Write the focus docs\n",
    modifiedMs: Date.now() - 2 * HOUR,
  },
  {
    id: "Reading list.md",
    text: "# Reading list\n\n1. *The Pragmatic Programmer*\n2. `Designing Data-Intensive Applications`\n3. A Philosophy of Software Design\n",
    modifiedMs: Date.now() - 30 * HOUR,
  },
  {
    id: "Ideas.md",
    text: "# Ideas\n\nA [markdown](https://commonmark.org) scratchpad for things to try.\n",
    modifiedMs: Date.now() - 80 * HOUR,
  },
];

function excerpt(text: string): string {
  const lines = text
    .split("\n")
    .map((line) => titleOf(line) ?? "")
    .filter(Boolean);
  return lines.slice(1).join(" · ").slice(0, 140);
}

function summary(note: MockNote): NoteSummary {
  const tasks = countTasks(note.text);
  return {
    id: note.id,
    title: titleOf(note.text) ?? note.id.replace(/\.md$/, "").split("/").pop() ?? note.id,
    excerpt: excerpt(note.text),
    modifiedMs: note.modifiedMs,
    tasksDone: tasks.done,
    tasksTotal: tasks.total,
    daily: note.id.startsWith("Daily/"),
    pinned: note.pinned ?? false,
  };
}

/** An in-memory notes folder for the browser development server and tests. */
export function createMockNotesBackend(options: MockNotesOptions = {}): MockNotesBackend {
  const latency = options.latencyMs ?? 0;
  const wait = () => new Promise<void>((resolve) => setTimeout(resolve, latency));
  const notes = new Map((options.notes ?? []).map((note) => [note.id, { ...note }]));
  const changed = new Set<(changes: NotesChanged) => void>();
  const shown = new Set<() => void>();
  let target = options.target ?? null;
  const emit = (changes: NotesChanged) => {
    for (const listener of changed) listener(changes);
  };
  const file = (id: string): NoteFile => {
    const note = notes.get(id);
    if (!note) throw new Error(`The note “${id}” no longer exists`);
    return { summary: summary(note), text: note.text };
  };
  const freeId = (stem: string) => {
    for (let number = 1; ; number++) {
      const id = number === 1 ? `${stem}.md` : `${stem} ${number}.md`;
      if (!notes.has(id)) return id;
    }
  };
  const showing = Object.assign(
    async (id: string | null) => {
      showing.last = id;
    },
    { last: null as string | null },
  );
  const backend: MockNotesBackend = {
    notes,
    copied: [],
    saves: [],
    showing,
    editOnDisk(id, text) {
      const note = notes.get(id);
      if (note) note.text = text;
      else notes.set(id, { id, text, modifiedMs: Date.now() });
      emit({ changed: [id], removed: [] });
    },
    removeOnDisk(id) {
      notes.delete(id);
      emit({ changed: [], removed: [id] });
    },
    async takeTarget() {
      await wait();
      const answer = target;
      target = null;
      return answer;
    },
    async list() {
      await wait();
      return [...notes.values()]
        .map(summary)
        .sort(
          (a, b) =>
            Number(b.pinned) - Number(a.pinned) || (b.modifiedMs ?? 0) - (a.modifiedMs ?? 0),
        );
    },
    async search(query) {
      await wait();
      const words = query.toLowerCase().split(/\s+/).filter(Boolean);
      const hits: NoteHit[] = [];
      for (const note of notes.values()) {
        const text = note.text.toLowerCase();
        if (words.every((word) => text.includes(word))) {
          const line =
            note.text.split("\n").find((line) => line.toLowerCase().includes(words[0] ?? "")) ??
            null;
          hits.push({ note: summary(note), line: line === note.text.split("\n")[0] ? null : line });
        }
      }
      return hits;
    },
    async get(id) {
      await wait();
      return file(id);
    },
    async save(id, text) {
      await wait();
      backend.saves.push({ id, text });
      let newId = id;
      const pinned = notes.get(id)?.pinned ?? false;
      if (/^Untitled( \d+)?\.md$/.test(id) && titleOf(text)) {
        newId = freeId(titleOf(text) ?? "Untitled");
        notes.delete(id);
      }
      notes.set(newId, {
        id: newId,
        text,
        modifiedMs: Date.now(),
        pinned,
      });
      emit({ changed: [newId], removed: newId === id ? [] : [id] });
      return file(newId);
    },
    async create(title) {
      await wait();
      const id = freeId(title ?? "Untitled");
      notes.set(id, { id, text: title ? `# ${title}\n\n` : "", modifiedMs: Date.now() });
      emit({ changed: [id], removed: [] });
      return file(id);
    },
    async daily() {
      await wait();
      const id = `Daily/${new Date().toISOString().slice(0, 10)}.md`;
      if (!notes.has(id)) {
        notes.set(id, { id, text: "# Today\n\n- [ ] ", modifiedMs: Date.now() });
        emit({ changed: [id], removed: [] });
      }
      return file(id);
    },
    async trash(id) {
      await wait();
      notes.delete(id);
      emit({ changed: [], removed: [id] });
    },
    async setPinned(id, pinned) {
      await wait();
      const note = notes.get(id);
      if (note) note.pinned = pinned;
      emit({ changed: [id], removed: [] });
    },
    async openInNewWindow() {
      await wait();
    },
    async copy(text, format) {
      await wait();
      backend.copied.push({ text, format });
    },
    async exportNote() {
      await wait();
      return "/home/user/Documents/note.md";
    },
    async reveal() {
      await wait();
    },
    async openUrl() {
      await wait();
    },
    onChanged(listener) {
      changed.add(listener);
      return () => changed.delete(listener);
    },
    onShow(listener) {
      shown.add(listener);
      return () => shown.delete(listener);
    },
    themeSource: async () => null,
    onLookChanged: () => () => {},
    onThemesChanged: () => () => {},
  };
  return backend;
}
