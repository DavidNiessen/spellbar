import { Fragment } from "react";
import styles from "./Highlight.module.css";

export interface HighlightProps {
  text: string;
  /** Half-open ranges of Unicode code points, sorted and non-overlapping. */
  ranges: ReadonlyArray<{ start: number; end: number }>;
}

/** Renders `text` with the matched ranges emphasised. */
export function Highlight({ text, ranges }: HighlightProps) {
  if (ranges.length === 0) return <>{text}</>;
  const chars = Array.from(text);
  const parts: { text: string; match: boolean; key: number }[] = [];
  let cursor = 0;
  for (const { start, end } of ranges) {
    if (start > cursor)
      parts.push({ text: chars.slice(cursor, start).join(""), match: false, key: cursor });
    parts.push({ text: chars.slice(start, end).join(""), match: true, key: start });
    cursor = end;
  }
  if (cursor < chars.length)
    parts.push({ text: chars.slice(cursor).join(""), match: false, key: cursor });
  return (
    <>
      {parts.map((part) =>
        part.match ? (
          <mark key={part.key} className={styles.match}>
            {part.text}
          </mark>
        ) : (
          <Fragment key={part.key}>{part.text}</Fragment>
        ),
      )}
    </>
  );
}
