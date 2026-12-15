import { Glyph, type Platform } from "@spellbar/ui";
import { Search } from "lucide-react";
import {
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { errorMessage } from "../ipc/backend";
import type { SettingsBackend } from "./backend";
import {
  isPageEntry,
  isPageId,
  PAGES,
  type PageId,
  pageTitle,
  pluginEntry,
  type SettingEntry,
  searchSettings,
} from "./catalog";
import { SettingsProvider } from "./context";
import { Banner, Button, rowAnchor } from "./controls";
import { AiPage } from "./pages/AiPage";
import { AppearancePage } from "./pages/AppearancePage";
import { BrowsersPage } from "./pages/BrowsersPage";
import { ClipboardPage } from "./pages/ClipboardPage";
import { CommandsPage } from "./pages/CommandsPage";
import { ContactsCalendarPage } from "./pages/ContactsCalendarPage";
import { DeveloperPage } from "./pages/DeveloperPage";
import { ExtensionsPage } from "./pages/ExtensionsPage";
import { FallbacksPage } from "./pages/FallbacksPage";
import { FilesPage } from "./pages/FilesPage";
import { FocusPage } from "./pages/FocusPage";
import { GeneralPage } from "./pages/GeneralPage";
import { QuicklinksPage, SnippetsPage } from "./pages/LibraryEditor";
import { NotesPage } from "./pages/NotesPage";
import { AboutPage, AdvancedPage, ScriptsPage } from "./pages/OtherPages";
import { PrivacyPage } from "./pages/PrivacyPage";
import { StorePage } from "./pages/StorePage";
import { SyncPage } from "./pages/SyncPage";
import { WindowManagementPage } from "./pages/WindowManagementPage";
import { WorkflowsPage } from "./pages/WorkflowsPage";
import styles from "./SettingsApp.module.css";
import type { SettingsState } from "./types";

const PAGE_COMPONENTS: Record<PageId, () => ReactNode> = {
  general: GeneralPage,
  appearance: AppearancePage,
  commands: CommandsPage,
  fallbacks: FallbacksPage,
  clipboard: ClipboardPage,
  files: FilesPage,
  browsers: BrowsersPage,
  developer: DeveloperPage,
  "contacts-calendar": ContactsCalendarPage,
  "window-management": WindowManagementPage,
  notes: NotesPage,
  focus: FocusPage,
  snippets: SnippetsPage,
  quicklinks: QuicklinksPage,
  scripts: ScriptsPage,
  workflows: WorkflowsPage,
  ai: AiPage,
  extensions: ExtensionsPage,
  store: StorePage,
  privacy: PrivacyPage,
  sync: SyncPage,
  advanced: AdvancedPage,
  about: AboutPage,
};

const LAST_PAGE_KEY = "spellbar.settings.page";

/** How long a row found by search stays highlighted. */
const HIGHLIGHT_MS = 1600;
/** How long search waits for a row that its page loads later. */
const ROW_WAIT_MS = 3000;

function lastPage(): PageId {
  try {
    const stored = localStorage.getItem(LAST_PAGE_KEY);
    return isPageId(stored) ? stored : "general";
  } catch {
    return "general";
  }
}

export interface SettingsAppProps {
  backend: SettingsBackend;
  platform: Platform;
  /** The page to open first: from a link or the command line; else the last page shown. */
  initialPage?: string | null;
  /** A row of the first page to scroll to, by its anchor, as a link asks. */
  initialRow?: string | null;
}

/** The settings window (SET-1): a sidebar of pages with search, and the page. */
export function SettingsApp({
  backend,
  platform,
  initialPage = null,
  initialRow = null,
}: SettingsAppProps) {
  const [state, setState] = useState<SettingsState | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [page, setPageState] = useState<PageId>(() =>
    isPageId(initialPage) ? initialPage : lastPage(),
  );
  const [query, setQuery] = useState("");
  const [target, setTarget] = useState<string | null>(() =>
    isPageId(initialPage) ? initialRow : null,
  );
  const searchRef = useRef<HTMLInputElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const navRefs = useRef<Partial<Record<PageId, HTMLButtonElement | null>>>({});
  const resultRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const setPage = useCallback((next: PageId) => {
    setPageState(next);
    try {
      localStorage.setItem(LAST_PAGE_KEY, next);
    } catch {
      // Private mode or no storage: the window just opens at General next time.
    }
  }, []);

  const openPage = useCallback(
    (next: string) => {
      if (!isPageId(next)) return;
      setQuery("");
      setPage(next);
    },
    [setPage],
  );

  useEffect(() => {
    let cancelled = false;
    backend
      .state()
      .then((loaded) => {
        if (!cancelled) setState(loaded);
      })
      .catch((error: unknown) => {
        if (!cancelled) setLoadError(errorMessage(error));
      });
    const stopSettings = backend.onSettingsChanged(setState);
    const stopPages = backend.onShowPage((next, row) => {
      if (isPageId(next)) {
        setQuery("");
        setPage(next);
        // A link to a plugin's settings names its row in Extensions.
        if (row) setTarget(row);
      }
    });
    return () => {
      cancelled = true;
      stopSettings();
      stopPages();
    };
  }, [backend, setPage]);

  // A page change starts at the top, unless search asked for a row.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the page is the trigger.
  useEffect(() => {
    if (!target) mainRef.current?.scrollTo?.({ top: 0 });
  }, [page]);

  // Scroll to the row search picked, highlight it and focus its control. Rows a page loads
  // later (such as AI presets) are waited for a moment.
  useEffect(() => {
    if (!target || !state) return;
    const reveal = (row: HTMLElement) => {
      setTarget(null);
      row.scrollIntoView({ block: "center" });
      row.setAttribute("data-highlight", "");
      const control = row.querySelector<HTMLElement>(
        "input, select, textarea, button:not([disabled]), [tabindex='0']",
      );
      control?.focus({ preventScroll: true });
      // A row that stands for something to open, such as a plugin in the extension tree.
      if (row.hasAttribute("data-open-on-reveal")) control?.click();
      setTimeout(() => row.removeAttribute("data-highlight"), HIGHLIGHT_MS);
    };
    const find = () => document.getElementById(rowAnchor(target));
    const row = find();
    if (row) {
      reveal(row);
      return;
    }
    const observer = new MutationObserver(() => {
      const later = find();
      if (later) {
        observer.disconnect();
        reveal(later);
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    const giveUp = setTimeout(() => {
      observer.disconnect();
      setTarget(null);
    }, ROW_WAIT_MS);
    return () => {
      observer.disconnect();
      clearTimeout(giveUp);
    };
  }, [target, state]);

  // Loaded plugins are found by name too, and open in Settings › Extensions.
  const [plugins, setPlugins] = useState<SettingEntry[]>([]);
  useEffect(() => {
    const load = () =>
      void backend
        .extensionList()
        .then((list) => setPlugins(list.map(pluginEntry)))
        .catch(() => setPlugins([]));
    load();
    return backend.onCommandsChanged(load);
  }, [backend]);

  const results = useMemo(() => searchSettings(query, plugins), [query, plugins]);
  const searching = query.trim().length > 0;

  const openResult = (result: SettingEntry) => {
    setQuery("");
    setPage(result.page);
    // A page opens at its top; a setting scrolls to its row.
    setTarget(isPageEntry(result) ? null : result.id);
  };

  // Mod+F searches the settings from anywhere in the window.
  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
      if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [platform]);

  const onSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape" && query) {
      event.preventDefault();
      setQuery("");
    } else if (event.key === "Enter" && results[0]) {
      event.preventDefault();
      openResult(results[0]);
    } else if (event.key === "ArrowDown" && searching) {
      event.preventDefault();
      resultRefs.current[0]?.focus();
    }
  };

  const onResultKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = index + (event.key === "ArrowDown" ? 1 : -1);
      if (next < 0) searchRef.current?.focus();
      else resultRefs.current[next]?.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      setQuery("");
      searchRef.current?.focus();
    }
  };

  const onNavKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    let next: number | undefined;
    if (step) next = (index + step + PAGES.length) % PAGES.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = PAGES.length - 1;
    if (next === undefined) return;
    event.preventDefault();
    const nextPage = PAGES[next];
    if (!nextPage) return;
    setPage(nextPage.id);
    navRefs.current[nextPage.id]?.focus();
  };

  const Page = PAGE_COMPONENTS[page];

  return (
    <div className={styles.window}>
      <aside className={styles.sidebar}>
        <label className={styles.search}>
          <Search size={15} aria-hidden="true" />
          <input
            ref={searchRef}
            type="search"
            placeholder="Search settings"
            aria-label="Search settings"
            aria-controls={searching ? "settings-results" : undefined}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={onSearchKeyDown}
            spellCheck={false}
            autoComplete="off"
          />
        </label>
        <nav className={styles.pages} aria-label="Settings pages">
          <ul className={styles.nav}>
            {PAGES.map((entry, index) => (
              <li key={entry.id}>
                <button
                  ref={(element) => {
                    navRefs.current[entry.id] = element;
                  }}
                  type="button"
                  className={styles.navItem}
                  aria-current={!searching && entry.id === page ? "page" : undefined}
                  tabIndex={entry.id === page ? 0 : -1}
                  onClick={() => {
                    setQuery("");
                    setPage(entry.id);
                  }}
                  onKeyDown={(event) => onNavKeyDown(event, index)}
                >
                  <span className={styles.navIcon}>
                    <Glyph name={entry.glyph} size={14} />
                  </span>
                  {entry.title}
                </button>
              </li>
            ))}
          </ul>
        </nav>
      </aside>
      <main ref={mainRef} className={styles.main} aria-labelledby="settings-title">
        <div className={styles.content}>
          {searching ? (
            <SearchResults
              query={query}
              results={results}
              resultRefs={resultRefs}
              onOpen={openResult}
              onKeyDown={onResultKeyDown}
            />
          ) : (
            <>
              <h1 id="settings-title" className={styles.title}>
                {pageTitle(page)}
              </h1>
              {loadError && <Banner tone="danger">{loadError}</Banner>}
              {state && <FileBanners state={state} backend={backend} />}
              {state ? (
                <SettingsProvider
                  backend={backend}
                  platform={platform}
                  state={state}
                  onState={setState}
                  openPage={openPage}
                >
                  <div key={page} className={styles.page}>
                    <Page />
                  </div>
                </SettingsProvider>
              ) : (
                !loadError && <p className={styles.loading}>Loading…</p>
              )}
            </>
          )}
        </div>
      </main>
    </div>
  );
}

