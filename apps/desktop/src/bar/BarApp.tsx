import { matchesShortcut, type Platform, parseShortcut } from "@glinto/ui";
import {
  type KeyboardEvent,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Backend } from "../ipc/backend";
import type { ActionSpec } from "../ipc/types";
import { ActionPanel } from "./ActionPanel";
import styles from "./BarApp.module.css";
import { ConfirmDialog } from "./ConfirmDialog";
import { EmptyResults, ViewEmpty } from "./EmptyResults";
import { Footer } from "./Footer";
import { listItems, listRows, toRows } from "./model";
import { optionId, ResultList } from "./ResultList";
import { SearchField } from "./SearchField";
import { useBar } from "./useBar";
import { DetailPane } from "./views/DetailPane";
import { TileGrid } from "./views/TileGrid";

export interface BarAppProps {
  backend: Backend;
  platform: Platform;
  /** The OS draws a translucent material behind the window. */
  vibrancy: boolean;
  /** Start visible (browser development) instead of waiting for the hotkey. */
  startShown?: boolean;
}

/** Results per page for Page Up / Page Down. */
const PAGE = 8;
/** Pixels an arrow key scrolls a detail view. */
const SCROLL_STEP = 48;
const ROOT_LABEL = "Search for apps and commands";

/** The launcher bar. */
export function BarApp({ backend, platform, vibrancy, startShown = false }: BarAppProps) {
  const bar = useBar(backend, { startShown });
  const inputRef = useRef<HTMLInputElement>(null);
  const argumentRefs = useRef<(HTMLInputElement | HTMLSelectElement | null)[]>([]);
  const detailRef = useRef<HTMLDivElement>(null);
  const dropdownRef = useRef<HTMLSelectElement>(null);
  const listId = useId();
  const [repeating, setRepeating] = useState(false);
  const [modHeld, setModHeld] = useState(false);
  const [invalidArgument, setInvalidArgument] = useState(-1);
  const { top, selection } = bar;
  const actions = selection?.actions ?? [];

  const rows = useMemo(() => {
    if (!top) return toRows(bar.response);
    return top.view.type === "list" ? listRows(top.view) : [];
  }, [top, bar.response]);

  // Focus and select the query every time the bar appears.
  // biome-ignore lint/correctness/useExhaustiveDependencies: showCount is the trigger.
  useEffect(() => {
    if (bar.phase !== "shown") return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [bar.showCount, bar.phase]);

  // Return focus to the search field when the action panel or a question closes, and when
  // the screen changes.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the top view's ID is a trigger.
  useEffect(() => {
    if (!bar.panelOpen && !bar.pending) inputRef.current?.focus();
  }, [bar.panelOpen, bar.pending, top?.id]);

  // A new selection starts without complaints about its arguments.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reset when the selection changes.
  useEffect(() => setInvalidArgument(-1), [selection?.id]);

  // Track the platform modifier to reveal ⌘1…⌘9 hints while it is held.
  useEffect(() => {
    const modifier = platform === "macos" ? "Meta" : "Control";
    const down = (event: globalThis.KeyboardEvent) => {
      if (event.key === modifier) setModHeld(true);
    };
    const up = (event: globalThis.KeyboardEvent) => {
      if (event.key === modifier) setModHeld(false);
    };
    const reset = () => setModHeld(false);
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", reset);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", reset);
    };
  }, [platform]);

  const focusArgument = useCallback((index: number) => {
    const field = argumentRefs.current[index];
    if (!field) return false;
    field.focus();
    if (field instanceof HTMLInputElement) field.select();
    return true;
  }, []);

  /** Runs an action; when the command still needs input, points at the field instead. */
  const runAction = useCallback(
    async (action: ActionSpec, index?: number) => {
      const missing = await bar.run(action, index);
      if (missing !== null) {
        // The fields render once the command is selected; wait a frame for a clicked one.
        requestAnimationFrame(() => {
          if (focusArgument(missing)) setInvalidArgument(index === undefined ? missing : -1);
        });
      }
    },
    [bar, focusArgument],
  );

  const runIndex = useCallback(
    (index: number, actionIndex = 0) => {
      const action = bar.actionsAt(index)[actionIndex];
      if (action) void runAction(action, index);
    },
    [bar, runAction],
  );

  const runSelected = useCallback(
    (actionIndex: number) => {
      const action = actions[actionIndex];
      if (action) void runAction(action);
    },
    [actions, runAction],
  );

  const scrollDetail = (delta: number) => {
    detailRef.current?.scrollBy({ top: delta, behavior: "smooth" });
  };

  /** Keys shared by the search field and the argument fields. */
  const handleCommonKeys = (event: KeyboardEvent<HTMLElement>, mod: boolean): boolean => {
    // Item-specific shortcuts first (other than the primary action on Enter).
    for (const action of actions) {
      const shortcut = action.shortcut ? parseShortcut(action.shortcut) : null;
      if (
        shortcut &&
        shortcut.key !== "enter" &&
        matchesShortcut(event.nativeEvent, shortcut, platform)
      ) {
        event.preventDefault();
        void runAction(action);
        return true;
      }
    }
    if (event.key === "Enter") {
      event.preventDefault();
      if (!event.nativeEvent.isComposing) runSelected(mod ? 1 : 0);
      return true;
    }
    if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (actions.length) bar.setPanelOpen(!bar.panelOpen);
      return true;
    }
    return false;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    setRepeating(event.repeat);
    if (handleCommonKeys(event, mod)) return;

    const grid = top?.view.type === "grid";
    const detail = top?.view.type === "detail";

    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        if (detail) scrollDetail(SCROLL_STEP);
        else if (grid) bar.moveGrid("down");
        else if (mod) bar.jumpSection(1);
        else bar.move(1);
        return;
      case "ArrowUp":
        event.preventDefault();
        if (detail) scrollDetail(-SCROLL_STEP);
        else if (grid) bar.moveGrid("up");
        else if (mod) bar.jumpSection(-1);
        else bar.move(-1);
        return;
      case "ArrowLeft":
      case "ArrowRight":
        if (grid) {
          event.preventDefault();
          bar.moveGrid(event.key === "ArrowLeft" ? "left" : "right");
        }
        return;
      case "PageDown":
        event.preventDefault();
        if (detail) scrollDetail(SCROLL_STEP * 6);
        else bar.move(PAGE);
        return;
      case "PageUp":
        event.preventDefault();
        if (detail) scrollDetail(-SCROLL_STEP * 6);
        else bar.move(-PAGE);
        return;
      case "Tab":
        if (selection?.arguments.length && !event.shiftKey) {
          event.preventDefault();
          focusArgument(0);
        }
        return;
      case "Escape":
        event.preventDefault();
        if (top && (event.shiftKey || mod)) bar.popToRoot();
        else if (bar.query) bar.setQuery("");
        else if (top) bar.pop();
        else bar.requestHide();
        return;
      case "Backspace":
        // Backspace on an empty search goes back, like in a browser's history.
        if (top && !bar.query && !event.repeat) {
          event.preventDefault();
          bar.pop();
        }
        return;
    }

    if (event.ctrlKey && !event.metaKey && !event.altKey && !grid) {
      // Emacs-style movement, which every platform's text fields leave unbound for us.
      if (event.key === "n" || event.key === "p") {
        event.preventDefault();
        bar.move(event.key === "n" ? 1 : -1);
        return;
      }
    }

    if (mod && !event.altKey && !event.shiftKey) {
      if (event.key.toLowerCase() === "p" && dropdownRef.current) {
        // The view's dropdown, like a filter menu: arrows choose, Enter or Escape return.
        event.preventDefault();
        dropdownRef.current.focus();
        return;
      }
      const digit = Number(event.key);
      if (Number.isInteger(digit) && digit >= 1 && digit <= 9) {
        event.preventDefault();
        const row = rows.filter((r) => r.type === "item" && r.section !== "answer")[digit - 1];
        if (row?.type === "item") runIndex(row.index);
      }
    }
  };

  const onArgumentKeyDown = (index: number, event: KeyboardEvent<HTMLElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    if (handleCommonKeys(event, mod)) return;
    const count = selection?.arguments.length ?? 0;
    switch (event.key) {
      case "Tab":
        event.preventDefault();
        if (event.shiftKey) {
          if (index === 0 || !focusArgument(index - 1)) inputRef.current?.focus();
        } else if (index + 1 < count) focusArgument(index + 1);
        else inputRef.current?.focus();
        return;
      case "Escape":
        event.preventDefault();
        inputRef.current?.focus();
        return;
      case "Backspace": {
        const value = bar.argumentValues[index] ?? "";
        if (!value && event.currentTarget instanceof HTMLInputElement) {
          event.preventDefault();
          if (index === 0 || !focusArgument(index - 1)) inputRef.current?.focus();
        }
        return;
      }
    }
  };

  const view = top?.view;
  const searchBar = view && view.type !== "detail" ? view.search : null;
  const placeholder = !top
    ? `${ROOT_LABEL}…`
    : view?.type === "detail"
      ? top.title
      : (searchBar?.placeholder ?? `Search ${top.title}…`);
  const back = top ? (bar.stackTitles.at(-2) ?? "Search") : null;
  const showRootEmpty = !top && !bar.loading && bar.count === 0 && bar.response !== null;
  const activeDescendant = bar.count ? optionId(listId, bar.selected) : undefined;

  let body: React.ReactNode;
  if (!view) {
    body = showRootEmpty ? (
      <EmptyResults query={bar.query} />
    ) : (
      <ResultList
        id={listId}
        rows={rows}
        selected={bar.selected}
        platform={platform}
        showQuickKeys={modHeld}
        instant={repeating}
        appIconUrl={backend.appIconUrl}
        onSelect={bar.select}
        onRun={runIndex}
      />
    );
  } else if (view.type === "detail") {
    body = (
      <DetailPane
        ref={detailRef}
        markdown={view.markdown}
        metadata={view.metadata}
        layout="side"
        onOpenUrl={bar.openUrl}
        mediaUrl={backend.mediaUrl}
      />
    );
  } else if (bar.count === 0) {
    body = view.loading ? (
      <div className={styles.fill} />
    ) : (
      <ViewEmpty query={bar.query} empty={view.empty} />
    );
  } else if (view.type === "grid") {
    body = (
      <TileGrid
        id={listId}
        view={view}
        selected={bar.selected}
        appIconUrl={backend.appIconUrl}
        onSelect={bar.select}
        onRun={runIndex}
      />
    );
  } else {
    const list = (
      <ResultList
        id={listId}
        rows={rows}
        selected={bar.selected}
        platform={platform}
        showQuickKeys={modHeld}
        instant={repeating}
        appIconUrl={backend.appIconUrl}
        onSelect={bar.select}
        onRun={runIndex}
      />
    );
    const detail = view.showDetail ? listItems(view)[bar.selected]?.detail : null;
    body = view.showDetail ? (
      <div className={styles.split}>
        <div className={styles.splitList}>{list}</div>
        <div className={styles.splitDetail}>
          {detail ? (
            <DetailPane
              ref={detailRef}
              markdown={detail.markdown}
              metadata={detail.metadata}
              layout="below"
              onOpenUrl={bar.openUrl}
              mediaUrl={backend.mediaUrl}
            />
          ) : null}
        </div>
      </div>
    ) : (
      list
    );
  }

  return (
    <div className={styles.window} data-vibrancy={vibrancy || undefined} data-platform={platform}>
      <main className={styles.panel} data-phase={bar.phase} aria-label="Glinto">
        <SearchField
          ref={inputRef}
          value={bar.query}
          onChange={bar.setQuery}
          onKeyDown={onKeyDown}
          listId={listId}
          activeDescendant={activeDescendant}
          expanded={bar.count > 0}
          loading={bar.loading}
          placeholder={placeholder}
          label={top ? top.title : ROOT_LABEL}
          readOnly={view?.type === "detail"}
          back={back}
          onBack={bar.pop}
          arguments={selection?.arguments ?? []}
          argumentValues={bar.argumentValues}
          invalidArgument={invalidArgument}
          argumentRef={(index) => (element) => {
            argumentRefs.current[index] = element;
          }}
          onArgumentChange={(index, value) => {
            setInvalidArgument(-1);
            bar.setArgumentValue(index, value);
          }}
          onArgumentKeyDown={onArgumentKeyDown}
          dropdown={searchBar?.dropdown ?? null}
          dropdownRef={dropdownRef}
          onDropdownChange={bar.setDropdown}
          onDropdownKeyDown={(event) => {
            if (event.key === "Escape" || event.key === "Enter") {
              event.preventDefault();
              inputRef.current?.focus();
            }
          }}
        />
        <div className={styles.body} key={top?.id ?? "root"} data-depth={bar.stackTitles.length}>
          {body}
        </div>
        <Footer
          platform={platform}
          primaryAction={actions[0]}
          hasActions={actions.length > 0}
          toast={bar.toast}
          location={top ? { title: top.title, icon: top.icon } : null}
          appIconUrl={backend.appIconUrl}
          onRunPrimary={() => runSelected(0)}
          onOpenActions={() => bar.setPanelOpen(true)}
        />
        {bar.panelOpen && selection ? (
          <ActionPanel
            title={selection.title}
            actions={actions}
            platform={platform}
            onRun={(action) => void runAction(action)}
            onClose={() => bar.setPanelOpen(false)}
          />
        ) : null}
        {bar.pending ? (
          <ConfirmDialog
            confirmation={bar.pending.confirmation}
            platform={platform}
            onConfirm={bar.pending.confirm}
            onCancel={bar.pending.cancel}
          />
        ) : null}
      </main>
    </div>
  );
}
