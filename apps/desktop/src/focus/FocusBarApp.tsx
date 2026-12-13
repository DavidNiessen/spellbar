import { Pause, Play, Plus, ShieldAlert, Square, Target } from "lucide-react";
import { type MouseEvent, useEffect, useRef, useState } from "react";
import { errorMessage } from "../ipc/backend";
import type { FocusBackend, FocusBarState, Nudge } from "./backend";
import styles from "./FocusBarApp.module.css";

/** The bar's height without a note under it; matches the window the main process opens. */
export const BAR_HEIGHT = 56;
/** The bar's height with a note or a question under it, where it can't be measured. */
export const EXPANDED_HEIGHT = 156;
/** The tallest the window gets, as the main process allows. */
const MAX_HEIGHT = 200;
/** Room around the panel for its shadow; matches `.window` in the CSS. */
const WINDOW_PADDING = 4;
/** How long a note about a blocked app stays when nothing is done about it. */
const NUDGE_MS = 20_000;
/** Minutes the extend button adds. */
const EXTEND_MINUTES = 5;

/** `m:ss`, or `h:mm:ss` from an hour on. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = String(total % 60).padStart(2, "0");
  return hours
    ? `${hours}:${String(minutes).padStart(2, "0")}:${seconds}`
    : `${minutes}:${seconds}`;
}

/** Time left now: counted down here between updates from the main process. */
function remainingOf(state: FocusBarState, now: number): number {
  if (state.endsAtMs !== null && !state.paused) return Math.max(0, state.endsAtMs - now);
  return Math.max(0, state.remainingMs ?? 0);
}

/** What the note under the bar says about a blocked app or site. */
export function nudgeText(nudge: Nudge): string {
  if (nudge.site) return `${nudge.name} is on your block list.`;
  if (nudge.done === "minimized") return `${nudge.name} was minimized.`;
  if (nudge.done === "quit") return `${nudge.name} was asked to quit.`;
  return `${nudge.name} is on your block list.`;
}

/**
 * The focus bar (FOCUS-1): a small floating window with the goal, the time left and
 * pause, extend and end; a note slides out under it when a blocked app or site comes up.
 */
