import type { Platform } from "@spellbar/ui";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { Icon } from "../ipc/types";
import { AnswerCard } from "./AnswerCard";
import type { Row } from "./model";
import styles from "./ResultList.module.css";
import { ResultRow } from "./ResultRow";
import { useEndReached } from "./useEndReached";

export interface ResultListProps {
  id: string;
  rows: Row[];
  selected: number;
  platform: Platform;
  showQuickKeys: boolean;
  /** Accessible name of the list. */
  label?: string;
  /** True while an arrow key auto-repeats: the highlight jumps instead of sliding. */
  instant: boolean;
  iconUrl(icon: Icon, size: number): string | null;
  onSelect(index: number): void;
  onRun(index: number): void;
  /** Scrolled near the end of a list that has more pages. */
  onEndReached?: (() => void) | undefined;
}

/** DOM id of a result's row, for `aria-activedescendant`. */
export function optionId(listId: string, index: number): string {
  return `${listId}-option-${index}`;
}

/** The scrollable result list with a sliding selection highlight. */
export function ResultList({
  id,
  rows,
  selected,
  platform,
  showQuickKeys,
  instant,
  label = "Results",
  iconUrl,
  onSelect,
  onRun,
  onEndReached,
}: ResultListProps) {
  const listRef = useRef<HTMLDivElement>(null);
  useEndReached(listRef, onEndReached, rows);
  const [highlight, setHighlight] = useState<{ top: number; height: number } | null>(null);
  // Pointer movement selects only after the pointer really moved, not when the list scrolls
  // under a resting pointer.
  const pointerArmed = useRef(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: re-measure whenever the rows change.
  useLayoutEffect(() => {
    const list = listRef.current;
    const element = list?.querySelector<HTMLElement>(`#${CSS.escape(optionId(id, selected))}`);
    if (!list || !element) {
      setHighlight(null);
      return;
    }
    const isAnswer = element.dataset.kind === "answer";
    setHighlight(isAnswer ? null : { top: element.offsetTop, height: element.offsetHeight });
    element.scrollIntoView({ block: "nearest" });
  }, [id, selected, rows]);

  const hover = useCallback(
    (index: number) => {
      if (pointerArmed.current) onSelect(index);
    },
    [onSelect],
  );

  let quickKey = 0;
  return (
    <div
      ref={listRef}
      id={id}
      role="listbox"
      aria-label={label}
      className={styles.list}
      onPointerMove={() => {
        pointerArmed.current = true;
      }}
      onPointerLeave={() => {
        pointerArmed.current = false;
      }}
    >
      {highlight ? (
        <div
          className={styles.highlight}
          data-instant={instant || undefined}
          style={{ transform: `translateY(${highlight.top}px)`, height: highlight.height }}
          aria-hidden="true"
        />
      ) : null}
      {rows.map((row) => {
        if (row.type === "header") {
          return (
            <div key={row.key} className={styles.header} role="presentation">
              {row.title}
            </div>
          );
        }
        const rowId = optionId(id, row.index);
        if (row.section === "answer") {
          return (
            <div key={row.key} className={styles.answer} role="presentation">
              <AnswerCard
                id={rowId}
                entry={row.entry}
                index={row.index}
                selected={row.index === selected}
                onHover={hover}
                onRun={onRun}
              />
            </div>
          );
        }
        quickKey += 1;
        return (
          <ResultRow
            key={row.key}
            id={rowId}
            entry={row.entry}
            index={row.index}
            selected={row.index === selected}
            quickKey={quickKey <= 9 ? quickKey : null}
            showQuickKey={showQuickKeys}
            platform={platform}
            iconUrl={iconUrl}
            onHover={hover}
            onRun={onRun}
          />
        );
      })}
    </div>
  );
}
