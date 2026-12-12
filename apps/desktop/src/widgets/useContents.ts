import { useCallback, useEffect, useRef, useState } from "react";
import type { Backend } from "../ipc/backend";
import type { ActionOutcome, ActionSpec, WidgetContent, WidgetInfo } from "../ipc/types";

/**
 * The content of `instances` and the widget catalog, kept up to date; `reload` is called
 * when the layout changes, for the surface to read its placements again.
 */
export function useContents(
  backend: Backend,
  instances: string[],
  reload: () => void,
): { contents: ReadonlyMap<string, WidgetContent>; catalog: WidgetInfo[] } {
  const [contents, setContents] = useState<ReadonlyMap<string, WidgetContent>>(new Map());
  const [catalog, setCatalog] = useState<WidgetInfo[]>([]);
  const shown = useRef<string[]>([]);
  shown.current = instances;
  const key = instances.join(" ");

  const fetch = useCallback(
    async (wanted: string[]) => {
      if (!wanted.length) return;
      const cards = await backend.widgetContents(wanted);
      setContents((current) => {
        const next = new Map(current);
        for (const card of cards) if (card.content) next.set(card.instance, card.content);
        return next;
      });
    },
    [backend],
  );

  useEffect(() => {
    void backend.widgetRow().then((state) => setCatalog(state.catalog));
  }, [backend]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the instances' key is the trigger.
  useEffect(() => {
    void fetch(shown.current);
  }, [fetch, key]);

  useEffect(
    () =>
      backend.onWidgetsChanged((changed) => {
        if (changed.layout) {
          reload();
          return;
        }
        void fetch(changed.instances.filter((instance) => shown.current.includes(instance)));
      }),
    [backend, fetch, reload],
  );

  return { contents, catalog };
}

/** Runs a widget's action; failures are logged, since desktop surfaces have no toasts. */
export function runWidgetAction(
  backend: Backend,
  instance: string,
  row: string,
  action: ActionSpec,
): Promise<ActionOutcome | null> {
  return backend.widgetAction(instance, row, action.id).catch((error: unknown) => {
    console.warn("the widget's action failed", error);
    return null;
  });
}
