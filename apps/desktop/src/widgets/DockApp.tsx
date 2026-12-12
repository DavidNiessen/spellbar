import { useCallback, useEffect, useRef, useState } from "react";
import type { Backend } from "../ipc/backend";
import type { DockEdge, DockState } from "../ipc/types";
import { CanvasFrame } from "./CanvasFrame";
import styles from "./DockApp.module.css";
import { runWidgetAction, useContents } from "./useContents";
import { WidgetCard } from "./WidgetCard";

/** The edges in the order the edge button goes through them. */
const EDGES: DockEdge[] = ["bottom", "left", "top", "right"];
/** How long the pointer may be away before an auto-hiding dock slides back. */
export const HIDE_AFTER_MS = 700;

/**
 * The dock (EXT-5): a strip of small widgets on a screen edge, above other windows. With
 * auto-hide it is a sliver along the edge until the pointer reaches it. Its toolbar moves it
 * to another edge, turns auto-hide on and off, and closes it.
 */
export function DockApp({ backend }: { backend: Backend }) {
  const [state, setState] = useState<DockState | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const reload = useCallback(() => {
    void backend.dockState().then(setState);
  }, [backend]);
  useEffect(reload, [reload]);
  const { contents, catalog } = useContents(
    backend,
    state?.items.map((item) => item.instance) ?? [],
    reload,
  );

  useEffect(
    () => () => {
      if (hideTimer.current) clearTimeout(hideTimer.current);
    },
    [],
  );

  if (!state) return null;
  const hidden = state.autoHide && !state.revealed;
  const vertical = state.edge === "left" || state.edge === "right";

  const reveal = (revealed: boolean) => {
    if (hideTimer.current) clearTimeout(hideTimer.current);
    hideTimer.current = null;
    if (revealed === state.revealed) return;
    setState({ ...state, revealed });
    void backend.dockReveal(revealed);
  };

  if (hidden) {
    return (
      <div
        className={styles.sliver}
        data-edge={state.edge}
        role="presentation"
        onPointerEnter={() => reveal(true)}
      />
    );
  }

  const nextEdge = EDGES[(EDGES.indexOf(state.edge) + 1) % EDGES.length] ?? "bottom";
  return (
    <div
      className={styles.dock}
      data-edge={state.edge}
      data-vertical={vertical || undefined}
      role="toolbar"
      aria-label="Widget dock"
      aria-orientation={vertical ? "vertical" : "horizontal"}
      onPointerEnter={() => reveal(true)}
      onPointerLeave={() => {
        if (!state.autoHide) return;
        if (hideTimer.current) clearTimeout(hideTimer.current);
        hideTimer.current = setTimeout(() => reveal(false), HIDE_AFTER_MS);
      }}
    >
      {state.items.map((item) => {
        const title = catalog.find((info) => info.id === item.widget)?.title ?? "Widget";
        return (
          <div key={item.instance} className={styles.item}>
            <WidgetCard
              id={`${item.instance}-card`}
              title={title}
              size={item.size}
              content={contents.get(item.instance) ?? null}
              iconUrl={backend.iconUrl}
              onAction={(row, action) => void runWidgetAction(backend, item.instance, row, action)}
              renderCanvas={(path, frameTitle) => (
                <CanvasFrame
                  instance={item.instance}
                  url={backend.canvasUrl(path)}
                  title={frameTitle}
                  size={item.size}
                  visible
                  call={backend.canvasCall}
                />
              )}
            />
            <button
              type="button"
              className={styles.remove}
              aria-label={`Remove ${title} from the dock`}
              onClick={() => void backend.removeWidget(item.instance)}
            >
              ×
            </button>
          </div>
        );
      })}
      <div className={styles.toolbar}>
        <button
          type="button"
          title={`Move to the ${nextEdge} edge`}
          aria-label="Move to the next edge"
          onClick={() => void backend.updateDock({ edge: nextEdge, autoHide: null, enabled: null })}
        >
          ⤾
        </button>
        <button
          type="button"
          aria-pressed={state.autoHide}
          title="Hide until the pointer reaches the edge"
          onClick={() =>
            void backend.updateDock({ edge: null, autoHide: !state.autoHide, enabled: null })
          }
        >
          Auto-hide
        </button>
        <button
          type="button"
          aria-label="Close the dock"
          onClick={() => void backend.updateDock({ edge: null, autoHide: null, enabled: false })}
        >
          ×
        </button>
      </div>
    </div>
  );
}
