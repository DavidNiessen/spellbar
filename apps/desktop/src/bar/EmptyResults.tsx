import { SearchX } from "lucide-react";
import styles from "./EmptyResults.module.css";

/** Shown when a query has no results. */
export function EmptyResults({ query }: { query: string }) {
  return (
    <div className={styles.empty} role="status">
      <SearchX size={28} strokeWidth={1.5} aria-hidden="true" />
      <p className={styles.title}>No results for “{query.trim()}”</p>
      <p className={styles.hint}>Try a shorter query, an app name, or a calculation like 12 * 7.</p>
    </div>
  );
}
