import { SearchX, Sparkles } from "lucide-react";
import styles from "./EmptyResults.module.css";

/**
 * Shown when there is nothing to list: a query without results, or the bar before anything
 * has been opened from it (it lists favorites and recent items once there are some).
 */
export function EmptyResults({ query }: { query: string }) {
  const trimmed = query.trim();
  if (!trimmed) {
    return (
      <div className={styles.empty} role="status">
        <Sparkles size={28} strokeWidth={1.5} aria-hidden="true" />
        <p className={styles.title}>Welcome to Glinto</p>
        <p className={styles.hint}>
          Search for an app, or type a calculation like 12 * 7. What you open shows up here.
        </p>
      </div>
    );
  }
  return (
    <div className={styles.empty} role="status">
      <SearchX size={28} strokeWidth={1.5} aria-hidden="true" />
      <p className={styles.title}>No results for “{trimmed}”</p>
      <p className={styles.hint}>Try a shorter query, an app name, or a calculation like 12 * 7.</p>
    </div>
  );
}