export function FocusBarApp({
  backend,
  now = Date.now,
}: {
  backend: FocusBackend;
  now?: () => number;
}) {
  const [state, setState] = useState<FocusBarState | null>(null);
  const [time, setTime] = useState(now);
  const [nudge, setNudge] = useState<Nudge | null>(null);
  const [ending, setEnding] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const expanded = Boolean(nudge || ending || problem);
  const nudgeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    let live = true;
    backend
      .state()
      .then((current) => {
        if (live) setState(current);
      })
      .catch(() => undefined);
    const offChanged = backend.onChanged((next) => {
      setState(next);
      setTime(now());
      if (!next) {
        setNudge(null);
        setEnding(false);
      }
    });
    const offNudge = backend.onNudge((next) => {
      setEnding(false);
      setNudge(next);
    });
    return () => {
      live = false;
      offChanged();
      offNudge();
    };
  }, [backend, now]);

  useEffect(() => {
    if (!state || state.paused) return;
    const timer = setInterval(() => setTime(now()), 1000);
    return () => clearInterval(timer);
  }, [state, now]);

  // The window follows the panel's height: the bar alone, or with the note under it. Where
  // panels can't be measured, the usual heights.
  const panel = useRef<HTMLElement | null>(null);
  const [panelHeight, setPanelHeight] = useState<number | null>(null);
  const showing = state !== null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: the panel comes and goes with the session.
  useEffect(() => {
    const element = panel.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() =>
      setPanelHeight(Math.ceil(element.getBoundingClientRect().height)),
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [showing]);
  const height = panelHeight
    ? Math.min(MAX_HEIGHT, panelHeight + 2 * WINDOW_PADDING)
    : expanded
      ? EXPANDED_HEIGHT
      : BAR_HEIGHT;
  useEffect(() => {
    void backend.resize(height).catch(() => undefined);
  }, [backend, height]);

  useEffect(() => {
    clearTimeout(nudgeTimer.current);
    if (nudge) nudgeTimer.current = setTimeout(() => setNudge(null), NUDGE_MS);
    return () => clearTimeout(nudgeTimer.current);
  }, [nudge]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setNudge(null);
      setEnding(false);
      setProblem(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  if (!state) return <div className={styles.window} />;

  const run = (action: () => Promise<void>, then?: () => void) => {
    setProblem(null);
    action()
      .then(then)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };
  const remaining = remainingOf(state, time);
  const planned = Math.max(1, state.plannedMs ?? 1);
  const progress = Math.min(1, Math.max(0, 1 - remaining / planned));
  const onBarMouseDown = (event: MouseEvent) => {
    if (event.button !== 0 || (event.target as HTMLElement).closest("button")) return;
    void backend.drag().catch(() => undefined);
  };

  return (
    <div className={styles.window}>
      <main
        ref={panel}
        className={styles.panel}
        aria-label="Focus session"
        data-paused={state.paused || undefined}
      >
        {/* biome-ignore lint/a11y/noStaticElementInteractions: dragging the bar by its body; every action has a button. */}
        {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: as above. */}
        <div className={styles.bar} onMouseDown={onBarMouseDown}>
          <Target size={16} className={styles.icon} aria-hidden="true" />
          <div className={styles.text}>
            <span className={styles.goal} title={state.goal}>
              {state.goal}
            </span>
            <span className={styles.meta}>
              {state.paused ? "Paused" : (state.preset ?? "Focus")}
              {state.distractions > 0 &&
                ` · ${state.distractions} ${state.distractions === 1 ? "distraction" : "distractions"}`}
            </span>
          </div>
          <span
            className={styles.time}
            role="timer"
            aria-label={`${clock(remaining)} left${state.paused ? ", paused" : ""}`}
          >
            {clock(remaining)}
          </span>
          <div className={styles.buttons}>
            <button
              type="button"
              className={styles.button}
              aria-label={state.paused ? "Resume" : "Pause"}
              title={state.paused ? "Resume" : "Pause"}
              onClick={() => run(() => backend.togglePause())}
            >
              {state.paused ? (
                <Play size={14} aria-hidden="true" />
              ) : (
                <Pause size={14} aria-hidden="true" />
              )}
            </button>
            <button
              type="button"
              className={styles.button}
              aria-label={`Add ${EXTEND_MINUTES} Minutes`}
              title={`Add ${EXTEND_MINUTES} Minutes`}
              onClick={() => run(() => backend.extend(EXTEND_MINUTES))}
            >
              <Plus size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={styles.button}
              aria-label="End Session"
              title="End Session"
              aria-expanded={ending}
              onClick={() => {
                setNudge(null);
                setEnding((current) => !current);
              }}
            >
              <Square size={12} aria-hidden="true" />
            </button>
          </div>
          <div
            className={styles.progress}
            style={{ transform: `scaleX(${progress})` }}
            aria-hidden="true"
          />
        </div>
        {expanded && (
          <div className={styles.note}>
            {problem ? (
              <>
                <p className={styles.noteText} role="alert">
                  {problem}
                </p>
                <div className={styles.noteButtons}>
                  <button type="button" className={styles.action} onClick={() => setProblem(null)}>
                    OK
                  </button>
                </div>
              </>
            ) : ending ? (
              <>
                <p className={styles.noteText}>
                  End this session with {clock(remaining)} to go? It is kept in your focus history.
                </p>
                <div className={styles.noteButtons}>
                  <button type="button" className={styles.action} onClick={() => setEnding(false)}>
                    Keep Going
                  </button>
                  <button
                    type="button"
                    className={styles.action}
                    data-variant="primary"
                    // biome-ignore lint/a11y/noAutofocus: the question just opened.
                    autoFocus
                    onClick={() =>
                      run(
                        () => backend.end(),
                        () => setEnding(false),
                      )
                    }
                  >
                    End Session
                  </button>
                </div>
              </>
            ) : nudge ? (
              <NudgeNote
                nudge={nudge}
                onQuit={(window) =>
                  run(
                    () => backend.quitApp(window),
                    () => setNudge(null),
                  )
                }
                onAllow={(key) =>
                  run(
                    () => backend.allowApp(key),
                    () => setNudge(null),
                  )
                }
                onDismiss={() => setNudge(null)}
              />
            ) : null}
          </div>
        )}
      </main>
    </div>
  );
}

function NudgeNote({
  nudge,
  onQuit,
  onAllow,
  onDismiss,
}: {
  nudge: Nudge;
  onQuit(window: string): void;
  onAllow(key: string): void;
  onDismiss(): void;
}) {
  return (
    <>
      <p className={styles.noteText} role="status">
        <ShieldAlert size={14} className={styles.noteIcon} aria-hidden="true" />
        <span>
          {nudgeText(nudge)} Back to <strong>{nudge.goal}</strong>.
        </span>
      </p>
      <div className={styles.noteButtons}>
        {nudge.app && (
          <button
            type="button"
            className={styles.action}
            title={`Let ${nudge.name} through until this session ends`}
            onClick={() => onAllow(nudge.app ?? "")}
          >
            Allow {nudge.name}
          </button>
        )}
        {nudge.window && nudge.done !== "quit" && !nudge.site && (
          <button
            type="button"
            className={styles.action}
            onClick={() => onQuit(nudge.window ?? "")}
          >
            Quit {nudge.name}
          </button>
        )}
        <button type="button" className={styles.action} data-variant="primary" onClick={onDismiss}>
          Back to Work
        </button>
      </div>
    </>
  );
}
