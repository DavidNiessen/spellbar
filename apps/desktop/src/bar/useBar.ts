import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { type Backend, errorMessage } from "../ipc/backend";
import type {
  ActionOutcome,
  ActionSpec,
  ArgumentSpec,
  Confirmation,
  Icon,
  SearchResponse,
  View,
  ViewId,
} from "../ipc/types";
import {
  flatResults,
  gridItems,
  gridMove,
  indexOfId,
  listItems,
  type Result,
  responseSizes,
  sectionJump,
} from "./model";

/** After this long hidden, showing the bar starts from root search with an empty query. */
export const POP_TO_ROOT_MS = 90_000;
/** Show the loading indicator only for requests slower than this. */
const LOADING_DELAY_MS = 150;
/** Duration of the hide animation before the window is hidden. */
export const HIDE_ANIMATION_MS = 90;
/** How long a success toast stays. Failures stay until the next input. */
const SUCCESS_TOAST_MS = 3_000;

/** Visibility phase of the bar, driving the show and hide animations. */
export type Phase = "hidden" | "shown" | "hiding";

export interface Toast {
  style: "failure" | "success";
  message: string;
}

/** A view on the navigation stack, with its own search text and selection. */
export interface ViewEntry {
  id: ViewId;
  title: string;
  /** Icon of the command that opened it, for the footer. */
  icon: Icon;
  view: View;
  query: string;
  selected: number;
}

/** What is selected on the current screen and can run actions. */
export interface Selection {
  /** Row ID in a view, item ID at the root; `""` for a detail view. */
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
  /** Runs an action of the selection; resolves to the argument to focus if one is missing. */
  run(action: ActionSpec, index?: number): Promise<number | null>;
  pending: PendingConfirmation | null;
  /** Leaves the current view. */
  pop(): void;
  popToRoot(): void;
  setDropdown(value: string): void;
  openUrl(url: string): void;
  requestHide(): void;
  /** Increases every time the bar is shown, so views can refocus and reset. */
  showCount: number;
}

const DETAIL_SELECTION_ID = "";

