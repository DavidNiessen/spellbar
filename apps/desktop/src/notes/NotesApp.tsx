import { Glyph, Kbd, type Platform, parseShortcut, shortcutKeys } from "@spellbar/ui";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Markdown } from "../bar/views/Markdown";
import { errorMessage } from "../ipc/backend";
import type { NoteFormat, NoteHit, NoteSummary, NotesBackend } from "./backend";
import { countTasks, countWords, titleOf } from "./markdown";
import { NoteEditor, type NoteEditorHandle } from "./NoteEditor";
import styles from "./NotesApp.module.css";

/** Quiet time after the last keystroke before a note is saved. */
export const SAVE_DELAY_MS = 600;

/** Where saving stands; `held` while a banner asks which version to keep. */
type Status = "saved" | "editing" | "saving" | "failed" | "held";

/** What a change on disk means for the open note. */
type Banner = { kind: "changed"; disk: string } | { kind: "removed" } | null;

export interface NotesAppProps {
  backend: NotesBackend;
  platform: Platform;
}

const noMedia = () => null;
/** Narrower windows start with the list of notes hidden, as a single note. */
const SIDEBAR_MIN_WIDTH = 600;

function relative(ms: number | null, now: number): string {
  if (ms === null) return "";
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d`;
  return new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** `mod+shift+p` as the platform writes it: ⌘⇧P, Ctrl+Shift+P. */
function shortcutLabel(shortcut: string, platform: Platform): string {
  const parsed = parseShortcut(shortcut);
  if (!parsed) return shortcut;
  return shortcutKeys(parsed, platform).join(platform === "macos" ? "" : "+");
}

/** Whether a key event has ⌘ (macOS) or Ctrl (elsewhere) and not the other one. */
function hasMod(event: KeyboardEvent | React.KeyboardEvent, platform: Platform): boolean {
  return platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
}

/**
 * A note window (NOTE-1): a Markdown editor that formats as you type, saving on its own; a
 * sidebar to find, create and switch notes; pin, preview, copy and export. Keyboard first:
 * ⌘N new note, ⌘⇧D today's note, ⌘P find a note, ⌘\ sidebar, ⌘E preview, ⌘⇧P pin, ⌘↵ tick
 * a task, ⌘S save now.
 */
export function NotesApp({ backend, platform }: NotesAppProps) {
  const editor = useRef<NoteEditorHandle>(null);
  const searchField = useRef<HTMLInputElement>(null);
  const menuButton = useRef<HTMLButtonElement>(null);
  const [notes, setNotes] = useState<NoteSummary[]>([]);
  const [current, setCurrent] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<{ id: string; text: string } | null>(null);
  const [text, setText] = useState("");
  const [status, setStatus] = useState<Status>("saved");
  const [banner, setBanner] = useState<Banner>(null);
  const [sidebar, setSidebar] = useState(() => window.innerWidth >= SIDEBAR_MIN_WIDTH);
  const [preview, setPreview] = useState(false);
  const [menu, setMenu] = useState(false);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<NoteHit[] | null>(null);
  const [selected, setSelected] = useState(0);
  const [message, setMessage] = useState<string | null>(null);
  const [confirmTrash, setConfirmTrash] = useState(false);

  // The truth for saving lives in refs: events and timers read them after renders.
  const idRef = useRef<string | null>(null);
  const textRef = useRef("");
  const savedRef = useRef("");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const saving = useRef<Promise<void> | null>(null);
  // While a banner asks about the disk, nothing is written, so the other program's version
  // stays on disk until the user picks one.
  const bannerRef = useRef<Banner>(null);
  const showBanner = useCallback((next: Banner) => {
    bannerRef.current = next;
    setBanner(next);
  }, []);

  const say = useCallback((text: string) => {
    setMessage(text);
    window.setTimeout(() => setMessage((shown) => (shown === text ? null : shown)), 2400);
  }, []);

  const refreshList = useCallback(async () => {
    try {
      setNotes(await backend.list());
    } catch (error) {
      console.warn("could not list the notes", error);
    }
  }, [backend]);

  /** Saves the open note now when it has unsaved text. */
  const save = useCallback(async () => {
    if (timer.current) {
      clearTimeout(timer.current);
      timer.current = null;
    }
    if (saving.current) await saving.current;
    const id = idRef.current;
    const text = textRef.current;
    if (bannerRef.current) {
      if (id !== null && text !== savedRef.current) setStatus("held");
      return;
    }
    if (id === null || text === savedRef.current) {
      if (id !== null) setStatus("saved");
      return;
    }
    setStatus("saving");
    const work = (async () => {
      try {
        const file = await backend.save(id, text);
        savedRef.current = text;
        if (file.summary.id !== id && idRef.current === id) {
          idRef.current = file.summary.id;
          setCurrent(file.summary.id);
        }
        setStatus(textRef.current === text ? "saved" : "editing");
      } catch (error) {
        console.warn("could not save the note", error);
        setStatus("failed");
        say(errorMessage(error));
      }
    })();
    saving.current = work;
    await work;
    saving.current = null;
  }, [backend, say]);

  /** Shows note `id`, saving the open one first. */
  const open = useCallback(
    async (id: string) => {
      await save();
      try {
        const file = await backend.get(id);
        idRef.current = file.summary.id;
        textRef.current = file.text;
        savedRef.current = file.text;
        setCurrent(file.summary.id);
        setText(file.text);
        setLoaded((before) => before ?? { id: file.summary.id, text: file.text });
        editor.current?.load(file.text);
        setStatus("saved");
        showBanner(null);
        setPreview(false);
        await backend.showing(file.summary.id);
      } catch (error) {
        say(errorMessage(error));
      }
    },
    [backend, save, say, showBanner],
  );

  const create = useCallback(
    async (title: string | null) => {
      try {
        const file = await backend.create(title);
        await open(file.summary.id);
        await refreshList();
        editor.current?.focus();
      } catch (error) {
        say(errorMessage(error));
      }
    },
    [backend, open, refreshList, say],
  );

  const openDaily = useCallback(async () => {
    try {
      const file = await backend.daily();
      await open(file.summary.id);
      await refreshList();
      editor.current?.focus();
    } catch (error) {
      say(errorMessage(error));
    }
  }, [backend, open, refreshList, say]);

  /** Opens the target the app asked for, else the most recent note, else a new one. */
  const openTarget = useCallback(async () => {
    const target = await backend.takeTarget().catch(() => null);
    const list = await backend.list().catch(() => [] as NoteSummary[]);
    setNotes(list);
    const id = target ?? idRef.current ?? list[0]?.id ?? null;
    if (id) await open(id);
    else await create(null);
    editor.current?.focus();
  }, [backend, create, open]);

  useEffect(() => {
    void openTarget();
    const stopShow = backend.onShow(() => void openTarget());
    return stopShow;
  }, [backend, openTarget]);

  // Changes from other windows and from the disk.
  useEffect(
    () =>
      backend.onChanged(async (changes) => {
        void refreshList();
        // A save that renames an untitled note reports the old name as removed: wait for it,
        // so the open note's name is the new one.
        if (saving.current) await saving.current;
        const id = idRef.current;
        if (id === null) return;
        if (changes.removed.includes(id) && !changes.changed.includes(id)) {
          showBanner({ kind: "removed" });
          setStatus((now) => (now === "saved" ? now : "held"));
          return;
        }
        if (!changes.changed.includes(id)) return;
        let disk: string;
        try {
          disk = (await backend.get(id)).text;
        } catch {
          return;
        }
        if (idRef.current !== id || disk === textRef.current) {
          savedRef.current = disk === textRef.current ? disk : savedRef.current;
          return;
        }
        if (disk === savedRef.current) return;
        if (textRef.current === savedRef.current) {
          // No unsaved typing here: follow the disk.
          textRef.current = disk;
          savedRef.current = disk;
          setText(disk);
          editor.current?.setText(disk);
        } else {
          showBanner({ kind: "changed", disk });
          setStatus("held");
        }
      }),
    [backend, refreshList, showBanner],
  );

  // Unsaved text is saved when the window closes or hides.
  useEffect(() => {
    const flush = () => void save();
    window.addEventListener("beforeunload", flush);
    window.addEventListener("blur", flush);
    return () => {
      window.removeEventListener("beforeunload", flush);
      window.removeEventListener("blur", flush);
    };
  }, [save]);

  const edited = useCallback(
    (next: string) => {
      textRef.current = next;
      setText(next);
      setStatus(bannerRef.current ? "held" : "editing");
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(() => void save(), SAVE_DELAY_MS);
    },
    [save],
  );

  // Search in the sidebar.
  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed) {
      setHits(null);
      return;
    }
    let live = true;
    backend
      .search(trimmed)
      .then((found) => {
        if (live) setHits(found);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [backend, query]);

  const rows: { note: NoteSummary; line: string | null }[] = useMemo(
    () =>
      hits === null
        ? notes.map((note) => ({ note, line: null }))
        : hits.map((hit) => ({ note: hit.note, line: hit.line ?? null })),
    [hits, notes],
  );
  useEffect(() => setSelected((index) => Math.min(index, Math.max(rows.length - 1, 0))), [rows]);

  const summary = notes.find((note) => note.id === current) ?? null;
  const pinned = summary?.pinned ?? false;
  const title = titleOf(text) ?? "Untitled";
  const tasks = countTasks(text);
  const words = countWords(text);

  const togglePin = useCallback(async () => {
    const id = idRef.current;
    if (!id) return;
    await save();
    try {
      await backend.setPinned(idRef.current ?? id, !pinned);
      await refreshList();
      say(pinned ? "Unpinned" : "Pinned · stays on top");
    } catch (error) {
      say(errorMessage(error));
    }
  }, [backend, pinned, refreshList, save, say]);

  const copy = useCallback(
    async (format: NoteFormat) => {
      setMenu(false);
      try {
        await backend.copy(textRef.current, format);
        say(
          format === "html"
            ? "Copied as HTML"
            : format === "plain"
              ? "Copied as Plain Text"
              : "Copied as Markdown",
        );
      } catch (error) {
        say(errorMessage(error));
      }
    },
    [backend, say],
  );

  const exportAs = useCallback(
    async (format: NoteFormat) => {
      setMenu(false);
      try {
        const path = await backend.exportNote(title, textRef.current, format);
        if (path) say("Exported");
      } catch (error) {
        say(errorMessage(error));
      }
    },
    [backend, say, title],
  );

  const trash = useCallback(async () => {
    setConfirmTrash(false);
    const id = idRef.current;
    if (!id) return;
    try {
      if (timer.current) clearTimeout(timer.current);
      savedRef.current = textRef.current;
      await backend.trash(id);
      const list = await backend.list();
      setNotes(list);
      idRef.current = null;
      const next = list.find((note) => note.id !== id);
      if (next) await open(next.id);
      else await create(null);
      say("Moved to Trash");
    } catch (error) {
      say(errorMessage(error));
    }
  }, [backend, create, open, say]);

  const focusSearch = useCallback(() => {
    setSidebar(true);
    window.setTimeout(() => searchField.current?.select(), 0);
  }, []);

  // Window shortcuts.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!hasMod(event, platform)) return;
      const key = event.key.toLowerCase();
      const run = (action: () => void) => {
        event.preventDefault();
        action();
      };
      if (key === "n" && !event.shiftKey) run(() => void create(null));
      else if (key === "n" && event.shiftKey && idRef.current) {
        const id = idRef.current;
        run(() => void save().then(() => backend.openInNewWindow(id)));
      } else if (key === "d" && event.shiftKey) run(() => void openDaily());
      else if (key === "p" && !event.shiftKey) run(focusSearch);
      else if (key === "p" && event.shiftKey) run(() => void togglePin());
      else if (key === "\\") run(() => setSidebar((open) => !open));
      else if (key === "e" && !event.shiftKey) run(() => setPreview((shown) => !shown));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [backend, create, focusSearch, openDaily, platform, save, togglePin]);

  const onSearchKey = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setSelected((index) => Math.min(index + 1, rows.length - 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setSelected((index) => Math.max(index - 1, 0));
    } else if (event.key === "Enter") {
      event.preventDefault();
      const row = rows[selected];
      if (row) {
        void open(row.note.id).then(() => editor.current?.focus());
        setQuery("");
      } else if (query.trim()) {
        void create(query.trim());
        setQuery("");
      }
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (query) setQuery("");
      else editor.current?.focus();
    }
  };

  const mod = (key: string) =>
    key === "\\"
      ? `${platform === "macos" ? "⌘" : "Ctrl+"}\\`
      : shortcutLabel(`mod+${key}`, platform);
  const now = Date.now();
  const statusText =
    status === "saving"
      ? "Saving…"
      : status === "editing"
        ? "Edited"
        : status === "failed"
          ? "Not saved"
          : status === "held"
            ? banner?.kind === "changed"
              ? "Not saved until you choose a version"
              : "Not saved"
            : "Saved";

  return (
    <div className={styles.window} data-sidebar={sidebar ? "open" : "closed"}>
      {sidebar && (
        <nav className={styles.sidebar} aria-label="Notes">
          <div className={styles.searchRow}>
            <Glyph name="search" size={14} className={styles.searchIcon ?? ""} />
            <input
              ref={searchField}
              className={styles.search}
              type="search"
              placeholder="Find or create a note"
              aria-label="Find or create a note"
              aria-controls="notes-list"
              aria-activedescendant={rows[selected] ? `note-${selected}` : undefined}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setSelected(0);
              }}
              onKeyDown={onSearchKey}
            />
          </div>
          <div className={styles.quick}>
            <button type="button" className={styles.quickButton} onClick={() => void create(null)}>
              <Glyph name="square-pen" size={14} /> New
              <Kbd className={styles.kbd ?? ""} shortcut="mod+n" platform={platform} />
            </button>
            <button type="button" className={styles.quickButton} onClick={() => void openDaily()}>
              <Glyph name="calendar-days" size={14} /> Today
            </button>
          </div>
          <div id="notes-list" className={styles.list} role="listbox" aria-label="Notes">
            {rows.map(({ note, line }, index) => (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the search field moves through the list and opens notes (aria-activedescendant pattern).
              <div
                key={note.id}
                id={`note-${index}`}
                role="option"
                tabIndex={-1}
                aria-selected={note.id === current}
                className={styles.row}
                data-active={index === selected && query.trim() ? "true" : undefined}
                data-current={note.id === current ? "true" : undefined}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => void open(note.id).then(() => editor.current?.focus())}
              >
                <span className={styles.rowTitle}>
                  {note.pinned && <Glyph name="pin" size={12} className={styles.pin ?? ""} />}
                  {note.title}
                </span>
                <span className={styles.rowMeta}>
                  <span className={styles.rowExcerpt}>{line ?? note.excerpt}</span>
                  <span className={styles.rowTime}>{relative(note.modifiedMs, now)}</span>
                </span>
              </div>
            ))}
            {rows.length === 0 && query.trim() && (
              <p className={styles.empty}>↵ creates “{query.trim()}”</p>
            )}
          </div>
        </nav>
      )}
      <main className={styles.main}>
        <header className={styles.toolbar}>
          <button
            type="button"
            className={styles.iconButton}
            aria-label="Show Notes"
            aria-pressed={sidebar}
            title={`Notes (${mod("\\")})`}
            onClick={() => setSidebar((open) => !open)}
          >
            <Glyph name="panel-left" size={16} />
          </button>
          <h1 className={styles.title} title={current ?? undefined}>
            {summary?.daily && (
              <Glyph name="calendar-days" size={14} className={styles.titleIcon ?? ""} />
            )}
            {title}
          </h1>
          <button
            type="button"
            className={styles.iconButton}
            aria-label={pinned ? "Unpin Note" : "Pin Note"}
            aria-pressed={pinned}
            data-on={pinned ? "true" : undefined}
            title={`${pinned ? "Unpin" : "Pin on top"} (${shortcutLabel("mod+shift+p", platform)})`}
            onClick={() => void togglePin()}
          >
            <Glyph name="pin" size={16} />
          </button>
          <button
            type="button"
            className={styles.iconButton}
            aria-label="Preview"
            aria-pressed={preview}
            data-on={preview ? "true" : undefined}
            title={`Preview (${mod("e")})`}
            onClick={() => setPreview((shown) => !shown)}
          >
            <Glyph name="eye" size={16} />
          </button>
          <div className={styles.menuAnchor}>
            <button
              ref={menuButton}
              type="button"
              className={styles.iconButton}
              aria-label="More"
              aria-haspopup="menu"
              aria-expanded={menu}
              onClick={() => setMenu((open) => !open)}
            >
              <Glyph name="list" size={16} />
            </button>
            {menu && (
              <NoteMenu
                platform={platform}
                onClose={() => {
                  setMenu(false);
                  menuButton.current?.focus();
                }}
                items={[
                  {
                    label: "Open in New Window",
                    hint: "mod+shift+n",
                    run: () => {
                      setMenu(false);
                      const id = idRef.current;
                      if (id) void save().then(() => backend.openInNewWindow(idRef.current ?? id));
                    },
                  },
                  { label: "Copy as Markdown", run: () => void copy("markdown") },
                  { label: "Copy as HTML", run: () => void copy("html") },
                  { label: "Copy as Plain Text", run: () => void copy("plain") },
                  { label: "Export as Markdown…", run: () => void exportAs("markdown") },
                  { label: "Export as HTML…", run: () => void exportAs("html") },
                  {
                    label: "Show in Folder",
                    run: () => {
                      setMenu(false);
                      void backend.reveal(idRef.current);
                    },
                  },
                  {
                    label: "Move to Trash…",
                    destructive: true,
                    run: () => {
                      setMenu(false);
                      setConfirmTrash(true);
                    },
                  },
                ]}
              />
            )}
          </div>
        </header>
        {confirmTrash && (
          <div className={styles.banner} role="alertdialog" aria-label="Move to Trash">
            <span>Move “{title}” to the Trash?</span>
            <button
              type="button"
              data-destructive="true"
              ref={(button) => button?.focus()}
              onClick={() => void trash()}
            >
              Move to Trash
            </button>
            <button
              type="button"
              onClick={() => {
                setConfirmTrash(false);
                editor.current?.focus();
              }}
            >
              Cancel
            </button>
          </div>
        )}
        {banner && (
          <div className={styles.banner} role="alert">
            {banner.kind === "changed" ? (
              <>
                <span>This note changed on disk while you were editing it.</span>
                <button
                  type="button"
                  onClick={() => {
                    textRef.current = banner.disk;
                    savedRef.current = banner.disk;
                    setText(banner.disk);
                    editor.current?.setText(banner.disk);
                    setStatus("saved");
                    showBanner(null);
                  }}
                >
                  Use Disk Version
                </button>
                <button
                  type="button"
                  onClick={() => {
                    savedRef.current = banner.disk;
                    showBanner(null);
                    void save();
                  }}
                >
                  Keep Mine
                </button>
              </>
            ) : (
              <>
                <span>This note was moved or deleted outside Spellbar.</span>
                <button
                  type="button"
                  onClick={() => {
                    savedRef.current = "";
                    showBanner(null);
                    void save();
                  }}
                >
                  Save Again
                </button>
              </>
            )}
          </div>
        )}
        <div className={styles.body}>
          {loaded && (
            <NoteEditor
              ref={editor}
              initialText={loaded.text}
              onChange={edited}
              onSave={() => void save()}
              hint={`Start with a title, then write. ${shortcutLabel("mod+enter", platform)} ticks a task.`}
              className={preview ? styles.hidden : styles.editor}
            />
          )}
          {preview && (
            <article className={styles.preview} aria-label="Preview">
              <Markdown
                markdown={text}
                onOpenUrl={(url) => void backend.openUrl(url)}
                mediaUrl={noMedia}
              />
            </article>
          )}
        </div>
        <footer className={styles.footer}>
          <span>
            {words} {words === 1 ? "word" : "words"}
          </span>
          {tasks.total > 0 && (
            <span>
              <Glyph name="list-checks" size={12} /> {tasks.done}/{tasks.total}
            </span>
          )}
          <span className={styles.spacer} />
          <span role="status" aria-live="polite" data-status={message ? "message" : status}>
            {message ?? statusText}
          </span>
        </footer>
      </main>
    </div>
  );
}

interface MenuItem {
  label: string;
  hint?: string;
  destructive?: boolean;
  run(): void;
}

/** The More menu: arrow keys, Home and End move, ↵ runs, Esc and Tab close. */
function NoteMenu({
  items,
  onClose,
  platform,
}: {
  items: MenuItem[];
  onClose(): void;
  platform: Platform;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector<HTMLButtonElement>("button")?.focus();
    const away = (event: MouseEvent) => {
      if (!list.current?.contains(event.target as Node)) onClose();
    };
    window.addEventListener("mousedown", away);
    return () => window.removeEventListener("mousedown", away);
  }, [onClose]);
  const onKey = (event: React.KeyboardEvent) => {
    const buttons = [...(list.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      buttons[(at + step + buttons.length) % buttons.length]?.focus();
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      buttons[event.key === "Home" ? 0 : buttons.length - 1]?.focus();
    } else if (event.key === "Escape" || event.key === "Tab") {
      // A menu is not a stop of its own: Tab, like Escape, closes it and goes back to its
      // button.
      event.preventDefault();
      onClose();
    }
  };
  return (
    <div ref={list} className={styles.menu} role="menu" aria-label="Note" onKeyDown={onKey}>
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          tabIndex={-1}
          className={styles.menuItem}
          data-destructive={item.destructive ? "true" : undefined}
          onClick={item.run}
        >
          <span>{item.label}</span>
          {item.hint && (
            <Kbd className={styles.kbd ?? ""} shortcut={item.hint} platform={platform} />
          )}
        </button>
      ))}
    </div>
  );
}
