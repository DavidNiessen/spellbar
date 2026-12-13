import { Glyph } from "@spellbar/ui";
import { SearchX, Sparkles } from "lucide-react";
import type { EmptyView } from "../ipc/types";
import styles from "./EmptyResults.module.css";

/** What a view shows when it has nothing to list: its own empty view, or a generic one. */
export function ViewEmpty({ query, empty }: { query: string; empty: EmptyView | null }) {
  const trimmed = query.trim();
  const glyph = empty?.icon.type === "glyph" ? empty.icon.name : trimmed ? "search" : "sparkles";
  return (
    <div className={styles.empty} role="status">
      {empty?.icon.type === "emoji" ? (
        <span className={styles.emoji} aria-hidden="true">
          {empty.icon.emoji}
        </span>
      ) : (
        <Glyph name={glyph} size={28} />
      )}
      <p className={styles.title}>
        {empty?.title ?? (trimmed ? `No results for “${trimmed}”` : "Nothing here yet")}
      </p>
      {empty?.description ? <p className={styles.hint}>{empty.description}</p> : null}
    </div>
  );
}

/**
 * Shown when there is nothing to list: a query without results, or the bar before anything
 * has been opened from it (it lists favorites and recent items once there are some).
 */
export function EmptyResults({ query, scope }: { query: string; scope?: string | null }) {
  const trimmed = query.trim();
  // "No results" for a query is announced by the bar with the result count, so only the
  // states without a query are status messages of their own.
  if (scope) {
    return (
      <div className={styles.empty} role={trimmed ? undefined : "status"}>
        {trimmed ? (
          <SearchX size={28} strokeWidth={1.5} aria-hidden="true" />
        ) : (
          <Sparkles size={28} strokeWidth={1.5} aria-hidden="true" />
        )}
        <p className={styles.title}>
          {trimmed ? `No results for “${trimmed}” in ${scope}` : `Search ${scope}`}
        </p>
        <p className={styles.hint}>
          {trimmed
            ? "Try a shorter query, or press Escape to search everything."
            : "Type to search. Backspace or Escape searches everything again."}
        </p>
      </div>
    );
  }
  if (!trimmed) {
    return (
      <div className={styles.empty} role="status">
        <Sparkles size={28} strokeWidth={1.5} aria-hidden="true" />
        <p className={styles.title}>Welcome to Spellbar</p>
        <p className={styles.hint}>
          Search for an app, or type a calculation like 12 * 7. What you open shows up here.
        </p>
      </div>
    );
  }
  return (
    <div className={styles.empty}>
      <SearchX size={28} strokeWidth={1.5} aria-hidden="true" />
      <p className={styles.title}>No results for “{trimmed}”</p>
      <p className={styles.hint}>Try a shorter query, an app name, or a calculation like 12 * 7.</p>
    </div>
  );
}
