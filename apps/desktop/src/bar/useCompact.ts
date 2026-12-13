import { useEffect, useRef, useState } from "react";
import type { Backend } from "../ipc/backend";

/**
 * Where compact mode (BAR-11) is with the bar's height:
 *
 * - `full`: compact mode is off; the bar always has its full height.
 * - `collapsed`: only the search field shows, and the window is that small.
 * - `expanding`: the window has its full height and the content is laid out, but still
 *   clipped to the search field; the next frame opens it.
 * - `expanded`: the whole bar shows.
 * - `collapsing`: the content closes up to the search field; the window shrinks after.
 */
export type CompactPhase = "full" | "collapsed" | "expanding" | "expanded" | "collapsing";

/** How long the bar takes to open or close up, as `--g-duration-slow` in the tokens. */
export const COMPACT_ANIMATION_MS = 240;

/** Whether animations are off: in Spellbar's settings or the system's. */
export function motionReduced(): boolean {
  if (document.documentElement.dataset.reduceMotion !== undefined) return true;
  return (
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/**
 * Follows compact mode: opens the bar when `wanted` and closes it up to the search field when
 * not, asking the main process to resize the window. Where the window has a native material
 * (`native`), the main process animates the window's edge and the page only lays out; elsewhere
 * the window changes size at once and the page animates a clip over the content, so the
 * content never reflows while it moves. With reduced motion every change is instant.
 */
export function useCompact(
  backend: Backend,
  { enabled, wanted, native }: { enabled: boolean; wanted: boolean; native: boolean },
): CompactPhase {
  const [phase, setPhase] = useState<CompactPhase>(
    enabled ? (wanted ? "expanded" : "collapsed") : "full",
  );
  const current = useRef(phase);
  current.current = phase;

  useEffect(() => {
    if (!enabled) {
      setPhase("full");
      return;
    }
    const now = current.current;
    const reduced = motionReduced();
    if (wanted) {
      if (now === "expanded" || now === "expanding") return;
      void backend.setBarExpanded(true, native && !reduced);
      if (reduced || native) {
        setPhase("expanded");
        return;
      }
      setPhase("expanding");
      const frame = requestAnimationFrame(() => setPhase("expanded"));
      return () => cancelAnimationFrame(frame);
    }
    if (now === "collapsed" || now === "collapsing") return;
    if (now === "full" || reduced) {
      void backend.setBarExpanded(false, false);
      setPhase("collapsed");
      return;
    }
    setPhase("collapsing");
    if (native) void backend.setBarExpanded(false, true);
    const timer = setTimeout(() => {
      if (!native) void backend.setBarExpanded(false, false);
      setPhase("collapsed");
    }, COMPACT_ANIMATION_MS);
    return () => clearTimeout(timer);
  }, [backend, enabled, wanted, native]);

  return phase;
}
