import type { FocusBackend, FocusBarState, Nudge } from "../focus/backend";

export interface MockFocusOptions {
  /** The running session; `null` for none. Defaults to a 25-minute session. */
  state?: FocusBarState | null;
  /** Clock for the session's end; defaults to `Date.now`. */
  now?: () => number;
}

export interface MockFocusBackend extends FocusBackend {
  /** What was asked, in order: `pause`, `extend:5`, `end`, `allow:slack`, `quit:12`. */
  calls: string[];
  heights: number[];
  /** Sends a nudge, as the main process does when a blocked app comes to the front. */
  nudge(nudge: Nudge): void;
  /** Replaces the session, as an update from the main process. */
  setState(state: FocusBarState | null): void;
}

/** A session that runs for `minutes` from `now`. */
export function mockFocusState(
  now: number,
  minutes = 25,
  goal = "Write the report",
): FocusBarState {
  const planned = minutes * 60_000;
  return {
    goal,
    preset: "Deep Work",
    plannedMs: planned,
    remainingMs: planned,
    endsAtMs: now + planned,
    paused: false,
    distractions: 0,
  };
}

/** A focus bar backend in memory, for the browser and tests. */
export function createMockFocusBackend(options: MockFocusOptions = {}): MockFocusBackend {
  const now = options.now ?? Date.now;
  let state: FocusBarState | null =
    options.state === undefined ? mockFocusState(now()) : options.state;
  const changed = new Set<(state: FocusBarState | null) => void>();
  const nudged = new Set<(nudge: Nudge) => void>();
  const announce = () => {
    for (const listener of changed) listener(state ? { ...state } : null);
  };
  const remaining = (current: FocusBarState) =>
    current.endsAtMs === null ? (current.remainingMs ?? 0) : Math.max(0, current.endsAtMs - now());
  const notRunning = () => ({ kind: "notFound", message: "No focus session is running" });

  const backend: MockFocusBackend = {
    calls: [],
    heights: [],
    async state() {
      return state ? { ...state } : null;
    },
    async togglePause() {
      if (!state) throw notRunning();
      backend.calls.push("pause");
      const left = remaining(state);
      state = state.paused
        ? { ...state, paused: false, remainingMs: left, endsAtMs: now() + left }
        : { ...state, paused: true, remainingMs: left, endsAtMs: null };
      announce();
    },
    async extend(minutes) {
      if (!state) throw notRunning();
      backend.calls.push(`extend:${minutes}`);
      const added = minutes * 60_000;
      state = {
        ...state,
        plannedMs: (state.plannedMs ?? 0) + added,
        remainingMs: remaining(state) + added,
        endsAtMs: state.endsAtMs === null ? null : state.endsAtMs + added,
      };
      announce();
    },
    async end() {
      if (!state) throw notRunning();
      backend.calls.push("end");
      state = null;
      announce();
    },
    async allowApp(key) {
      backend.calls.push(`allow:${key}`);
    },
    async quitApp(window) {
      backend.calls.push(`quit:${window}`);
    },
    async drag() {
      backend.calls.push("drag");
    },
    async resize(height) {
      backend.heights.push(height);
    },
    onChanged(listener) {
      changed.add(listener);
      return () => changed.delete(listener);
    },
    onNudge(listener) {
      nudged.add(listener);
      return () => nudged.delete(listener);
    },
    nudge(nudge) {
      if (state) state = { ...state, distractions: state.distractions + 1 };
      announce();
      for (const listener of nudged) listener(nudge);
    },
    setState(next) {
      state = next;
      announce();
    },
  };
  return backend;
}
