import type { Platform } from "@spellbar/ui";
import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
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
  // Pointer movement selects only when the pointer really moved, not when the list scrolls
  // under a resting pointer or the window appears under it (which sends moves that go
  // nowhere): every move is compared with the last known position.
  const pointerArmed = useRef(false);
  const pointerAt = useRef<{ x: number; y: number } | null>(null);
  // A hidden bar gets no pointerleave: forget the pointer when the window loses the focus,
  // so the next show selects nothing by itself.
  useEffect(() => {
    const disarm = () => {
      pointerArmed.current = false;
      pointerAt.current = null;
    };
    window.addEventListener("blur", disarm);
    return () => window.removeEventListener("blur", disarm);
  }, []);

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
    // The first row of a section brings its header along: otherwise a list that was scrolled
    // before new results came in shows the top row without the header that names it.
    const group = element.closest('[role="group"]');
    const header = group?.firstElementChild;
    if (header instanceof HTMLElement && group?.querySelector('[role="option"]') === element) {
      const above = list.getBoundingClientRect().top - header.getBoundingClientRect().top;
      if (above > 0) list.scrollTop -= above;
    }
  }, [id, selected, rows]);

  const hover = useCallback(
    (index: number) => {
      if (pointerArmed.current) onSelect(index);
    },
    [onSelect],
  );

  // Each section is a group named by its header, so screen readers say which section an
  // option is in; options keep their flat order for `aria-activedescendant`.
  let quickKey = 0;
  const renderItem = (row: Extract<Row, { type: "item" }>) => {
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
  };
  const sections: { header: Extract<Row, { type: "header" }> | null; items: Row[] }[] = [];
  for (const row of rows) {
    if (row.type === "header") sections.push({ header: row, items: [] });
    else {
      if (sections.length === 0) sections.push({ header: null, items: [] });
      sections.at(-1)?.items.push(row);
    }
  }
  return (
    <div
      ref={listRef}
      id={id}
      role="listbox"
      aria-label={label}
      className={styles.list}
      // Capture, so each move is judged before the row under the pointer sees it: a move
      // that goes nowhere (a window shown or a list scrolled under a resting pointer) selects
      // nothing even after the pointer moved before.
      onPointerMoveCapture={(event) => {
        const last = pointerAt.current;
        pointerArmed.current =
          last !== null && (last.x !== event.screenX || last.y !== event.screenY);
        pointerAt.current = { x: event.screenX, y: event.screenY };
      }}
      onPointerLeave={() => {
        pointerArmed.current = false;
        pointerAt.current = null;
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
      {sections.map(({ header, items }) => {
        const content = items.map((row) => (row.type === "item" ? renderItem(row) : null));
        if (!header) return <Fragment key="ungrouped">{content}</Fragment>;
        const headerId = `${id}-${header.key}`;
        return (
          // biome-ignore lint/a11y/useSemanticElements: a group of options inside a listbox; a fieldset groups form controls.
          <div key={header.key} role="group" aria-labelledby={headerId}>
            <div id={headerId} className={styles.header}>
              {header.title}
            </div>
            {content}
          </div>
        );
      })}
    </div>
  );
}