function SearchResults({
  query,
  results,
  resultRefs,
  onOpen,
  onKeyDown,
}: {
  query: string;
  results: SettingEntry[];
  resultRefs: React.RefObject<(HTMLButtonElement | null)[]>;
  onOpen(result: SettingEntry): void;
  onKeyDown(event: KeyboardEvent<HTMLButtonElement>, index: number): void;
}) {
  return (
    <section id="settings-results" aria-labelledby="settings-title">
      <h1 id="settings-title" className={styles.title}>
        Search Results
      </h1>
      <p className={styles.resultCount} role="status">
        {results.length === 0
          ? `No settings match “${query.trim()}”.`
          : results.length === 1
            ? "1 setting found"
            : `${results.length} settings found`}
      </p>
      <ul className={styles.results}>
        {results.map((result, index) => {
          const page = PAGES.find((entry) => entry.id === result.page);
          return (
            <li key={`${result.page}-${result.id}`}>
              <button
                ref={(element) => {
                  resultRefs.current[index] = element;
                }}
                type="button"
                className={styles.result}
                onClick={() => onOpen(result)}
                onKeyDown={(event) => onKeyDown(event, index)}
              >
                <span className={styles.navIcon}>
                  <Glyph name={page?.glyph ?? "settings"} size={14} />
                </span>
                <span className={styles.resultLabel}>{result.label}</span>
                <span className={styles.resultPage}>
                  {isPageEntry(result) ? "Page" : page?.title}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** What is wrong with settings.toml: a syntax error, or values that can't be used. */
function FileBanners({ state, backend }: { state: SettingsState; backend: SettingsBackend }) {
  const open = () => void backend.openConfigFile("settings", "edit").catch(() => {});
  if (state.error) {
    return (
      <Banner tone="danger">
        <p>
          <strong>settings.toml can't be read</strong>, so Spellbar keeps the settings it had.
          Changes here are saved once the file is fixed.
        </p>
        <p className={styles.bannerDetail}>{state.error}</p>
        <Button onClick={open}>Open settings.toml</Button>
      </Banner>
    );
  }
  if (!state.problems.length) return null;
  return (
    <Banner>
      <p>
        <strong>
          {state.problems.length === 1
            ? "settings.toml has a problem"
            : `settings.toml has ${state.problems.length} problems`}
        </strong>
        . Spellbar uses the default for a value it can't use until the file is fixed.
      </p>
      <ul className={styles.problemList}>
        {state.problems.map((problem) => (
          <li key={problem.key}>
            <code>{problem.key}</code> {problem.message}
          </li>
        ))}
      </ul>
    </Banner>
  );
}