/** All state and behaviour of the bar, independent of rendering. */
export function useBar(backend: Backend, { startShown }: { startShown: boolean }): BarModel {
  const [phase, setPhase] = useState<Phase>(startShown ? "shown" : "hidden");
  const [rootQuery, setRootQuery] = useState("");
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
  const sequence = useRef(0);
  const hiddenAt = useRef<number | null>(null);
  const loadingTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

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
    (text: string) =>
      track(
        () => (text.trim() ? backend.search(text) : backend.emptyState()),
        (next) => {
          setResponse(next);
          setRootSelected(0);
        },
      ),
    [backend, track],
  );

  /** Replaces the top view's rendering, choosing the selection like the view asks. */
  const replaceTop = useCallback((id: ViewId, view: View, keepSelection: boolean) => {
    setStack((current) => {
      const entry = current.at(-1);
      if (!entry || entry.id !== id) return current;
      const ids = viewIds(view);
      let selected: number;
      const requested = view.type === "detail" ? null : view.selected;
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
      setToast(null);
      setPanelOpen(false);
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
    // Root results may be stale after what happened in the views.
    searchRoot(rootQuery);
  }, [backend, rootQuery, searchRoot]);

  const pop = useCallback(() => {
    setPanelOpen(false);
    setPending(null);
    setToast(null);
    setStack((current) => {
      const leaving = current.at(-1);
      if (leaving) void backend.closeView(leaving.id);
      return current.slice(0, -1);
    });
  }, [backend]);

  /** After the main process hid the window: the next session starts at the root, empty. */
  const finishSession = useCallback(() => {
    hiddenAt.current = Date.now();
    setPhase("hidden");
    setPanelOpen(false);
    setPending(null);
    setStack((current) => {
      if (current.length) void backend.closeAllViews();
      return [];
    });
    setRootQuery("");
    searchRoot("");
  }, [backend, searchRoot]);

  const onShown = useEffectEvent(() => {
    const stale = hiddenAt.current !== null && Date.now() - hiddenAt.current > POP_TO_ROOT_MS;
    if (stale) {
      if (stack.length) void backend.closeAllViews();
      setStack([]);
      setRootQuery("");
      searchRoot("");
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

  // Subscribe once per backend: re-subscribing while typing could miss an event.
  useEffect(() => {
    const unlistenShown = backend.onBarShown(() => onShown());
    const unlistenHidden = backend.onBarHidden(() => {
      hiddenAt.current = Date.now();
      setPhase("hidden");
      setPanelOpen(false);
      setPending(null);
    });
    return () => {
      unlistenShown();
      unlistenHidden();
    };
  }, [backend]);

  // What can be selected on the current screen.
  const ids = useMemo(
    () => (top ? viewIds(top.view) : results.map(({ result }) => result.item.id)),
    [top, results],
  );
  const count = top?.view.type === "detail" ? 0 : ids.length;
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
    if (view.type === "detail") {
      return { ...base, id: DETAIL_SELECTION_ID, title: top.title, actions: view.actions };
    }
    const item =
      view.type === "list" ? listItems(view)[top.selected] : gridItems(view)[top.selected];
    return item ? { ...base, id: item.id, title: item.title, actions: item.actions } : undefined;
  }, [top, results, rootSelected]);

  // Prefill the arguments of a newly selected command with the values it last ran with.
  const argumentItem = selection?.arguments.length ? selection.id : null;
  useEffect(() => {
    if (!argumentItem) return;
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
      else if (top.view.type === "detail") return;
      else sizes = top.view.sections.map((section) => section.items.length);
      setSelected((current) => sectionJump(sizes, current, direction));
    },
    [top, response, setSelected],
  );

  /** Applies what an action led to. */
  const apply = useCallback(
    (outcome: ActionOutcome, from: ViewId | null, icon: Icon) => {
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
          setStack((current) => [
            ...current,
            {
              id: outcome.view.id,
              title: outcome.view.title,
              icon,
              view: outcome.view.view,
              query: "",
              selected:
                outcome.view.view.type === "detail"
                  ? 0
                  : indexOfId(viewIds(outcome.view.view), outcome.view.view.selected),
            },
          ]);
          return;
        case "pop":
          pop();
          return;
        case "update":
          if (from !== null) replaceTop(from, outcome.view, true);
          return;
        case "toast":
          setToast({ style: outcome.style, message: outcome.message });
          return;
        case "confirm":
          // Handled by the caller, which knows how to run the action again.
          return;
      }
    },
    [finishSession, pop, replaceTop],
  );

  const run = useCallback(
    async (action: ActionSpec, index: number = selected): Promise<number | null> => {
      setPanelOpen(false);
      const entry = top;
      const itemId = entry?.view.type === "detail" ? DETAIL_SELECTION_ID : ids[index];
      if (itemId === undefined) return null;
      let values: string[] = [];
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
          if (missingArgument !== -1) return missingArgument;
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
        apply(outcome, entry?.id ?? null, icon);
      };

      try {
        await execute(false);
      } catch (error) {
        setToast({ style: "failure", message: errorMessage(error) });
      }
      return null;
    },
    [
      apply,
      argumentValues,
      backend,
      ids,
      missingArgument,
      results,
      rootQuery,
      select,
      selected,
      top,
    ],
  );

  const actionsAt = useCallback(
    (index: number): ActionSpec[] => {
      if (!top) return results[index]?.result.item.actions ?? [];
      const { view } = top;
      if (view.type === "list") return listItems(view)[index]?.actions ?? [];
      if (view.type === "grid") return gridItems(view)[index]?.actions ?? [];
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
    run,
    pending,
    pop,
    popToRoot,
    setDropdown,
    openUrl,
    requestHide,
    showCount,
  };
}

/** IDs of a view's selectable entries in display order. */
function viewIds(view: View): string[] {
  if (view.type === "list") return listItems(view).map((item) => item.id);
  if (view.type === "grid") return gridItems(view).map((item) => item.id);
  return [];
}
