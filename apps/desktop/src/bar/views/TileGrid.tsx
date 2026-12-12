import { Glyph } from "@spellbar/ui";
import { type CSSProperties, memo, useLayoutEffect, useRef } from "react";
import type { GridContent, GridItem, GridView, Icon } from "../../ipc/types";
import { ItemIcon } from "../ItemIcon";
import { optionId } from "../ResultList";
import { useEndReached } from "../useEndReached";
import styles from "./TileGrid.module.css";

export interface TileGridProps {
  id: string;
  view: GridView;
  selected: number;
  iconUrl(icon: Icon, size: number): string | null;
  onSelect(index: number): void;
  onRun(index: number): void;
  /** Scrolled near the end of a grid that has more pages. */
  onEndReached?: (() => void) | undefined;
}

/** A grid view: tiles in sections, `columns` per line. */
export function TileGrid({
  id,
  view,
  selected,
  iconUrl,
  onSelect,
  onRun,
  onEndReached,
}: TileGridProps) {
  const listRef = useRef<HTMLDivElement>(null);
  useEndReached(listRef, onEndReached, view);
  const pointerArmed = useRef(false);
  const columns = Math.max(2, Math.min(12, view.columns));

  // biome-ignore lint/correctness/useExhaustiveDependencies: scroll whenever the tiles change too.
  useLayoutEffect(() => {
    listRef.current
      ?.querySelector<HTMLElement>(`#${CSS.escape(optionId(id, selected))}`)
      ?.scrollIntoView({ block: "nearest" });
  }, [id, selected, view]);

  let index = 0;
  return (
    <div
      ref={listRef}
      id={id}
      role="listbox"
      aria-label="Results"
      className={styles.grid}
      style={{ "--columns": columns } as CSSProperties}
      onPointerMove={() => {
        pointerArmed.current = true;
      }}
      onPointerLeave={() => {
        pointerArmed.current = false;
      }}
    >
      {view.sections.map((section, sectionIndex) => {
        if (section.items.length === 0) return null;
        const first = index;
        index += section.items.length;
        return (
          <section
            key={section.items[0]?.id ?? sectionIndex}
            className={styles.section}
            aria-label={section.title ?? undefined}
          >
            {section.title ? (
              <div className={styles.header} role="presentation">
                {section.title}
              </div>
            ) : null}
            <div className={styles.tiles} role="presentation">
              {section.items.map((item, offset) => (
                <Tile
                  key={item.id}
                  id={optionId(id, first + offset)}
                  item={item}
                  index={first + offset}
                  selected={first + offset === selected}
                  iconUrl={iconUrl}
                  onHover={(at) => {
                    if (pointerArmed.current) onSelect(at);
                  }}
                  onRun={onRun}
                />
              ))}
            </div>
          </section>
        );
      })}
    </div>
  );
}

interface TileProps {
  id: string;
  item: GridItem;
  index: number;
  selected: boolean;
  iconUrl(icon: Icon, size: number): string | null;
  onHover(index: number): void;
  onRun(index: number): void;
}

const Tile = memo(function Tile({ id, item, index, selected, iconUrl, onHover, onRun }: TileProps) {
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the combobox that owns this listbox (aria-activedescendant pattern).
    <div
      id={id}
      role="option"
      tabIndex={-1}
      aria-selected={selected}
      aria-label={item.subtitle ? `${item.title}, ${item.subtitle}` : item.title}
      className={styles.tile}
      data-selected={selected || undefined}
      onPointerMove={() => onHover(index)}
      onClick={() => onRun(index)}
    >
      <div className={styles.content} data-type={item.content.type}>
        <TileContent content={item.content} iconUrl={iconUrl} />
      </div>
      <span className={styles.title} aria-hidden="true">
        {item.title}
      </span>
    </div>
  );
});

function TileContent({
  content,
  iconUrl,
}: {
  content: GridContent;
  iconUrl(icon: Icon, size: number): string | null;
}) {
  switch (content.type) {
    case "text":
      return <span className={styles.text}>{content.text}</span>;
    case "color":
      return <span className={styles.swatch} style={{ background: content.color }} />;
    case "icon":
      return <ItemIcon icon={content.icon} kind="other" iconUrl={iconUrl} size={40} />;
    default:
      return <Glyph name="help" size={24} />;
  }
}
