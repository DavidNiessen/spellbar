import { type RefObject, useEffect } from "react";

/** How close to the end, in pixels, a scrolled list asks for its next page. */
export const END_MARGIN_PX = 160;

/** Whether a scroll container is within `END_MARGIN_PX` of its end, or does not scroll at all. */
export function nearEnd(element: HTMLElement): boolean {
  return element.scrollHeight - element.scrollTop - element.clientHeight <= END_MARGIN_PX;
}

/**
 * Calls `onEndReached` when the user scrolls a list near its end, and right after a render
 * that leaves the list too short to scroll, so a paginated view fills the bar. Does nothing
 * without `onEndReached`, which the bar passes only while the view has more pages.
 */
export function useEndReached(
  ref: RefObject<HTMLElement | null>,
  onEndReached: (() => void) | undefined,
  content: unknown,
): void {
  // biome-ignore lint/correctness/useExhaustiveDependencies: check again whenever the content changes.
  useEffect(() => {
    const element = ref.current;
    if (!element || !onEndReached) return;
    if (nearEnd(element)) onEndReached();
    const onScroll = () => {
      if (nearEnd(element)) onEndReached();
    };
    element.addEventListener("scroll", onScroll, { passive: true });
    return () => element.removeEventListener("scroll", onScroll);
  }, [ref, onEndReached, content]);
}
