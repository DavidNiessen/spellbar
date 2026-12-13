import {
  type KeyboardEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type { Backend } from "../ipc/backend";
import type { DesktopWidgetState, WidgetSize } from "../ipc/types";
import { CanvasFrame } from "./CanvasFrame";
import styles from "./DesktopWidgetApp.module.css";
import { runWidgetAction, useContents } from "./useContents";
import { SIZE_COLUMNS, WidgetCard } from "./WidgetCard";

/** Width of one of the 12 columns and the gap between them, as the main process sizes windows. */
const COLUMN = 52;
const GAP = 8;

/** The window width of a size, in CSS pixels. */
export function sizeWidth(size: WidgetSize): number {
  const columns = SIZE_COLUMNS[size];
  return columns * COLUMN + (columns - 1) * GAP;
}

/** The size among `sizes` whose width is nearest to `width`. */
export function nearestSize(sizes: WidgetSize[], width: number): WidgetSize | null {
  let best: WidgetSize | null = null;
  for (const size of sizes) {
    if (best === null || Math.abs(sizeWidth(size) - width) < Math.abs(sizeWidth(best) - width))
      best = size;
  }
  return best;
}

export interface DesktopWidgetAppProps {
  backend: Backend;
  /** The placement this window shows. */
  instance: string;
}

/**
 * A desktop widget's window (EXT-5): the widget, filling a borderless transparent window.
 * Dragging it moves the window (the main process snaps it to the grid once it rests);
 * the corner handle resizes it to the widget's sizes; the toolbar that appears on hover locks
 * it (the pointer then goes through to the desktop), moves it between the desktop and the
 * normal windows, and takes it off the desktop.
 */
export function DesktopWidgetApp({ backend, instance }: DesktopWidgetAppProps) {
  const [state, setState] = useState<DesktopWidgetState | null | undefined>(undefined);
  const [preview, setPreview] = useState<WidgetSize | null>(null);
  const resizing = useRef<{ startX: number; width: number } | null>(null);

  const reload = useCallback(() => {
    void backend.desktopWidget(instance).then(setState);
  }, [backend, instance]);
  useEffect(reload, [reload]);

  const { contents, catalog } = useContents(backend, state ? [instance] : [], reload);
  if (state === undefined) return null;
  if (state === null)
    return <div className={styles.gone}>This widget is no longer on the desktop</div>;

  const { placement, locked, level } = state;
  const info = catalog.find((candidate) => candidate.id === placement.widget);
  const title = info?.title ?? "Widget";
  const content = contents.get(instance) ?? null;
  const size = preview ?? placement.size;

  const startDrag = (event: PointerEvent<HTMLElement>) => {
    if (locked || event.button !== 0) return;
    if ((event.target as HTMLElement).closest("button, iframe, [data-resize]")) return;
    void backend.dragDesktopWidget(instance);
  };

  const startResize = (event: PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    resizing.current = { startX: event.clientX, width: sizeWidth(placement.size) };
  };
  const moveResize = (event: PointerEvent<HTMLDivElement>) => {
    const start = resizing.current;
    if (!start) return;
    setPreview(
      nearestSize(info?.sizes ?? [placement.size], start.width + event.clientX - start.startX),
    );
  };
  const endResize = () => {
    resizing.current = null;
    if (preview && preview !== placement.size)
      void backend.updateDesktopWidget(instance, { size: preview, level: null, locked: null });
    setPreview(null);
  };
  // The keyboard's way to resize: arrows step through the widget's sizes, Home and End jump
  // to the smallest and largest.
  const sizes = [...(info?.sizes ?? [placement.size])].sort(
    (a, b) => SIZE_COLUMNS[a] - SIZE_COLUMNS[b],
  );
  const resizeByKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const at = sizes.indexOf(placement.size);
    const next =
      event.key === "ArrowRight" || event.key === "ArrowUp"
        ? sizes[at + 1]
        : event.key === "ArrowLeft" || event.key === "ArrowDown"
          ? sizes[at - 1]
          : event.key === "Home"
            ? sizes[0]
            : event.key === "End"
              ? sizes.at(-1)
              : undefined;
    if (!["ArrowRight", "ArrowUp", "ArrowLeft", "ArrowDown", "Home", "End"].includes(event.key))
      return;
    event.preventDefault();
    if (next && next !== placement.size)
      void backend.updateDesktopWidget(instance, { size: next, level: null, locked: null });
  };

  return (
    <main
      className={styles.window}
      aria-label={`${title} widget`}
      data-locked={locked || undefined}
      data-resizing={preview ? size : undefined}
      onPointerDown={startDrag}
    >
      <h1 className="visually-hidden">{`${title} widget`}</h1>
      <div className={styles.card} style={{ width: sizeWidth(size) }}>
        <WidgetCard
          id={`${instance}-card`}
          title={title}
          size={size}
          content={content}
          iconUrl={backend.iconUrl}
          onAction={(row, action) => void runWidgetAction(backend, instance, row, action)}
          renderCanvas={(path, frameTitle) => (
            <CanvasFrame
              instance={instance}
              url={backend.canvasUrl(path)}
              title={frameTitle}
              size={size}
              visible
              call={backend.canvasCall}
            />
          )}
        />
      </div>
      {locked ? null : (
        <>
          <div className={styles.toolbar}>
            <button
              type="button"
              aria-pressed={level === "desktop"}
              title={level === "desktop" ? "Show among the windows" : "Keep on the desktop"}
              onClick={() =>
                void backend.updateDesktopWidget(instance, {
                  level: level === "desktop" ? "normal" : "desktop",
                  locked: null,
                  size: null,
                })
              }
            >
              {level === "desktop" ? "Desktop" : "Window"}
            </button>
            <button
              type="button"
              title="Lock: clicks go through to the desktop"
              onClick={() =>
                void backend.updateDesktopWidget(instance, {
                  locked: true,
                  level: null,
                  size: null,
                })
              }
            >
              Lock
            </button>
            <button
              type="button"
              aria-label={`Remove ${title} from the desktop`}
              onClick={() => void backend.removeWidget(instance)}
            >
              ×
            </button>
          </div>
          {(info?.sizes.length ?? 0) > 1 ? (
            <div
              className={styles.resize}
              data-resize
              role="slider"
              tabIndex={0}
              aria-label={`Size of ${title}`}
              aria-valuetext={size}
              aria-valuenow={SIZE_COLUMNS[size]}
              aria-valuemin={SIZE_COLUMNS[sizes[0] ?? size]}
              aria-valuemax={SIZE_COLUMNS[sizes.at(-1) ?? size]}
              onKeyDown={resizeByKey}
              onPointerDown={startResize}
              onPointerMove={moveResize}
              onPointerUp={endResize}
              onPointerCancel={endResize}
            />
          ) : null}
        </>
      )}
    </main>
  );
}
