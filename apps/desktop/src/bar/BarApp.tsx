import {
  countMessage,
  createAnnouncer,
  matchesShortcut,
  type Platform,
  parseShortcut,
} from "@spellbar/ui";
import {
  type KeyboardEvent,
  useCallback,
  useEffect,
  useEffectEvent,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { type BarPreferences, DEFAULT_BAR_PREFERENCES } from "../env";
import type { Backend } from "../ipc/backend";
import { errorMessage } from "../ipc/backend";
import type { ActionSpec, Icon, PluginQuestion, ViewId, WidgetPlacement } from "../ipc/types";
import { useWidgetRow } from "../widgets/useWidgetRow";
import { ActionPanel } from "./ActionPanel";
import styles from "./BarApp.module.css";
import { ConfirmDialog } from "./ConfirmDialog";
import { EmptyResults, ViewEmpty } from "./EmptyResults";
import { Footer } from "./Footer";
import { listItems, listRows, toRows } from "./model";
import { QuestionDialog } from "./QuestionDialog";
import { optionId, ResultList } from "./ResultList";
import { SearchField } from "./SearchField";
import { useBar } from "./useBar";
import { motionReduced, useCompact } from "./useCompact";
import { DetailPane } from "./views/DetailPane";
import { FIELD_ATTRIBUTE, FormPane, fieldControls } from "./views/FormPane";
import { TileGrid } from "./views/TileGrid";
import { WidgetCustomize } from "./WidgetCustomize";
import { WidgetRow, widgetOptionId } from "./WidgetRow";

export interface BarAppProps {
  backend: Backend;
  platform: Platform;
  /** The OS draws a translucent material behind the window. */
  vibrancy: boolean;
  /** Start visible (browser development) instead of waiting for the hotkey. */
  startShown?: boolean;
  /** The bar's preferences when the window was created; changes arrive from the backend. */
  preferences?: BarPreferences;
}

/** Results per page for Page Up / Page Down. */
const PAGE = 8;
/** Pixels an arrow key scrolls a detail view. */
const SCROLL_STEP = 48;
const ROOT_LABEL = "Search for apps and commands";
const HISTORY_ICON: Icon = { type: "glyph", name: "history" };

/** "Search Time In…" for a view or scope titled "Time In…": one ellipsis, not two. */
export function searchPlaceholder(title: string): string {
  return `Search ${title.replace(/(?:…|\.{3})$/u, "")}…`;
}

/** The launcher bar. */
export function BarApp({
  backend,
  platform,
  vibrancy,
  startShown = false,
  preferences: initialPreferences = DEFAULT_BAR_PREFERENCES,
}: BarAppProps) {
  const bar = useBar(backend, { startShown });
  const [preferences, setPreferences] = useState(initialPreferences);
  useEffect(() => backend.onBarPreferencesChanged(setPreferences), [backend]);
  /** In compact mode, ↓ on an empty search shows what is below the search field. */
  const [peek, setPeek] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const argumentRefs = useRef<(HTMLInputElement | HTMLSelectElement | null)[]>([]);
  const detailRef = useRef<HTMLDivElement>(null);
  const dropdownRef = useRef<HTMLSelectElement>(null);
  const formRef = useRef<HTMLFormElement>(null);
  /** The field each open form last had focus in, to return to after a dialog or a pop. */
  const formFocus = useRef(new Map<ViewId, string>());
  /** The form and rejection count last seen, to notice a new rejection of the same form. */
  const lastRejection = useRef<{ id: ViewId | undefined; count: number }>({
    id: undefined,
    count: 0,
  });
  const listId = useId();
  const rowId = useId();
  const [repeating, setRepeating] = useState(false);
  const [modHeld, setModHeld] = useState(false);
  const [invalidArgument, setInvalidArgument] = useState(-1);
  // A plugin's question, such as whether it may use a capability; the plugin waits for it.
  const [question, setQuestion] = useState<PluginQuestion | null>(null);
  // The widget row (BAR-5, EXT-5): the selected widget while the row has the keyboard, and
  // customize mode.
  const [rowSelected, setRowSelected] = useState<number | null>(null);
  const [customizing, setCustomizing] = useState(false);

  useEffect(() => {
    const unlistenQuestion = backend.onPluginQuestion((asked) => setQuestion(asked));
    // The main process counts open questions as dismissed when the bar hides.
    const unlistenHidden = backend.onBarHidden(() => setQuestion(null));
    return () => {
      unlistenQuestion();
      unlistenHidden();
    };
  }, [backend]);

  /** Customize mode starts from an empty root search: whatever was typed is cleared. */
  const { scope, query, leaveScope, setQuery } = bar;
  const startCustomizing = useCallback(() => {
    setRowSelected(null);
    if (scope) leaveScope(false);
    else if (query) setQuery("");
    setCustomizing(true);
  }, [scope, query, leaveScope, setQuery]);
  const customizeFromMenu = useEffectEvent(startCustomizing);
  useEffect(() => {
    const unlistenCustomize = backend.onCustomizeWidgets(() => customizeFromMenu());
    const unlistenHidden = backend.onBarHidden(() => setCustomizing(false));
    // A link or the command line that opens a search or a view ends customize mode.
    const unlistenShown = backend.onBarShown((shown) => {
      if (shown.search || shown.view) setCustomizing(false);
    });
    return () => {
      unlistenCustomize();
      unlistenHidden();
      unlistenShown();
    };
  }, [backend]);

  const answerQuestion = (choice: string | null) => {
    if (!question) return;
    setQuestion(null);
    void backend.answerPluginQuestion(question.id, choice);
  };
  const { top, selection } = bar;
  const rowShown = !top && !bar.scope && !bar.query && !customizing;
  const widgets = useWidgetRow(backend, rowShown || customizing);
  const rowActive = rowShown && widgets.row.length > 0 && rowSelected !== null;
  // Compact mode (BAR-11): only the search field until there is something to show below it.
  const quiet =
    !top &&
    !bar.query &&
    !bar.scope &&
    !customizing &&
    !bar.pending &&
    !question &&
    !bar.panelOpen &&
    !bar.toast;
  useEffect(() => {
    if (!quiet || bar.phase === "hidden") setPeek(false);
  }, [quiet, bar.phase]);
  const compact = useCompact(backend, {
    enabled: preferences.compact,
    wanted: !quiet || peek,
    native: vibrancy,
  });
  const collapsed = compact === "collapsed";
  // The row gives the keyboard back when it goes away or shrinks.
  useEffect(() => {
    if (!rowShown || !widgets.row.length) setRowSelected(null);
    else
      setRowSelected((current) =>
        current === null ? null : Math.min(current, widgets.row.length),
      );
  }, [rowShown, widgets.row.length]);

  const runWidgetAction = useCallback(
    (instance: string, row: string, action: ActionSpec) => {
      const placement = widgets.row.find((candidate) => candidate.instance === instance);
      const info = widgets.catalog.find((candidate) => candidate.id === placement?.widget);
      backend
        .widgetAction(instance, row, action.id)
        .then((outcome) => bar.applyOutcome(outcome, info?.icon ?? { type: "none" }))
        .catch((failure: unknown) => bar.fail(errorMessage(failure)));
    },
    [backend, bar, widgets.row, widgets.catalog],
  );

  const saveRow = useCallback(
    async (row: WidgetPlacement[]) => {
      await backend.setWidgetRow(row);
      setCustomizing(false);
      widgets.reload();
    },
    [backend, widgets],
  );

  /** Keys while the widget row has the keyboard; returns whether the key was the row's. */
  const onRowKey = (event: KeyboardEvent<HTMLInputElement>, mod: boolean): boolean => {
    const current = rowSelected ?? 0;
    const last = widgets.row.length; // the Edit tile
    switch (event.key) {
      case "ArrowLeft":
        setRowSelected(Math.max(0, current - 1));
        break;
      case "ArrowRight":
        setRowSelected(Math.min(last, current + 1));
        break;
      case "Tab": {
        const next = current + (event.shiftKey ? -1 : 1);
        setRowSelected(next < 0 || next > last ? null : next);
        break;
      }
      case "ArrowUp":
        // Above the widget row are earlier searches (BAR-12).
        if (bar.recallHistory(true)) setRowSelected(null);
        break;
      case "ArrowDown":
      case "Escape":
        setRowSelected(null);
        break;
      case "Enter": {
        if (event.nativeEvent.isComposing) return false;
        if (current === last) {
          startCustomizing();
          break;
        }
        const placement = widgets.row[current];
        if (!placement) break;
        const content = widgets.contents.get(placement.instance);
        const action = content?.actions[mod ? 1 : 0];
        if (action) runWidgetAction(placement.instance, "", action);
        else void backend.refreshWidget(placement.instance);
        break;
      }
      default:
        return false;
    }
    event.preventDefault();
    return true;
  };
  const actions = selection?.actions ?? [];
  const isForm = top?.view.type === "form";

  const rows = useMemo(() => {
    if (!top) return toRows(bar.response);
    return top.view.type === "list" ? listRows(top.view) : [];
  }, [top, bar.response]);

  // Screen readers hear how many results a search found once typing and loading pause; the
  // selected result itself is read through `aria-activedescendant`.
  const [resultCount] = useState(() => createAnnouncer(600));
  const listShown = !top || top.view.type === "list" || top.view.type === "grid";
  useEffect(() => {
    if (!bar.query || bar.loading || !listShown) resultCount.cancel();
    else resultCount.say(countMessage(bar.count, "result", "results"));
  }, [bar.query, bar.loading, bar.count, listShown, resultCount]);
  useEffect(() => () => resultCount.cancel(), [resultCount]);

  /**
   * Focuses where typing goes on the current screen: in a form, the field it last had focus
   * in (or its first field); elsewhere the search field, optionally selecting the query.
   */
  const focusScreen = useEffectEvent((selectQuery: boolean) => {
    // An open question keeps the keyboard, so ↵ answers it and not the view behind it, even
    // when that view opens or changes meanwhile; the screen gets it back when it closes.
    if (question) return;
    if (top?.view.type === "form") {
      const controls = fieldControls(formRef.current);
      const remembered = formFocus.current.get(top.id);
      const control =
        controls.find((element) => element.getAttribute(FIELD_ATTRIBUTE) === remembered) ??
        controls[0];
      if (control) {
        control.focus();
        return;
      }
    }
    inputRef.current?.focus();
    if (selectQuery) inputRef.current?.select();
  });

  // Typing goes where it went before a question covered the bar.
  const asked = useRef(false);
  useEffect(() => {
    if (question) asked.current = true;
    else if (asked.current) {
      asked.current = false;
      focusScreen(false);
    }
  }, [question]);

  // Focus (and select the query) every time the bar appears, unless it appears with a
  // question, which keeps the focus it took.
  // biome-ignore lint/correctness/useExhaustiveDependencies: showCount is the trigger.
  useEffect(() => {
    if (bar.phase === "shown" && !bar.pending) focusScreen(true);
  }, [bar.showCount, bar.phase]);

  // Return focus to the screen when the action panel or a question closes, and when the
  // screen changes: another view, or the same view turning from a form into a list (a
  // command that asked for its preferences first).
  // biome-ignore lint/correctness/useExhaustiveDependencies: the top view's ID and kind are triggers.
  useEffect(() => {
    if (!bar.panelOpen && !bar.pending) focusScreen(false);
  }, [bar.panelOpen, bar.pending, top?.id, top?.view.type]);

  // When a form is rejected, move to its first invalid field, whose error is then announced.
  useEffect(() => {
    const previous = lastRejection.current;
    lastRejection.current = { id: top?.id, count: bar.formRejections };
    if (previous.id !== top?.id || bar.formRejections <= previous.count) return;
    fieldControls(formRef.current)
      .find((control) => control.getAttribute("aria-invalid") === "true")
      ?.focus();
  }, [top?.id, bar.formRejections]);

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

  // A link, the command line or an item hotkey opened a command whose field still needs a
  // value: go there once the fields have rendered.
  useEffect(() => {
    if (!bar.argumentFocus) return;
    const { index } = bar.argumentFocus;
    const frame = requestAnimationFrame(() => focusArgument(index));
    return () => cancelAnimationFrame(frame);
  }, [bar.argumentFocus, focusArgument]);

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
    detailRef.current?.scrollBy({ top: delta, behavior: motionReduced() ? "auto" : "smooth" });
  };

  /** Runs the action whose own shortcut was pressed (Enter belongs to the first two). */
  const runShortcut = (event: KeyboardEvent<HTMLElement>): boolean => {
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
    return false;
  };

  /** Opens or closes the action panel on mod+K. */
  const togglePanel = (event: KeyboardEvent<HTMLElement>, mod: boolean): boolean => {
    if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (actions.length) bar.setPanelOpen(!bar.panelOpen);
      return true;
    }
    return false;
  };

  /** Opens the settings window on mod+, (the bar hides). */
  const openSettings = (event: KeyboardEvent<HTMLElement>, mod: boolean): boolean => {
    if (mod && !event.altKey && !event.shiftKey && event.key === ",") {
      event.preventDefault();
      void backend.openSettings(null);
      return true;
    }
    return false;
  };

  /** Keys shared by the search field and the argument fields. */
  const handleCommonKeys = (event: KeyboardEvent<HTMLElement>, mod: boolean): boolean => {
    // Item-specific shortcuts first (other than the primary action on Enter).
    if (runShortcut(event)) return true;
    if (openSettings(event, mod)) return true;
    if (event.key === "Enter") {
      event.preventDefault();
      // In a form, ⌘↵ submits like ↵; elsewhere it runs the second action.
      if (!event.nativeEvent.isComposing) runSelected(mod && !isForm ? 1 : 0);
      return true;
    }
    return togglePanel(event, mod);
  };

  /** Moves focus to the next or previous field of the form, wrapping around. */
  const focusNextField = (from: Element | null, backwards: boolean) => {
    const controls = fieldControls(formRef.current);
    if (!controls.length) return;
    const index = from instanceof HTMLElement ? controls.indexOf(from) : -1;
    const next =
      index === -1
        ? backwards
          ? controls.length - 1
          : 0
        : (index + (backwards ? -1 : 1) + controls.length) % controls.length;
    controls[next]?.focus();
  };

  /** Keys in a form's fields. */
  const onFormKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    if (runShortcut(event) || togglePanel(event, mod) || openSettings(event, mod)) return;
    switch (event.key) {
      case "Enter": {
        if (event.altKey || event.shiftKey || event.nativeEvent.isComposing) return;
        // ↵ in a text area starts a new line; ⌘↵ submits from any field.
        if (!mod && event.target instanceof HTMLTextAreaElement) return;
        event.preventDefault();
        runSelected(0);
        return;
      }
      case "Tab":
        event.preventDefault();
        focusNextField(event.target as Element, event.shiftKey);
        return;
      case "Escape":
        event.preventDefault();
        if (event.shiftKey || mod) bar.popToRoot();
        else bar.pop();
        return;
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    setRepeating(event.repeat);
    if (rowActive && onRowKey(event, mod)) return;
    if (handleCommonKeys(event, mod)) return;

    const grid = top?.view.type === "grid";
    const detail = top?.view.type === "detail";

    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        if (bar.history) bar.recallHistory(false);
        else if (collapsed || compact === "collapsing") setPeek(true);
        else if (detail) scrollDetail(SCROLL_STEP);
        else if (grid) bar.moveGrid("down");
        else if (mod) bar.jumpSection(1);
        else bar.move(1);
        return;
      case "ArrowUp": {
        event.preventDefault();
        const atTop = bar.selected === 0 || bar.count === 0 || collapsed;
        if (detail) scrollDetail(-SCROLL_STEP);
        else if (grid) bar.moveGrid("up");
        else if (mod) bar.jumpSection(-1);
        else if (bar.history) bar.recallHistory(true);
        else if (rowShown && widgets.row.length && atTop && !collapsed)
          // ↑ from the first result enters the widget row.
          setRowSelected(0);
        // Above the first result are earlier searches (BAR-12).
        else if (!(atTop && bar.recallHistory(true))) bar.move(-1);
        return;
      }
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
        if (isForm) {
          event.preventDefault();
          focusNextField(null, event.shiftKey);
          return;
        }
        if (selection?.arguments.length && !event.shiftKey) {
          event.preventDefault();
          focusArgument(0);
          return;
        }
        if (!top) {
          // Scopes (BAR-17): Tab enters the one the text names, or goes through them.
          event.preventDefault();
          void bar.tabScope(event.shiftKey);
        }
        return;
      case "Escape":
        event.preventDefault();
        if (top && (event.shiftKey || mod)) bar.popToRoot();
        else if (bar.query) bar.setQuery("");
        else if (top) bar.pop();
        else if (bar.scope) bar.leaveScope(false);
        else bar.requestHide();
        return;
      case "Backspace":
        // Backspace on an empty search goes back, like in a browser's history; at the root it
        // removes the scope chip.
        if (!bar.query && !event.repeat) {
          if (top) {
            event.preventDefault();
            bar.pop();
          } else if (bar.scope) {
            event.preventDefault();
            bar.leaveScope(true);
          }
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
  const searchBar = view?.type === "list" || view?.type === "grid" ? view.search : null;
  // Detail and form views have nothing to search; the field shows their title.
  const searchable = !view || searchBar !== null;
  const placeholder = !top
    ? bar.scope
      ? (bar.scope.placeholder ?? searchPlaceholder(bar.scope.title))
      : `${ROOT_LABEL}…`
    : searchable
      ? (searchBar?.placeholder ?? searchPlaceholder(top.title))
      : top.title;
  const back = top ? (bar.stackTitles.at(-2) ?? "Search") : null;
  const showRootEmpty =
    !top && !bar.loading && bar.count === 0 && bar.response !== null && !bar.response.scope;
  const activeDescendant = rowActive
    ? widgetOptionId(rowId, rowSelected ?? 0)
    : bar.count
      ? optionId(listId, bar.selected)
      : undefined;

  let body: React.ReactNode;
  if (!view) {
    body = showRootEmpty ? (
      <EmptyResults query={bar.query} scope={bar.scope?.title ?? null} />
    ) : (
      <ResultList
        id={listId}
        rows={rows}
        selected={bar.selected}
        platform={platform}
        showQuickKeys={modHeld}
        instant={repeating}
        iconUrl={backend.iconUrl}
        onSelect={bar.select}
        onRun={runIndex}
      />
    );
    if (rowShown && widgets.row.length) {
      body = (
        <>
          <WidgetRow
            id={rowId}
            row={widgets.row}
            catalog={widgets.catalog}
            contents={widgets.contents}
            selected={rowActive ? rowSelected : null}
            iconUrl={backend.iconUrl}
            onSelect={setRowSelected}
            onAction={runWidgetAction}
            onCustomize={() => startCustomizing()}
            canvasUrl={backend.canvasUrl}
            canvasCall={backend.canvasCall}
          />
          {body}
        </>
      );
    }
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
  } else if (view.type === "form") {
    const formView = top;
    body = (
      <FormPane
        ref={formRef}
        view={view}
        label={formView.title}
        values={bar.formValues}
        errors={bar.formErrors}
        onChange={bar.setFormValue}
        onKeyDown={onFormKeyDown}
        onFocusField={(id) => formFocus.current.set(formView.id, id)}
        platform={platform}
        onPickFiles={backend.pickFiles}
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
        iconUrl={backend.iconUrl}
        onSelect={bar.select}
        onRun={runIndex}
        onEndReached={bar.loadMore}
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
        iconUrl={backend.iconUrl}
        onSelect={bar.select}
        onRun={runIndex}
        onEndReached={bar.loadMore}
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

  if (customizing && !top) {
    body = (
      <WidgetCustomize
        row={widgets.row}
        catalog={widgets.catalog}
        contents={widgets.contents}
        iconUrl={backend.iconUrl}
        onSave={saveRow}
        onCopy={async (instance, surface) => {
          await backend.copyWidgetTo(instance, surface);
        }}
        onCancel={() => {
          setCustomizing(false);
          focusScreen(false);
        }}
      />
    );
  }

  return (
    <div className={styles.window} data-vibrancy={vibrancy || undefined} data-platform={platform}>
      <main
        className={styles.panel}
        data-phase={bar.phase}
        data-compact={compact === "full" ? undefined : compact}
        data-native={vibrancy || undefined}
        aria-label="Spellbar"
      >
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
          readOnly={!searchable}
          back={back}
          onBack={bar.pop}
          scope={top ? null : bar.scope}
          onLeaveScope={() => {
            bar.leaveScope(false);
            inputRef.current?.focus();
          }}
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
        <div
          className={styles.body}
          key={top?.id ?? "root"}
          data-depth={bar.stackTitles.length}
          hidden={collapsed}
        >
          {body}
        </div>
        <Footer
          hidden={collapsed}
          platform={platform}
          primaryAction={actions[0]}
          primaryShortcut={isForm ? "mod+Enter" : "Enter"}
          hasActions={actions.length > 0}
          toast={bar.toast}
          location={
            top
              ? { title: top.title, icon: top.icon }
              : bar.history
                ? {
                    title: `Search History · ${bar.history.index + 1} of ${bar.history.count}`,
                    icon: HISTORY_ICON,
                  }
                : null
          }
          iconUrl={backend.iconUrl}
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
        {question ? (
          <QuestionDialog question={question} platform={platform} onAnswer={answerQuestion} />
        ) : null}
      </main>
    </div>
  );
}
