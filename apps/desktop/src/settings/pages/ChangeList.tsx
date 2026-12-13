import type { FileChange, FileChangeKind } from "../types";
import styles from "./SyncPage.module.css";

const KIND_TEXT: Record<FileChangeKind, string> = {
  added: "New",
  removed: "Deleted",
  modified: "Changed",
};

/** "+3 −1", or what happens to a file that is not text. */
function counts(change: FileChange): string {
  if (change.preview === null) return change.kind === "modified" ? "not text" : "";
  return `+${change.added} −${change.removed}`;
}

/** A diff preview: each line colored by whether it is added, removed or context. */
export function DiffPreview({ text }: { text: string }) {
  return (
    <pre className={styles.diff}>
      {text
        .replace(/\n$/, "")
        .split("\n")
        .map((line, index) => (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: lines of a fixed text, never reordered.
            key={index}
            className={styles.diffLine}
            data-op={
              line.startsWith("@@")
                ? "hunk"
                : line.startsWith("+")
                  ? "add"
                  : line.startsWith("-")
                    ? "remove"
                    : undefined
            }
          >
            {line || " "}
          </span>
        ))}
    </pre>
  );
}

/**
 * Files and how each would change, with the changed lines a click away. With `selected`, each
 * file has a checkbox, so only some of them are taken.
 */
export function ChangeList({
  changes,
  selected,
  onToggle,
  empty = "Nothing would change.",
}: {
  changes: FileChange[];
  selected?: ReadonlySet<string>;
  onToggle?(path: string, on: boolean): void;
  empty?: string;
}) {
  if (changes.length === 0) return <p className={styles.quiet}>{empty}</p>;
  return (
    <ul className={styles.changes} aria-label="Changes">
      {changes.map((change) => (
        <li key={change.path} className={styles.change}>
          <details>
            <summary className={styles.changeSummary}>
              {selected && onToggle ? (
                <input
                  type="checkbox"
                  aria-label={`Include ${change.path}`}
                  checked={selected.has(change.path)}
                  onChange={(event) => onToggle(change.path, event.target.checked)}
                  onClick={(event) => event.stopPropagation()}
                />
              ) : null}
              <span className={styles.changePath}>{change.path}</span>
              <span className={styles.changeKind} data-kind={change.kind}>
                {KIND_TEXT[change.kind]}
              </span>
              <span className={styles.changeCounts}>{counts(change)}</span>
            </summary>
            {change.preview !== null ? (
              <DiffPreview text={change.preview} />
            ) : (
              <p className={styles.quiet}>This file is not text, so it is replaced as a whole.</p>
            )}
          </details>
        </li>
      ))}
    </ul>
  );
}
