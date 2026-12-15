import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { type Backend, errorMessage } from "../ipc/backend";
import type {
  ActionOutcome,
  ActionSpec,
  ArgumentSpec,
  BarShown,
  Confirmation,
  FormValue,
  FormValues,
  Icon,
  PendingConfirmation as LinkConfirmation,
  ScopeInfo,
  SearchResponse,
  ToastMessage,
  View,
  ViewHandle,
  ViewId,
  ViewsClosed,
} from "../ipc/types";
import {
  bestIndex,
  COPY_DEEP_LINK,
  fieldErrors,
  flatResults,
  formValues,
  gridItems,
  gridMove,
  indexOfId,
  type LatePlacement,
  listItems,
  missingRequired,
  placeLate,
  type Result,
  responseSizes,
  SETTLE_MS,
  sectionJump,
} from "./model";

/** Show the loading indicator only for requests slower than this. */
const LOADING_DELAY_MS = 150;
/** Duration of the hide animation before the window is hidden. */
export const HIDE_ANIMATION_MS = 90;
/** How long a success toast stays. Failures stay until the next input. */
const SUCCESS_TOAST_MS = 3_000;
/**
 * Selections reach a view at most this often while the user moves through rows; the latest
 * one always arrives.
 */
export const SELECTION_REPORT_MS = 100;
/** A paginated view loads its next page once the selection is this close to its end. */
const LOAD_MORE_ROWS = 5;

/** Visibility phase of the bar, driving the show and hide animations. */
export type Phase = "hidden" | "shown" | "hiding";

export interface Toast {
  style: "failure" | "success";
  message: string;
}

/** What the user did in a form view; kept on the stack, so it survives re-renders and pushes. */
export interface FormState {
  /**
   * Values the user changed, by field ID. The other fields show their default, also when the
   * view is rendered again with new defaults.
   */
  edited: Record<string, FormValue>;
  /** Messages under fields, by field ID, from the last submission. */
  errors: Record<string, string>;
  /** Counts rejected submissions, so the bar can move focus to the first invalid field. */
  rejections: number;
}

const EMPTY_FORM: FormState = { edited: {}, errors: {}, rejections: 0 };

/** A view on the navigation stack, with its own search text, selection and form input. */
export interface ViewEntry {
  id: ViewId;
  title: string;
  /** Icon of the command that opened it, for the footer. */
  icon: Icon;
  view: View;
  query: string;
  selected: number;
  form: FormState;
}

/** What is selected on the current screen and can run actions. */
export interface Selection {
  /** Row ID in a view, item ID at the root; `""` for a detail or form view. */
  id: string;
  title: string;
  actions: ActionSpec[];
  /** Inline arguments to fill before running (root commands only, not as fallbacks). */
  arguments: ArgumentSpec[];
  /** A fallback runs with the query as its only argument. */
  fallback: boolean;
}

/** A question the user has to answer before an action runs. */
export interface PendingConfirmation {
  confirmation: Confirmation;
  confirm(): void;
  cancel(): void;
}

export interface BarModel {
  phase: Phase;
  /** The search text of the current screen. */
  query: string;
  setQuery(query: string): void;
  /** Root search. */
  response: SearchResponse | null;
  results: Result[];
  /** The view on top of the navigation stack, if any. */
  top: ViewEntry | undefined;
  /** Titles of the stack, root first, for the breadcrumb. */
  stackTitles: string[];
  /** Number of selectable entries on the current screen. */
  count: number;
  selected: number;
  selection: Selection | undefined;
  /** Actions of the entry at `index` on the current screen. */
  actionsAt(index: number): ActionSpec[];
  select(index: number): void;
  move(delta: number): void;
  moveGrid(direction: "left" | "right" | "up" | "down"): void;
  jumpSection(direction: 1 | -1): void;
  loading: boolean;
  toast: Toast | null;
  panelOpen: boolean;
  setPanelOpen(open: boolean): void;
  /** Values of the selected command's arguments. */
  argumentValues: string[];
  setArgumentValue(index: number, value: string): void;
  /** Index of the first required argument without a value, or -1. */
  missingArgument: number;
  /**
   * An argument field to focus because a link or the command line opened the bar with its
   * command and the field still needs a value. A new object for every request.
   */
  argumentFocus: { index: number } | null;
  /**
   * Runs an action of the selection; resolves to the argument to focus if one is missing.
   * `confirmed` runs it as if the user already agreed to the question it asks.
   */
  run(
    action: ActionSpec,
    index?: number,
    options?: { confirmed?: boolean },
  ): Promise<number | null>;
  pending: PendingConfirmation | null;
  /** Leaves the current view. */
  pop(): void;
  popToRoot(): void;
  setDropdown(value: string): void;
  /**
   * Loads the next page of the list or grid on top if it has one and none is on its way;
   * `undefined` while there is nothing more to load.
   */
  loadMore: (() => void) | undefined;
  /** The values of the form on top, by field ID; empty for other screens. */
  formValues: FormValues;
  /** Messages under the fields of the form on top, by field ID. */
  formErrors: Readonly<Record<string, string>>;
  /** Counts rejected submissions of the form on top. */
  formRejections: number;
  /** Changes a field of the form on top and clears its error. */
  setFormValue(id: string, value: FormValue): void;
  openUrl(url: string): void;
  /** The scope root search is narrowed to (BAR-17), shown as a chip; `null` for all. */
  scope: ScopeInfo | null;
  /**
   * Leaves the scope. With `keepKeyword` the search text becomes its keyword, as if the space
   * after it was deleted; otherwise root search starts over.
   */
  leaveScope(keepKeyword: boolean): void;
  /**
   * Tab at root search: enters the scope the text names (`fil` → Files), or with nothing
   * typed goes to the next scope (`backwards`: the previous one). Any other text is asked of
   * the on-device model (Quick AI), whose answer opens as a view. Resolves to whether a scope
   * or the answer opened.
   */
  tabScope(backwards: boolean): Promise<boolean>;
  requestHide(): void;
  /**
   * Applies what an action outside the result list led to, such as a widget's: opens a pushed
   * view with `icon`, shows a toast, or ends the session when the window hid.
   */
  applyOutcome(outcome: ActionOutcome, icon: Icon): void;
  /** Shows a failure toast. */
  fail(message: string): void;
  /** Increases every time the bar is shown, so views can refocus and reset. */
  showCount: number;
  /**
   * Search history (BAR-12): while ↑ and ↓ go through earlier searches, the place of the one
   * shown (0 the newest) and how many there are; `null` otherwise.
   */
  history: { index: number; count: number } | null;
  /**
   * Shows an earlier search (`older`) or a later one at root search, starting with the newest
   * from an empty search; going later than the newest returns to the empty search. Returns
   * whether there was one to go to.
   */
  recallHistory(older: boolean): boolean;
}

