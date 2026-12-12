import { useCallback, useEffect, useRef, useState } from "react";
import { type Backend, errorMessage } from "../ipc/backend";
import type { WidgetContent, WidgetInfo, WidgetPlacement } from "../ipc/types";

export interface WidgetRowState {
  /** Widgets that can be placed. */
  catalog: WidgetInfo[];
  /** The row's placements, in order. */
  row: WidgetPlacement[];
  /** Content by placement; missing while a placement renders for the first time. */
  contents: ReadonlyMap<string, WidgetContent>;
  /** Why the widgets could not be read. */
  error: string | null;
  /** Reads the row again, after customize mode saved it. */
  reload(): void;
}

/** The bar's widget row and its contents, kept up to date while `active`. */
export function useWidgetRow(backend: Backend, active: boolean): WidgetRowState {
  const [catalog, setCatalog] = useState<WidgetInfo[]>([]);
  const [row, setRow] = useState<WidgetPlacement[]>([]);
  const [contents, setContents] = useState<ReadonlyMap<string, WidgetContent>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const rowRef = useRef<WidgetPlacement[]>([]);
  const generation = useRef(0);

  const fetchContents = useCallback(
    async (instances: string[]) => {
      if (!instances.length) return;
      try {
        const cards = await backend.widgetContents(instances);
        setContents((current) => {
          const next = new Map(current);
          for (const card of cards) if (card.content) next.set(card.instance, card.content);
          return next;
        });
      } catch (failure) {
        setError(errorMessage(failure));
      }
    },
    [backend],
  );

  const reload = useCallback(() => {
    const seq = ++generation.current;
    backend
      .widgetRow()
      .then((state) => {
        if (seq !== generation.current) return;
        setCatalog(state.catalog);
        setRow(state.row);
        rowRef.current = state.row;
        setError(state.error);
        void fetchContents(state.row.map((placement) => placement.instance));
      })
      .catch((failure: unknown) => setError(errorMessage(failure)));
  }, [backend, fetchContents]);

  useEffect(() => {
    if (!active) return;
    reload();
    return backend.onWidgetsChanged((changed) => {
      if (changed.layout) {
        reload();
        return;
      }
      const shown = new Set(rowRef.current.map((placement) => placement.instance));
      void fetchContents(changed.instances.filter((instance) => shown.has(instance)));
    });
  }, [active, backend, reload, fetchContents]);

  return { catalog, row, contents, error, reload };
}
