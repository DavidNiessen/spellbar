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
import { ActionPanel } from "./ActionPanel";
import styles from "./BarApp.module.css";
import { EmptyResults } from "./EmptyResults";
import { Footer } from "./Footer";
import { toRows } from "./model";
import { optionId, ResultList } from "./ResultList";
import { SearchField } from "./SearchField";
import { useBar } from "./useBar";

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

/** The launcher bar. */
export function BarApp({ backend, platform, vibrancy, startShown = false }: BarAppProps) {
  const bar = useBar(backend, { startShown });
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const [repeating, setRepeating] = useState(false);
  const [modHeld, setModHeld] = useState(false);
  const rows = useMemo(() => toRows(bar.response), [bar.response]);
  const actions = bar.selectedResult?.item.actions ?? [];

  // Focus and select the query every time the bar appears.
  // biome-ignore lint/correctness/useExhaustiveDependencies: showCount is the trigger.
  useEffect(() => {
    if (bar.phase !== "shown") return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [bar.showCount, bar.phase]);

  // Return focus to the search field when the action panel closes.
  useEffect(() => {
    if (!bar.panelOpen) inputRef.current?.focus();
  }, [bar.panelOpen]);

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

  const runIndex = useCallback(
    (index: number, actionIndex = 0) => {
      const result = bar.results[index];
      const action = result?.item.actions[actionIndex];
      if (result && action) void bar.run(result, action);
    },
    [bar],
  );

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    setRepeating(event.repeat);

    // Item-specific shortcuts first (other than the primary action on Enter).
    if (bar.selectedResult) {
      for (const action of bar.selectedResult.item.actions) {
        const shortcut = action.shortcut ? parseShortcut(action.shortcut) : null;
        if (
          shortcut &&
          shortcut.key !== "enter" &&
          matchesShortcut(event.nativeEvent, shortcut, platform)
        ) {
          event.preventDefault();
          void bar.run(bar.selectedResult, action);
          return;
        }
      }
    }

    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        if (mod) bar.jumpSection(1);
        else bar.move(1);
        return;
      case "ArrowUp":
        event.preventDefault();
        if (mod) bar.jumpSection(-1);
        else bar.move(-1);
        return;
      case "PageDown":
        event.preventDefault();
        bar.move(PAGE);
        return;
      case "PageUp":
        event.preventDefault();
        bar.move(-PAGE);
        return;
      case "Enter":
        event.preventDefault();
        if (event.nativeEvent.isComposing) return;
        runIndex(bar.selected, mod ? 1 : 0);
        return;
      case "Escape":
        event.preventDefault();
        if (bar.query) bar.setQuery("");
        else bar.requestHide();
        return;
    }

    if (event.ctrlKey && !event.metaKey && !event.altKey) {
      // Emacs-style movement, which every platform's text fields leave unbound for us.
      if (event.key === "n" || event.key === "p") {
        event.preventDefault();
        bar.move(event.key === "n" ? 1 : -1);
        return;
      }
    }

    if (mod && !event.altKey && !event.shiftKey) {
      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        if (actions.length) bar.setPanelOpen(!bar.panelOpen);
        return;
      }
      const digit = Number(event.key);
      if (Number.isInteger(digit) && digit >= 1 && digit <= 9) {
        event.preventDefault();
        const rowIndex = rows.filter((row) => row.type === "item" && row.section.kind !== "answer")[
          digit - 1
        ];
        if (rowIndex?.type === "item") runIndex(rowIndex.index);
      }
    }
  };

  const showEmpty =
    !bar.loading && bar.query.trim() !== "" && bar.results.length === 0 && bar.response !== null;

  return (
    <div className={styles.window} data-vibrancy={vibrancy || undefined} data-platform={platform}>
      <main className={styles.panel} data-phase={bar.phase} aria-label="Glinto">
        <SearchField
          ref={inputRef}
          value={bar.query}
          onChange={bar.setQuery}
          onKeyDown={onKeyDown}
          listId={listId}
          activeDescendant={bar.results.length ? optionId(listId, bar.selected) : undefined}
          expanded={bar.results.length > 0}
          loading={bar.loading}
        />
        {showEmpty ? (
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
        )}
        <Footer
          platform={platform}
          primaryAction={actions[0]}
          hasActions={actions.length > 0}
          toast={bar.toast}
          onRunPrimary={() => runIndex(bar.selected)}
          onOpenActions={() => bar.setPanelOpen(true)}
        />
        {bar.panelOpen && bar.selectedResult ? (
          <ActionPanel
            title={bar.selectedResult.item.title}
            actions={actions}
            platform={platform}
            onRun={(action) => {
              if (bar.selectedResult) void bar.run(bar.selectedResult, action);
            }}
            onClose={() => bar.setPanelOpen(false)}
          />
        ) : null}
      </main>
    </div>
  );
}
