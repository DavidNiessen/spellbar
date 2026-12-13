import { deferUnlisten, type Unlisten } from "../ipc/backend";
import {
  commands,
  events,
  type NoteFile,
  type NoteFormat,
  type NoteHit_Serialize,
  type NoteSummary,
  type NotesChanged,
} from "../ipc/bindings.gen";
import type { LookSource } from "../look";

export type { NoteFile, NoteFormat, NoteSummary, NotesChanged };
export type NoteHit = NoteHit_Serialize;

/**
 * Everything a note window asks of the main process (NOTE-1). Notes are Markdown files in
 * the notes folder; `onChanged` reports changes made in any window or on disk.
 */
export interface NotesBackend extends LookSource {
  /** The note this window should show, once: after it opened and after `onShow`. */
  takeTarget(): Promise<string | null>;
  list(): Promise<NoteSummary[]>;
  search(query: string): Promise<NoteHit[]>;
  get(id: string): Promise<NoteFile>;
  /** Saves; an untitled note may come back with a new ID (named after its title). */
  save(id: string, text: string): Promise<NoteFile>;
  create(title: string | null): Promise<NoteFile>;
  /** Today's daily note, created when missing. */
  daily(): Promise<NoteFile>;
  trash(id: string): Promise<void>;
  setPinned(id: string, pinned: boolean): Promise<void>;
  /** Tells which note the window shows, so it reopens here and floats when pinned. */
  showing(id: string | null): Promise<void>;
  openInNewWindow(id: string): Promise<void>;
  copy(text: string, format: NoteFormat): Promise<void>;
  /** Saves a copy where the user picks; the path, or `null` when cancelled. */
  exportNote(title: string, text: string, format: NoteFormat): Promise<string | null>;
  /** Shows the note (or the folder, for `null`) in the file manager. */
  reveal(id: string | null): Promise<void>;
  openUrl(url: string): Promise<void>;
  onChanged(listener: (changes: NotesChanged) => void): Unlisten;
  /** The app asks the window to show what `takeTarget` answers. */
  onShow(listener: () => void): Unlisten;
}

/** The real backend: typed commands and events from the main process. */
export function createTauriNotesBackend(): NotesBackend {
  return {
    takeTarget: () => commands.notesTakeTarget(),
    list: () => commands.notesList(),
    search: (query) => commands.notesSearch(query) as Promise<NoteHit[]>,
    get: (id) => commands.notesGet(id),
    save: (id, text) => commands.notesSave(id, text),
    create: (title) => commands.notesCreate(title),
    daily: () => commands.notesDaily(),
    trash: async (id) => {
      await commands.notesTrash(id);
    },
    setPinned: async (id, pinned) => {
      await commands.notesSetPinned(id, pinned);
    },
    showing: async (id) => {
      await commands.notesShowing(id);
    },
    openInNewWindow: async (id) => {
      await commands.notesOpenWindow(id);
    },
    copy: async (text, format) => {
      await commands.notesCopy(text, format);
    },
    exportNote: (title, text, format) => commands.notesExport(title, text, format),
    reveal: async (id) => {
      await commands.notesReveal(id);
    },
    openUrl: async (url) => {
      await commands.openUrl(url);
    },
    onChanged: (listener) =>
      deferUnlisten(events.notesChanged.listen((event) => listener(event.payload))),
    onShow: (listener) => deferUnlisten(events.showNote.listen(() => listener())),
    themeSource: (id) => commands.themesSource(id),
    onLookChanged: (listener) =>
      deferUnlisten(
        events.settingsChanged.listen((event) => listener(event.payload.settings.appearance)),
      ),
    onThemesChanged: (listener) => deferUnlisten(events.themesChanged.listen(() => listener())),
  };
}
