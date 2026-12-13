import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../ipc/backend";
import type { WidgetSize } from "../ipc/types";
import styles from "./CanvasFrame.module.css";

/** How often the frame is asked whether it still responds. */
export const PING_MS = 2000;
/** A frame that has not answered for this long is unloaded. */
export const UNRESPONSIVE_MS = 10_000;
/** A frame whose script heap grows beyond this is unloaded, where the webview reports it. */
export const MAX_MEMORY_BYTES = 64 * 1024 * 1024;
/** Calls a frame may have waiting at once; more are refused. */
export const MAX_PENDING_CALLS = 16;

export interface CanvasFrameProps {
  /** The placement, which the main process checks every call against. */
  instance: string;
  /** The frame's page. */
  url: string;
  title: string;
  size: WidgetSize;
  /** Whether the surface shows the widget; a hidden frame pauses its animations. */
  visible: boolean;
  call(instance: string, method: string, params: unknown): Promise<unknown>;
}

type Stopped = "unresponsive" | "memory" | null;

/** The look a canvas frame is told about: what its bridge exposes as `spellbar.theme`. */
export interface FrameTheme {
  /** `light` or `dark`. */
  appearance: string;
  /** The theme's ID. */
  id: string;
  /** The design tokens without their `--g-` prefix, such as `accent` or `radius-md`. */
  tokens: Record<string, string>;
}

/** The theme the window shows now, read from the tokens on its root element. */
export function currentFrameTheme(root: HTMLElement = document.documentElement): FrameTheme {
  const tokens: Record<string, string> = {};
  for (let index = 0; index < root.style.length; index++) {
    const name = root.style.item(index);
    if (name.startsWith("--g-")) tokens[name.slice(4)] = root.style.getPropertyValue(name).trim();
  }
  return {
    appearance: root.dataset.theme === "light" ? "light" : "dark",
    id: root.dataset.themeId ?? "spellbar.default",
    tokens,
  };
}

interface BridgeMessage {
  spellbar: 1;
  type: string;
  id?: number;
  method?: string;
  params?: unknown;
  ping?: number;
  memory?: number | null;
}

function isBridgeMessage(data: unknown): data is BridgeMessage {
  return (
    typeof data === "object" &&
    data !== null &&
    (data as { spellbar?: unknown }).spellbar === 1 &&
    typeof (data as { type?: unknown }).type === "string"
  );
}

/**
 * A canvas widget (EXT-5): the plugin's page in a sandboxed frame (scripts only: an opaque
 * origin with no access to the app, its storage or navigation) served with a strict policy.
 * The frame talks to the app only through its bridge, whose calls this answers for its own
 * placement. It is paused while hidden and unloaded when it stops responding or, where the
 * webview reports it, uses too much memory.
 */
export function CanvasFrame({ instance, url, title, size, visible, call }: CanvasFrameProps) {
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [stopped, setStopped] = useState<Stopped>(null);
  const [generation, setGeneration] = useState(0);
  const [onScreen, setOnScreen] = useState(true);
  const ready = useRef(false);
  const lastPong = useRef(0);
  const pendingCalls = useRef(0);
  const shown = visible && onScreen && !stopped;

  const post = useCallback((message: Record<string, unknown>) => {
    // The sandboxed frame's origin is opaque, so it cannot be named as the target.
    frameRef.current?.contentWindow?.postMessage({ spellbar: 1, ...message }, "*");
  }, []);

  // Answers the bridge.
  useEffect(() => {
    if (stopped) return;
    const onMessage = (event: MessageEvent) => {
      const frame = frameRef.current?.contentWindow;
      if (!frame || event.source !== frame || !isBridgeMessage(event.data)) return;
      const message = event.data;
      switch (message.type) {
        case "ready":
          ready.current = true;
          lastPong.current = performance.now();
          post({ type: "size", size });
          post({ type: "visibility", visible: shown });
          post({ type: "theme", theme: currentFrameTheme() });
          return;
        case "pong":
          lastPong.current = performance.now();
          if (typeof message.memory === "number" && message.memory > MAX_MEMORY_BYTES)
            setStopped("memory");
          return;
        case "call": {
          const id = message.id;
          if (typeof id !== "number" || typeof message.method !== "string") return;
          if (pendingCalls.current >= MAX_PENDING_CALLS) {
            post({ type: "result", id, error: "Too many calls at once" });
            return;
          }
          pendingCalls.current += 1;
          call(instance, message.method, message.params ?? {})
            .then((result) => post({ type: "result", id, result }))
            .catch((error: unknown) => post({ type: "result", id, error: errorMessage(error) }))
            .finally(() => {
              pendingCalls.current -= 1;
            });
          return;
        }
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [call, instance, post, size, shown, stopped]);

  // Tells the frame its size and whether it is seen.
  useEffect(() => {
    if (ready.current) post({ type: "size", size });
  }, [post, size]);
  useEffect(() => {
    if (ready.current) post({ type: "visibility", visible: shown });
  }, [post, shown]);

  // The window's theme, again whenever it changes, so the frame can match it.
  useEffect(() => {
    const root = document.documentElement;
    const observer = new MutationObserver(() => {
      if (ready.current) post({ type: "theme", theme: currentFrameTheme(root) });
    });
    observer.observe(root, {
      attributes: true,
      attributeFilter: ["style", "data-theme", "data-theme-id"],
    });
    return () => observer.disconnect();
  }, [post]);

  // Off screen (scrolled away in the row, or the page hidden) counts as hidden.
  useEffect(() => {
    const frame = frameRef.current;
    const update = () => setOnScreen(!document.hidden);
    document.addEventListener("visibilitychange", update);
    let observer: IntersectionObserver | null = null;
    if (frame && "IntersectionObserver" in window) {
      observer = new IntersectionObserver((entries) => {
        const entry = entries.at(-1);
        if (entry) setOnScreen(entry.isIntersecting && !document.hidden);
      });
      observer.observe(frame);
    }
    return () => {
      document.removeEventListener("visibilitychange", update);
      observer?.disconnect();
    };
  }, []);

  // The watchdog: a frame that stops answering pings is unloaded.
  useEffect(() => {
    if (stopped) return;
    let ping = 0;
    const timer = setInterval(() => {
      if (!ready.current) return;
      if (performance.now() - lastPong.current > UNRESPONSIVE_MS) {
        setStopped("unresponsive");
        return;
      }
      ping += 1;
      post({ type: "ping", ping });
    }, PING_MS);
    return () => clearInterval(timer);
  }, [post, stopped]);

  const restart = () => {
    ready.current = false;
    pendingCalls.current = 0;
    setStopped(null);
    setGeneration((value) => value + 1);
  };

  if (stopped) {
    return (
      <div className={styles.stopped} role="status">
        <span>
          {stopped === "memory"
            ? `${title} used too much memory and was stopped`
            : `${title} stopped responding`}
        </span>
        <button type="button" className={styles.restart} onClick={restart}>
          Restart
        </button>
      </div>
    );
  }
  return (
    // biome-ignore lint/a11y/noNoninteractiveElementInteractions: onLoad is a load event, not an interaction.
    <iframe
      key={generation}
      ref={frameRef}
      className={styles.frame}
      src={url}
      title={title}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      allow=""
      loading="lazy"
      data-visible={shown || undefined}
      onLoad={() => {
        lastPong.current = performance.now();
      }}
    />
  );
}
