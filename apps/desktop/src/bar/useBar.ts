import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { type Backend, errorMessage } from "../ipc/backend";
import type { ActionSpec, ScoredItem, SearchResponse } from "../ipc/types";
import { flatResults, sectionJump } from "./model";

/** After this long hidden, showing the bar starts from an empty query again. */
export const POP_TO_ROOT_MS = 90_000;
/** Show the loading indicator only for searches slower than this. */
const LOADING_DELAY_MS = 150;
/** Duration of the hide animation before the window is hidden. */
export const HIDE_ANIMATION_MS = 90;

/** Visibility phase of the bar, driving the show and hide animations. */
export type Phase = "hidden" | "shown" | "hiding";

export interface Toast {
  style: "failure" | "success";
  message: string;
}

export interface BarModel {
  phase: Phase;
  query: string;
  setQuery(query: string): void;
  response: SearchResponse | null;
  results: ScoredItem[];
  selected: number;
  selectedResult: ScoredItem | undefined;
  select(index: number): void;
  move(delta: number): void;
  jumpSection(direction: 1 | -1): void;
  loading: boolean;
  toast: Toast | null;
  panelOpen: boolean;
  setPanelOpen(open: boolean): void;
  run(result: ScoredItem, action: ActionSpec): Promise<void>;
  requestHide(): void;
  /** Increases every time the bar is shown, so views can refocus and reset. */
  showCount: number;
}

/** All state and behaviour of the bar, independent of rendering. */
export function useBar(backend: Backend, { startShown }: { startShown: boolean }): BarModel {
  const [phase, setPhase] = useState<Phase>(startShown ? "shown" : "hidden");
  const [query, setQueryState] = useState("");
  const [response, setResponse] = useState<SearchResponse | null>(null);
  const [selected, setSelected] = useState(0);
  const [loading, setLoading] = useState(false);
  const [toast, setToast] = useState<Toast | null>(null);
  const [panelOpen, setPanelOpen] = useState(false);
  const [showCount, setShowCount] = useState(0);
  const sequence = useRef(0);
  const hiddenAt = useRef<number | null>(null);

  const results = useMemo(() => flatResults(response), [response]);
  const selectedResult = results[selected];

  const setQuery = useCallback((next: string) => {
    setQueryState(next);
    setToast(null);
    setPanelOpen(false);
  }, []);

  // Search on every query change; only the latest request may update the results.
  useEffect(() => {
    const seq = ++sequence.current;
    const timer = setTimeout(() => {
      if (seq === sequence.current) setLoading(true);
    }, LOADING_DELAY_MS);
    const request = query.trim() ? backend.search(query) : backend.emptyState();
    request
      .then((next) => {
        if (seq !== sequence.current) return;
        setResponse(next);
        setSelected(0);
      })
      .catch((error: unknown) => {
        if (seq === sequence.current) setToast({ style: "failure", message: errorMessage(error) });
      })
      .finally(() => {
        clearTimeout(timer);
        if (seq === sequence.current) setLoading(false);
      });
    return () => clearTimeout(timer);
  }, [backend, query]);

  // Refresh the empty state each time the bar opens, so recents are current.
  const refreshEmptyState = useCallback(() => {
    const seq = ++sequence.current;
    backend.emptyState().then((next) => {
      if (seq === sequence.current) {
        setResponse(next);
        setSelected(0);
      }
    });
  }, [backend]);

  // Reads the latest query without making the subscription below depend on it.
  const onShown = useEffectEvent(() => {
    const stale = hiddenAt.current !== null && Date.now() - hiddenAt.current > POP_TO_ROOT_MS;
    if (stale) {
      setQueryState("");
      refreshEmptyState();
    } else if (!query.trim()) {
      refreshEmptyState();
    }
    setToast(null);
    setPanelOpen(false);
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
    });
    return () => {
      unlistenShown();
      unlistenHidden();
    };
  }, [backend]);

  const select = useCallback(
    (index: number) => {
      if (results.length === 0) return;
      setSelected(Math.max(0, Math.min(results.length - 1, index)));
    },
    [results.length],
  );

  const move = useCallback(
    (delta: number) => {
      if (results.length === 0) return;
      setSelected((current) => {
        const next = current + delta;
        // Wrap around only on single steps; paging stops at the ends.
        if (Math.abs(delta) === 1) return (next + results.length) % results.length;
        return Math.max(0, Math.min(results.length - 1, next));
      });
    },
    [results.length],
  );

  const jumpSection = useCallback(
    (direction: 1 | -1) => setSelected((current) => sectionJump(response, current, direction)),
    [response],
  );

  const run = useCallback(
    async (result: ScoredItem, action: ActionSpec) => {
      setPanelOpen(false);
      try {
        const outcome = await backend.runAction(query, result.item.id, action.id);
        if (outcome.type === "keepOpen") return;
        // The main process hides the window; start the next session from a clean slate.
        hiddenAt.current = Date.now();
        setPhase("hidden");
        setQueryState("");
      } catch (error) {
        setToast({ style: "failure", message: errorMessage(error) });
      }
    },
    [backend, query],
  );

  const requestHide = useCallback(() => {
    setPhase("hiding");
    setTimeout(() => {
      backend.hideBar();
    }, HIDE_ANIMATION_MS);
  }, [backend]);

  return {
    phase,
    query,
    setQuery,
    response,
    results,
    selected,
    selectedResult,
    select,
    move,
    jumpSection,
    loading,
    toast,
    panelOpen,
    setPanelOpen,
    run,
    requestHide,
    showCount,
  };
}
