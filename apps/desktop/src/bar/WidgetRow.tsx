import { useLayoutEffect, useRef } from "react";
import type { ActionSpec, Icon, WidgetContent, WidgetInfo, WidgetPlacement } from "../ipc/types";
import { CanvasFrame } from "../widgets/CanvasFrame";
import { SIZE_COLUMNS, WidgetCard } from "../widgets/WidgetCard";
import styles from "./WidgetRow.module.css";

export interface WidgetRowProps {
  id: string;
  row: WidgetPlacement[];
  catalog: WidgetInfo[];
  contents: ReadonlyMap<string, WidgetContent>;
  /** The selected widget; `row.length` is the Edit tile; `null` while the results have the keyboard. */
  selected: number | null;
  iconUrl(icon: Icon, size: number): string | null;
  onSelect(index: number): void;
  /** Runs an action of a widget (`row` `""` for the card itself). */
  onAction(instance: string, row: string, action: ActionSpec): void;
  onCustomize(): void;
  /** URL of a canvas widget's frame. */
  canvasUrl(path: string): string;
  /** Answers a canvas widget's bridge. */
  canvasCall(instance: string, method: string, params: unknown): Promise<unknown>;
}

/** DOM id of a widget of the row, for `aria-activedescendant`. */
export function widgetOptionId(rowId: string, index: number): string {
  return `${rowId}-widget-${index}`;
}

/** The title of a placed widget, from the catalog. */
export function widgetTitle(catalog: WidgetInfo[], widget: string): string {
  return catalog.find((info) => info.id === widget)?.title ?? "Widget";
}

/**
 * The bar's widget row (BAR-5, EXT-5): a 12-column row above the results while nothing is
 * typed, scrolling sideways when it holds more. ↑ from the first result enters it.
 */
export function WidgetRow({
  id,
  row,
  catalog,
  contents,
  selected,
  iconUrl,
  onSelect,
  onAction,
  onCustomize,
  canvasUrl,
  canvasCall,
}: WidgetRowProps) {
  const rowRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (selected === null) return;
    rowRef.current
      ?.querySelector(`#${CSS.escape(widgetOptionId(id, selected))}`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [id, selected]);

  return (
    <div
      ref={rowRef}
      id={id}
      className={styles.row}
      role="listbox"
      aria-label="Widgets"
      aria-orientation="horizontal"
      data-active={selected !== null || undefined}
    >
      {row.map((placement, index) => {
        const content = contents.get(placement.instance) ?? null;
        const title = widgetTitle(catalog, placement.widget);
        return (
          // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the search field that owns this listbox (aria-activedescendant pattern).
          <div
            key={placement.instance}
            id={widgetOptionId(id, index)}
            role="option"
            tabIndex={-1}
            aria-selected={selected === index}
            aria-label={content?.title ?? title}
            className={styles.slot}
            style={{ gridColumn: `span ${SIZE_COLUMNS[placement.size]}` }}
            onPointerMove={() => onSelect(index)}
            onClick={() => {
              const action = content?.actions[0];
              if (action) onAction(placement.instance, "", action);
            }}
          >
            <WidgetCard
              id={`${placement.instance}-card`}
              title={title}
              size={placement.size}
              content={content}
              selected={selected === index}
              iconUrl={iconUrl}
              onAction={(rowId, action) => onAction(placement.instance, rowId, action)}
              renderCanvas={(path, frameTitle) => (
                <CanvasFrame
                  instance={placement.instance}
                  url={canvasUrl(path)}
                  title={frameTitle}
                  size={placement.size}
                  visible
                  call={canvasCall}
                />
              )}
            />
          </div>
        );
      })}
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the search field (aria-activedescendant pattern). */}
      <div
        id={widgetOptionId(id, row.length)}
        role="option"
        tabIndex={-1}
        aria-selected={selected === row.length}
        className={styles.edit}
        data-selected={selected === row.length || undefined}
        onPointerMove={() => onSelect(row.length)}
        onClick={onCustomize}
      >
        Edit
      </div>
    </div>
  );
}