/** The item ID of a detail or form view's actions, which belong to no row. */
const VIEW_SELECTION_ID = "";

/** The command Tab runs on a query no scope matches: Quick AI (AI-2). */
export const QUICK_AI_ITEM = "ai:ask";
const QUICK_AI_ICON: Icon = { type: "glyph", name: "sparkles" };

/** Calls `then` once the frame after the next one starts: the next one has been painted. */
function afterPaint(then: () => void) {
  requestAnimationFrame(() => requestAnimationFrame(then));
}

/** All state and behaviour of the bar, independent of rendering. */
export function useBar(backend: Backend, { startShown }: { startShown: boolean }): BarModel {
  const [phase, setPhase] = useState<Phase>(startShown ? "shown" : "hidden");
  const [rootQuery, setRootQuery] = useState("");
  const [scope, setScopeState] = useState<ScopeInfo | null>(null);
  /** The scope, for searches started before the state updates. */
  const scopeRef = useRef<ScopeInfo | null>(null);
  const setScope = useCallback((next: ScopeInfo | null) => {
    scopeRef.current = next;
    setScopeState(next);
  }, []);
  const [response, setResponse] = useState<SearchResponse | null>(null);
  const [rootSelected, setRootSelected] = useState(0);
  const [stack, setStack] = useState<ViewEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [toast, setToast] = useState<Toast | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [showCount, setShowCount] = useState(0);
  const [pending, setPending] = useState<PendingConfirmation | null>(null);
  const [argumentState, setArgumentState] = useState<{ itemId: string; values: string[] } | null>(
    null,
  );
  /** A question a link asks before its command runs; answered with the selection's ↵ action. */
  const [linkQuestion, setLinkQuestion] = useState<LinkConfirmation | null>(null);
  const [argumentFocus, setArgumentFocus] = useState<{ index: number } | null>(null);
  /** Argument values a link brought, applied instead of the remembered ones. */
  const presetArguments = useRef<{ itemId: string; values: string[] } | null>(null);
  const sequence = useRef(0);
  /** A form submission is on its way; a second one would, for example, create twice. */
  const submitting = useRef(false);
  /** Root search shows results the main process presented, until the user types. */
  const presentedResults = useRef(false);
  const loadingTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /**
   * The root selection follows the best result until the user moves it; then it stays on
   * the item they chose while later batches of the same query arrive (stable layout).
   */
  const rootAutomatic = useRef(true);
  /** When the query on screen first showed results, which starts its settle window. */
  const rootShownAt = useRef(0);
  /** Earlier searches, newest first, read when the bar shows (BAR-12). */
  const historyEntries = useRef<string[]>([]);
  const [historyIndex, setHistoryIndex] = useState<number | null>(null);

  const top = stack.at(-1);
  const results = useMemo(() => flatResults(response), [response]);
  const query = top ? top.query : rootQuery;

  /** Starts a request whose answer is only applied if no newer one started meanwhile. */
  const track = useCallback(<T>(request: () => Promise<T>, apply: (value: T) => void) => {
    const seq = ++sequence.current;
    if (loadingTimer.current) clearTimeout(loadingTimer.current);
    loadingTimer.current = setTimeout(() => {
      if (seq === sequence.current) setLoading(true);
    }, LOADING_DELAY_MS);
    request()
      .then((value) => {
        if (seq === sequence.current) apply(value);
      })
      .catch((error: unknown) => {
        if (seq === sequence.current) setToast({ style: "failure", message: errorMessage(error) });
      })
      .finally(() => {
        if (seq !== sequence.current) return;
        if (loadingTimer.current) clearTimeout(loadingTimer.current);
        setLoading(false);
      });
  }, []);

  useEffect(
    () => () => {
      if (loadingTimer.current) clearTimeout(loadingTimer.current);
    },
    [],
  );

  // Success toasts fade on their own.
  useEffect(() => {
    if (toast?.style !== "success") return;
    const timer = setTimeout(() => setToast(null), SUCCESS_TOAST_MS);
    return () => clearTimeout(timer);
  }, [toast]);

  const searchRoot = useCallback(
    (text: string) => {
      presentedResults.current = false;
      const within = scopeRef.current?.id ?? null;
      track(
        () =>
          within !== null || text.trim() ? backend.search(text, within) : backend.emptyState(),
        (next) => {
          setResponse(next);
          setRootSelected(bestIndex(flatResults(next)));
          rootAutomatic.current = true;
          rootShownAt.current = performance.now();
        },
      );
    },
    [backend, track],
  );

  /** Root search with the scope chip removed or replaced first. */
  const resetRoot = useCallback(
    (text: string, next: ScopeInfo | null = null) => {
      setScope(next);
      setRootQuery(text);
      searchRoot(text);
    },
    [searchRoot, setScope],
  );

  /** Replaces the top view's rendering, choosing the selection like the view asks. */
  const replaceTop = useCallback((id: ViewId, view: View, keepSelection: boolean) => {
    setStack((current) => {
      const entry = current.at(-1);
      if (!entry || entry.id !== id) return current;
      const ids = viewIds(view);
      let selected: number;
      const requested = selectedId(view);
      if (requested != null) selected = indexOfId(ids, requested);
      else if (keepSelection) {
        const previous = viewIds(entry.view)[entry.selected];
        selected = previous === undefined ? 0 : indexOfId(ids, previous);
      } else selected = 0;
      return [...current.slice(0, -1), { ...entry, view, selected }];
    });
  }, []);

  const setQuery = useCallback(
    (next: string) => {
      setHistoryIndex(null);
      setToast(null);
      setPanelOpen(false);
      presentedResults.current = false;
      setLinkQuestion(null);
      if (top) {
        const id = top.id;
        setStack((current) =>
          current.map((entry) => (entry.id === id ? { ...entry, query: next } : entry)),
        );
        track(
          () => backend.viewSearch(id, next),
          (view) => replaceTop(id, view, false),
        );
      } else {
        setRootQuery(next);
        searchRoot(next);
      }
    },
    [backend, replaceTop, searchRoot, top, track],
  );

  // The first render of root search.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per backend.
  useEffect(() => {
    searchRoot(rootQuery);
  }, [backend]);

  const popToRoot = useCallback(() => {
    setStack((current) => {
      if (current.length) void backend.closeAllViews();
      return [];
    });
    setPanelOpen(false);
    setPending(null);
    setLinkQuestion(null);
    // Root results may be stale after what happened in the views.
    searchRoot(rootQuery);
  }, [backend, rootQuery, searchRoot]);

  /** What root search shows, for answers that arrive after a render. */
  const rootShown = useRef({ response, selected: rootSelected });
  rootShown.current = { response, selected: rootSelected };

  /**
   * Searches root again in place: results may have changed while a view was open (an alias
   * set in a form), or on their own when a later batch for the query arrives (`late`). The
   * answer is placed against what is on screen when it arrives (see `placeLate`).
   */
  const refreshRoot = useCallback(
    (late: boolean) => {
      if (presentedResults.current) return;
      const started = sequence.current;
      const text = rootQuery;
      const within = scopeRef.current?.id ?? null;
      (within !== null || text.trim() ? backend.search(text, within) : backend.emptyState())
        .then((next) => {
          // A search the user started meanwhile wins.
          if (sequence.current !== started) return;
          const settled = performance.now() - rootShownAt.current >= SETTLE_MS;
          let placement: LatePlacement = "settling";
          if (late && rootAutomatic.current) placement = "automatic";
          else if (late && settled) placement = "settled";
          const shown = rootShown.current;
          const placed = placeLate(shown.response, shown.selected, next, placement);
          setResponse(placed.response);
          setRootSelected(placed.selected);
        })
        .catch(() => {});
    },
    [backend, rootQuery],
  );

  const pop = useCallback(() => {
    setPanelOpen(false);
    setPending(null);
    setToast(null);
    if (stack.length === 1) {
      // Back from what the selected result opened: it stays selected as results change.
      rootAutomatic.current = false;
      refreshRoot(false);
    }
    setStack((current) => {
      const leaving = current.at(-1);
      if (leaving) void backend.closeView(leaving.id);
      return current.slice(0, -1);
    });
  }, [backend, refreshRoot, stack.length]);

  /** After the main process hid the window: the next session starts at the root, empty. */
  const finishSession = useCallback(() => {
    setPhase("hidden");
    setPanelOpen(false);
    setPending(null);
    setLinkQuestion(null);
    setStack((current) => {
      if (current.length) void backend.closeAllViews();
      return [];
    });
    setHistoryIndex(null);
    resetRoot("");
  }, [backend, resetRoot]);

  const onShown = useEffectEvent(({ view: presented, search, reset }: BarShown) => {
    setLinkQuestion(null);
    setHistoryIndex(null);
    if (search) {
      // A link, the command line or an item hotkey opened the bar at root search; it
      // replaces whatever was showing.
      if (stack.length) void backend.closeAllViews();
      setStack([]);
      setScope(null);
      setRootQuery(search.query);
      const { item } = search;
      const first = item?.results.sections[0]?.items[0]?.item;
      if (item && first) {
        // One item to fill in or confirm: shown alone, selected, until the user types. Drop
        // answers of searches still on their way.
        sequence.current++;
        setLoading(false);
        setResponse(item.results);
        setRootSelected(0);
        rootAutomatic.current = true;
        presentedResults.current = true;
        const preset = { itemId: first.id, values: item.arguments };
        presetArguments.current = preset;
        setArgumentState(preset);
        setLinkQuestion(item.confirmation);
        if (item.focus !== null) setArgumentFocus({ index: item.focus });
      } else {
        searchRoot(search.query);
      }
    } else if (presented) {
      // The main process opened a view for the bar; it replaces whatever was showing, and
      // leaving it returns to an empty root search. The same view can be reported twice
      // when the bar was shown while the page loaded.
      const { id } = presented.view;
      if (top?.id !== id) {
        for (const entry of stack) if (entry.id !== id) void backend.closeView(entry.id);
        setStack([openedEntry(presented.view, presented.icon)]);
        resetRoot("");
      }
    } else if (reset) {
      // Hidden longer than the pop-to-root delay: start over.
      if (stack.length) void backend.closeAllViews();
      setStack([]);
      resetRoot("");
    } else if (!top && !rootQuery.trim()) {
      // Refresh the empty state so recents are current.
      searchRoot("");
    }
    setToast(null);
    setPanelOpen(false);
    setPending(null);
    setPhase("shown");
    setShowCount((count) => count + 1);
  });

  /** Latest refresh per view, so an older answer never replaces a newer one. */
  const viewRefreshes = useRef(new Map<ViewId, number>());

  /**
   * Views that reported a change before the bar received them: a view that finishes its work
   * right after opening can report it before the action that opened it has answered.
   */
  const earlyChanges = useRef(new Set<ViewId>());

  /** A view changed on its own (a running script printed): fetch it again, wherever it is. */
  const onViewChanged = useEffectEvent((id: ViewId) => {
    const entry = stack.find((candidate) => candidate.id === id);
    if (!entry) {
      const early = earlyChanges.current;
      early.add(id);
      // Views that closed before they arrived never arrive; keep only the latest few.
      for (const old of early) {
        if (early.size <= MAX_EARLY_CHANGES) break;
        early.delete(old);
      }
      return;
    }
    const { query: entryQuery } = entry;
    const refresh = (viewRefreshes.current.get(id) ?? 0) + 1;
    viewRefreshes.current.set(id, refresh);
    backend
      .viewSearch(id, entryQuery)
      .then((view) => {
        if (viewRefreshes.current.get(id) !== refresh) return;
        setStack((current) =>
          current.map((candidate) => {
            if (candidate.id !== id || candidate.query !== entryQuery) return candidate;
            const previous = viewIds(candidate.view)[candidate.selected];
            const selected = previous === undefined ? 0 : indexOfId(viewIds(view), previous);
            return { ...candidate, view, selected };
          }),
        );
      })
      // The view may have closed meanwhile; there is nothing to update then.
      .catch(() => {});
  });

  /** A view shows a toast after its action returned: show it while the view is on the stack. */
  const onViewToast = useEffectEvent((id: ViewId, next: ToastMessage | null) => {
    if (!stack.some((entry) => entry.id === id)) return;
    setToast(next ? { style: next.style, message: next.message } : null);
  });

  /**
   * A plugin was reloaded during development and some of its views cannot be shown again:
   * go back to the view below the first of them (root search if none) and say so.
   */
  const onViewsClosed = useEffectEvent(({ views, style, message }: ViewsClosed) => {
    const first = stack.findIndex((entry) => views.includes(entry.id));
    if (first < 0) return;
    for (const entry of stack.slice(first)) void backend.closeView(entry.id);
    setStack(stack.slice(0, first));
    if (first === 0) searchRoot(rootQuery);
    setToast({ style, message });
  });

  /**
   * Root search results changed on their own (inline scripts, favorites, aliases): search
   * again in place.
   */
  const onResultsChanged = useEffectEvent(() => {
    if (phase !== "shown" || stack.length) return;
    refreshRoot(true);
  });

  // Fetch again the views that changed before they arrived.
  useEffect(() => {
    const early = earlyChanges.current;
    if (early.size === 0) return;
    for (const entry of stack) {
      if (early.delete(entry.id)) onViewChanged(entry.id);
    }
  }, [stack]);

  // Subscribe once per backend: re-subscribing while typing could miss an event.
  useEffect(() => {
    const unlistenShown = backend.onBarShown((shown) => {
      onShown(shown);
      afterPaint(() => backend.perfMark("barShown"));
    });
    // The bar starts hidden, where no frames are painted: ready is when the page has
    // rendered its first state.
    setTimeout(() => backend.perfMark("ready"), 0);
    const unlistenHidden = backend.onBarHidden(() => {
      setPhase("hidden");
      setPanelOpen(false);
      setPending(null);
      setLinkQuestion(null);
    });
    const unlistenView = backend.onViewChanged((id) => onViewChanged(id));
    const unlistenToast = backend.onViewToast((id, next) => onViewToast(id, next));
    const unlistenClosed = backend.onViewsClosed((closed) => onViewsClosed(closed));
    const unlistenResults = backend.onResultsChanged(() => onResultsChanged());
    return () => {
      unlistenShown();
      unlistenHidden();
      unlistenView();
      unlistenToast();
      unlistenClosed();
      unlistenResults();
    };
  }, [backend]);

  // What can be selected on the current screen.
  const ids = useMemo(
    () => (top ? viewIds(top.view) : results.map(({ result }) => result.item.id)),
    [top, results],
  );
  const count = ids.length;
  const selected = top ? top.selected : rootSelected;

  const selection = useMemo((): Selection | undefined => {
    if (!top) {
      const current = results[rootSelected];
      if (!current) return undefined;
      const { item } = current.result;
      const fallback = current.section === "fallback";
      return {
        id: item.id,
        title: item.title,
        actions: item.actions,
        arguments: fallback ? [] : item.arguments,
        fallback,
      };
    }
    const { view } = top;
    const base = { arguments: [], fallback: false };
    if (view.type === "detail" || view.type === "form") {
      return { ...base, id: VIEW_SELECTION_ID, title: top.title, actions: view.actions };
    }
    const item =
      view.type === "list" ? listItems(view)[top.selected] : gridItems(view)[top.selected];
    return item ? { ...base, id: item.id, title: item.title, actions: item.actions } : undefined;
  }, [top, results, rootSelected]);

  // Prefill the arguments of a newly selected command with the values it last ran with.
  const argumentItem = selection?.arguments.length ? selection.id : null;
  useEffect(() => {
    if (!argumentItem) return;
    const preset = presetArguments.current;
    presetArguments.current = null;
    if (preset?.itemId === argumentItem) {
      // A link brought the values; they win over the remembered ones.
      setArgumentState(preset);
      return;
    }
    let active = true;
    setArgumentState({ itemId: argumentItem, values: [] });
    backend
      .rememberedArguments(argumentItem)
      .then((values) => {
        if (!active) return;
        setArgumentState((current) =>
          // Keep what the user typed while the values loaded.
          current?.itemId === argumentItem && current.values.every((value) => !value)
            ? { itemId: argumentItem, values }
            : current,
        );
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [argumentItem, backend]);

  const argumentValues = useMemo(() => {
    const specs = selection?.arguments ?? [];
    const values =
      argumentState && argumentState.itemId === selection?.id ? argumentState.values : [];
    return specs.map((_, index) => values[index] ?? "");
  }, [argumentState, selection]);

  const setArgumentValue = useCallback(
    (index: number, value: string) => {
      if (!selection) return;
      const itemId = selection.id;
      setToast(null);
      setArgumentState((current) => {
        const values = current?.itemId === itemId ? [...current.values] : [];
        values[index] = value;
        return { itemId, values };
      });
    },
    [selection],
  );

  const missingArgument = useMemo(
    () =>
      (selection?.arguments ?? []).findIndex(
        (spec, index) => spec.required && !argumentValues[index]?.trim(),
      ),
    [selection, argumentValues],
  );

  const setSelected = useCallback(
    (update: (current: number) => number) => {
      if (top) {
        const id = top.id;
        setStack((current) =>
          current.map((entry) =>
            entry.id === id ? { ...entry, selected: update(entry.selected) } : entry,
          ),
        );
      } else {
        // The user chose: later batches of results leave the selection on this item.
        rootAutomatic.current = false;
        setRootSelected(update);
      }
    },
    [top],
  );

  const select = useCallback(
    (index: number) => {
      if (count === 0) return;
      setSelected(() => Math.max(0, Math.min(count - 1, index)));
    },
    [count, setSelected],
  );

  const move = useCallback(
    (delta: number) => {
      if (count === 0) return;
      setSelected((current) => {
        const next = current + delta;
        // Wrap around only on single steps; paging stops at the ends.
        if (Math.abs(delta) === 1) return (next + count) % count;
        return Math.max(0, Math.min(count - 1, next));
      });
    },
    [count, setSelected],
  );

  const moveGrid = useCallback(
    (direction: "left" | "right" | "up" | "down") => {
      if (top?.view.type !== "grid") return;
      const { view } = top;
      const sizes = view.sections.map((section) => section.items.length);
      setSelected((current) => gridMove(sizes, view.columns, current, direction));
    },
    [top, setSelected],
  );

  const jumpSection = useCallback(
    (direction: 1 | -1) => {
      let sizes: number[];
      if (!top) sizes = responseSizes(response);
      else if (top.view.type === "list" || top.view.type === "grid")
        sizes = top.view.sections.map((section) => section.items.length);
      else return;
      setSelected((current) => sectionJump(sizes, current, direction));
    },
    [top, response, setSelected],
  );

  /** Shows errors under the fields of a form; focus moves to the first of them. */
  const rejectForm = useCallback((id: ViewId, errors: Record<string, string>) => {
    setStack((current) =>
      current.map((entry) =>
        entry.id === id
          ? { ...entry, form: { ...entry.form, errors, rejections: entry.form.rejections + 1 } }
          : entry,
      ),
    );
  }, []);

  /** Applies what an action led to. */
  const apply = useCallback(
    (outcome: ActionOutcome, from: ViewEntry | null, icon: Icon) => {
      switch (outcome.type) {
        case "close":
        case "hud":
        case "copyText":
        case "pasteText":
          // The main process hid the window.
          finishSession();
          return;
        case "keepOpen":
          return;
        case "push":
          setStack((current) => [...current, openedEntry(outcome.view, icon)]);
          return;
        case "pop":
          pop();
          return;
        case "update":
          if (from !== null) replaceTop(from.id, outcome.view, true);
          return;
        case "toast":
          setToast({ style: outcome.style, message: outcome.message });
          return;
        case "setQuery":
          setQuery(outcome.query);
          return;
        case "confirm":
          // Handled by the caller, which knows how to run the action again.
          return;
        case "invalid": {
          const { errors } = outcome;
          const form = from?.view.type === "form" ? from : null;
          if (form) rejectForm(form.id, fieldErrors(errors.fields));
          // A form shows field errors in place; elsewhere they need a toast to be seen.
          const message =
            errors.message ?? (form ? null : (errors.fields[0]?.message ?? "Invalid input"));
          if (message) setToast({ style: "failure", message });
          return;
        }
      }
    },
    [finishSession, pop, rejectForm, replaceTop, setQuery],
  );

  const run = useCallback(
    async (
      action: ActionSpec,
      index: number = selected,
      options: { confirmed?: boolean } = {},
    ): Promise<number | null> => {
      setPanelOpen(false);
      const entry = top;
      const rowless = entry?.view.type === "detail" || entry?.view.type === "form";
      const itemId = rowless ? VIEW_SELECTION_ID : ids[index];
      if (itemId === undefined) return null;
      let values: string[] = [];
      let form: FormValues | null = null;
      if (entry?.view.type === "form") {
        if (submitting.current) return null;
        form = formValues(entry.view, entry.form.edited);
        // The first action submits: check the required fields before asking the backend.
        if (action.id === entry.view.actions[0]?.id) {
          const missing = missingRequired(entry.view, form);
          if (Object.keys(missing).length) {
            rejectForm(entry.id, missing);
            return null;
          }
        }
      }
      let icon: Icon = entry?.icon ?? { type: "none" };
      if (entry?.view.type === "list") {
        const row = listItems(entry.view)[index];
        if (row && row.icon.type !== "none") icon = row.icon;
      }
      if (!entry) {
        const current = results[index];
        if (!current) return null;
        icon = current.result.item.icon;
        const specs = current.result.item.arguments;
        if (current.section === "fallback") values = [rootQuery.trim()];
        else if (specs.length) {
          if (index !== selected) {
            // A click on a command that takes input selects it so its fields can be filled.
            select(index);
            return Math.max(
              0,
              specs.findIndex((spec) => spec.required),
            );
          }
          // A link can be copied before every field is filled.
          if (missingArgument !== -1 && action.id !== COPY_DEEP_LINK) return missingArgument;
          values = argumentValues;
        }
      }

      const execute = async (confirmed: boolean) => {
        const outcome = entry
          ? await backend.viewAction({
              viewId: entry.id,
              query: entry.query,
              itemId,
              actionId: action.id,
              confirmed,
              form,
            })
          : await backend.runAction({
              query: rootQuery,
              itemId,
              actionId: action.id,
              arguments: values,
              confirmed,
            });
        if (outcome.type === "confirm") {
          if (confirmed) {
            setToast({ style: "failure", message: "The action asked for confirmation again" });
            return;
          }
          setPending({
            confirmation: outcome.confirmation,
            confirm: () => {
              setPending(null);
              execute(true).catch((error: unknown) =>
                setToast({ style: "failure", message: errorMessage(error) }),
              );
            },
            cancel: () => setPending(null),
          });
          return;
        }
        apply(outcome, entry ?? null, icon);
      };

      if (form) submitting.current = true;
      try {
        await execute(options.confirmed ?? false);
      } catch (error) {
        setToast({ style: "failure", message: errorMessage(error) });
      } finally {
        if (form) submitting.current = false;
      }
      return null;
    },
    [
      apply,
      argumentValues,
      backend,
      ids,
      missingArgument,
      rejectForm,
      results,
      rootQuery,
      select,
      selected,
      top,
    ],
  );

  /** The question a link asks, answered by running the selected item's primary action. */
  const linkPending = useMemo((): PendingConfirmation | null => {
    const action = selection?.actions[0];
    if (!linkQuestion || top || !action) return null;
    const { confirmation, fromAction } = linkQuestion;
    return {
      confirmation,
      confirm: () => {
        setLinkQuestion(null);
        void run(action, selected, { confirmed: fromAction });
      },
      cancel: () => setLinkQuestion(null),
    };
  }, [linkQuestion, top, selection, run, selected]);

  const actionsAt = useCallback(
    (index: number): ActionSpec[] => {
      if (!top) return results[index]?.result.item.actions ?? [];
      const { view } = top;
      if (view.type === "list") return listItems(view)[index]?.actions ?? [];
      if (view.type === "grid") return gridItems(view)[index]?.actions ?? [];
      // Detail and form views: the view's own actions.
      return view.actions;
    },
    [top, results],
  );

  const setDropdown = useCallback(
    (value: string) => {
      if (!top) return;
      const id = top.id;
      track(
        () => backend.viewDropdown(id, value),
        (view) => replaceTop(id, view, false),
      );
    },
    [backend, replaceTop, top, track],
  );

  /** The view and size a page was last loaded for, so a page that adds nothing stops the loading. */
  const lastPage = useRef<{ id: ViewId; query: string; count: number } | null>(null);
  const pageLoading = useRef<ViewId | null>(null);
  const topPaged =
    top && (top.view.type === "list" || top.view.type === "grid") && top.view.pagination?.hasMore
      ? top
      : null;
  const pagedCount = topPaged ? viewIds(topPaged.view).length : 0;
  const exhausted =
    topPaged !== null &&
    lastPage.current?.id === topPaged.id &&
    lastPage.current.query === topPaged.query &&
    lastPage.current.count >= pagedCount;
  const loadMore = useMemo(() => {
    if (!topPaged || exhausted) return undefined;
    const { id, query: pageQuery } = topPaged;
    return () => {
      if (pageLoading.current === id) return;
      pageLoading.current = id;
      lastPage.current = { id, query: pageQuery, count: pagedCount };
      track(
        () =>
          backend.viewLoadMore(id).finally(() => {
            if (pageLoading.current === id) pageLoading.current = null;
          }),
        (view) => replaceTop(id, view, true),
      );
    };
  }, [backend, exhausted, pagedCount, replaceTop, topPaged, track]);

  // Moving the selection near the end of a paginated view loads the next page.
  useEffect(() => {
    if (loadMore && selected >= count - LOAD_MORE_ROWS) loadMore();
  }, [loadMore, selected, count]);

  // Report the selected row of the view on top (BAR → plugin `onSelectionChange`), at most
  // every SELECTION_REPORT_MS; the main process drops repeats.
  const reportView = top && (top.view.type === "list" || top.view.type === "grid") ? top.id : null;
  const reportItem = reportView !== null && top ? (viewIds(top.view)[top.selected] ?? null) : null;
  const latestReport = useRef<{ id: ViewId; itemId: string | null } | null>(null);
  const reportTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    if (reportView === null) return;
    latestReport.current = { id: reportView, itemId: reportItem };
    if (reportTimer.current) return;
    reportTimer.current = setTimeout(() => {
      reportTimer.current = null;
      const latest = latestReport.current;
      if (latest) backend.viewSelect(latest.id, latest.itemId).catch(() => {});
    }, SELECTION_REPORT_MS);
  }, [backend, reportView, reportItem]);
  useEffect(
    () => () => {
      if (reportTimer.current) clearTimeout(reportTimer.current);
    },
    [],
  );

  const currentForm = top?.view.type === "form" ? top.view : null;
  const currentEdits = top?.form.edited;
  const values = useMemo(
    () => (currentForm ? formValues(currentForm, currentEdits ?? {}) : {}),
    [currentForm, currentEdits],
  );

  const setFormValue = useCallback(
    (id: string, value: FormValue) => {
      if (!top) return;
      const viewId = top.id;
      setToast(null);
      setStack((current) =>
        current.map((entry) => {
          if (entry.id !== viewId) return entry;
          const { [id]: _cleared, ...errors } = entry.form.errors;
          return {
            ...entry,
            form: { ...entry.form, edited: { ...entry.form.edited, [id]: value }, errors },
          };
        }),
      );
    },
    [top],
  );

  const openUrl = useCallback(
    (url: string) => {
      backend
        .openUrl(url)
        .then(finishSession)
        .catch((error: unknown) => setToast({ style: "failure", message: errorMessage(error) }));
    },
    [backend, finishSession],
  );

  const requestHide = useCallback(() => {
    setPhase("hiding");
    setTimeout(() => {
      backend.hideBar();
    }, HIDE_ANIMATION_MS);
  }, [backend]);

  const stackTitles = useMemo(() => stack.map((entry) => entry.title), [stack]);

  /**
   * Enters a scope (BAR-17): a chip for scopes that narrow root search, or the command's view
   * for scopes that search a view (clipboard history), with `rest` as the search text.
   */
  const enterScope = useCallback(
    (next: ScopeInfo, rest: string) => {
      setToast(null);
      setPanelOpen(false);
      if (next.command === null) {
        resetRoot(rest, next);
        return;
      }
      setScope(null);
      setRootQuery("");
      track(
        () => backend.openScope(next.id, rest),
        (outcome) => {
          if (outcome.type === "push") {
            setStack((current) => [
              ...current,
              { ...openedEntry(outcome.view, next.icon), query: rest },
            ]);
          } else apply(outcome, null, next.icon);
        },
      );
    },
    [apply, backend, resetRoot, setScope, track],
  );

  // A query that starts with a scope keyword came back searched in that scope: show the chip
  // (or open the scope's view) and keep only the rest of the query.
  useEffect(() => {
    const found = response?.scope;
    if (!found || top || scopeRef.current) return;
    // Taken in once, so leaving the scope's view does not open it again.
    setResponse({ ...response, scope: null });
    if (found.scope.command === null) {
      setScope(found.scope);
      setRootQuery(found.rest);
    } else enterScope(found.scope, found.rest);
  }, [enterScope, response, setScope, top]);

  const leaveScope = useCallback(
    (keepKeyword: boolean) => {
      const current = scopeRef.current;
      if (!current) return;
      resetRoot(keepKeyword ? (current.keywords[0] ?? "") : "");
    },
    [resetRoot],
  );

  // Earlier searches (BAR-12), read whenever the bar shows: the last session may have added
  // one, and the setting may have changed.
  useEffect(() => {
    if (phase !== "shown") return;
    backend
      .searchHistory()
      .then((entries) => {
        historyEntries.current = entries;
      })
      .catch(() => {});
  }, [backend, phase]);

  const recallHistory = useCallback(
    (older: boolean): boolean => {
      if (top) return false;
      const entries = historyEntries.current;
      const next = historyIndex === null ? (older ? 0 : -1) : historyIndex + (older ? 1 : -1);
      if (historyIndex === null && (!older || rootQuery || scopeRef.current)) return false;
      if (next >= entries.length) return historyIndex !== null;
      setToast(null);
      setPanelOpen(false);
      if (next < 0) {
        setHistoryIndex(null);
        resetRoot("");
        return true;
      }
      const text = entries[next] ?? "";
      setHistoryIndex(next);
      setRootQuery(text);
      searchRoot(text);
      return true;
    },
    [historyIndex, resetRoot, rootQuery, searchRoot, top],
  );

  // Going through history ends where a view opens.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the top view is the trigger.
  useEffect(() => setHistoryIndex(null), [top?.id]);

  const [scopes, setScopes] = useState<ScopeInfo[]>([]);
  useEffect(() => {
    if (phase !== "shown") return;
    // Fetched whenever the bar shows: the user may have changed the keywords.
    backend
      .scopes()
      .then(setScopes)
      .catch(() => {});
  }, [backend, phase]);

  const tabScope = useCallback(
    async (backwards: boolean): Promise<boolean> => {
      if (top) return false;
      const text = rootQuery.trim();
      if (text) {
        const found = scopeRef.current ? null : await backend.completeScope(text).catch(() => null);
        if (found) {
          enterScope(found, "");
          return true;
        }
        if (backwards) return false;
        // Quick AI (AI-2): Tab on any other query asks the on-device model.
        const outcome = await backend
          .runAction({
            query: text,
            itemId: QUICK_AI_ITEM,
            actionId: "open",
            arguments: [text],
            confirmed: false,
          })
          .catch((error: unknown) => {
            setToast({ style: "failure", message: errorMessage(error) });
            return null;
          });
        if (!outcome) return false;
        apply(outcome, null, QUICK_AI_ICON);
        return true;
      }
      // Nothing typed: go through the scopes that narrow root search.
      const cycle = scopes.filter((candidate) => candidate.command === null);
      if (!cycle.length) return false;
      const at = cycle.findIndex((candidate) => candidate.id === scopeRef.current?.id);
      const index =
        at === -1
          ? backwards
            ? cycle.length - 1
            : 0
          : (at + (backwards ? -1 : 1) + cycle.length) % cycle.length;
      const next = cycle[index];
      if (!next) return false;
      enterScope(next, "");
      return true;
    },
    [apply, backend, enterScope, rootQuery, scopes, top],
  );

  const applyOutcome = useCallback(
    (outcome: ActionOutcome, icon: Icon) => apply(outcome, null, icon),
    [apply],
  );
  const fail = useCallback((message: string) => setToast({ style: "failure", message }), []);

  return {
    phase,
    query,
    setQuery,
    response,
    results,
    top,
    stackTitles,
    count,
    selected,
    selection,
    actionsAt,
    select,
    move,
    moveGrid,
    jumpSection,
    loading: loading || (top?.view.loading ?? false),
    toast,
    panelOpen,
    setPanelOpen,
    argumentValues,
    setArgumentValue,
    missingArgument,
    argumentFocus,
    run,
    pending: pending ?? linkPending,
    pop,
    popToRoot,
    setDropdown,
    loadMore,
    formValues: values,
    formErrors: top?.form.errors ?? EMPTY_FORM.errors,
    formRejections: top?.form.rejections ?? 0,
    setFormValue,
    openUrl,
    scope,
    leaveScope,
    tabScope,
    requestHide,
    applyOutcome,
    fail,
    showCount,
    history:
      historyIndex === null ? null : { index: historyIndex, count: historyEntries.current.length },
    recallHistory,
  };
}

/** IDs of a view's selectable entries in display order; none for detail and form views. */
function viewIds(view: View): string[] {
  if (view.type === "list") return listItems(view).map((item) => item.id);
  if (view.type === "grid") return gridItems(view).map((item) => item.id);
  return [];
}

/** The entry a view asks to select, by ID. */
function selectedId(view: View): string | null {
  return view.type === "list" || view.type === "grid" ? view.selected : null;
}

/** A view the bar just opened, with nothing typed and its first row selected. */
/** Most views remembered as changed before they arrived. */
const MAX_EARLY_CHANGES = 8;

function openedEntry(handle: ViewHandle, icon: Icon): ViewEntry {
  return {
    id: handle.id,
    title: handle.title,
    icon,
    view: handle.view,
    // A view may open with search text, such as Search Files run as a fallback.
    query: handle.query,
    selected: indexOfId(viewIds(handle.view), selectedId(handle.view)),
    form: EMPTY_FORM,
  };
}
