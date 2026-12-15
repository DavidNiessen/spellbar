import { useCallback, useEffect, useId, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, rowAnchor, Section } from "../controls";
import type { QuickKeyRow } from "../types";
import styles from "./pages.module.css";

/**
 * Quick Keys (BAR-16): short aliases suggested for commands the user often finds by typing
 * several letters. Accepting saves the alias to commands.toml through the same checks as
 * the alias column, so a key that is taken meanwhile is refused with the owner's name.
 * Hidden while there is nothing to suggest.
 */
export function QuickKeys() {
  const { backend } = useSettings();
  const [rows, setRows] = useState<QuickKeyRow[]>([]);

  const load = useCallback(() => {
    backend
      .quickKeySuggestions()
      .then(setRows)
      .catch(() => setRows([]));
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onCommandsChanged(load);
  }, [backend, load]);

  return (
    <div id={rowAnchor("quick-keys")}>
      <Section
        title="Suggested Quick Keys"
        description="You often type several letters to find these. Give them a short alias to get there in one or two keystrokes."
      >
        {rows.length ? (
          <ul className={styles.quickKeys} aria-label="Suggested quick keys">
            {rows.map((row) => (
              <QuickKey key={row.id} row={row} onDone={load} />
            ))}
          </ul>
        ) : (
          <p className={styles.quickKeysEmpty}>
            No suggestions now. They appear for commands you often find by typing several letters.
          </p>
        )}
      </Section>
    </div>
  );
}

function QuickKey({ row, onDone }: { row: QuickKeyRow; onDone(): void }) {
  const { backend } = useSettings();
  const [alias, setAlias] = useState(row.alias);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const problemId = useId();
  const inputId = `quick-key-${row.id}`;

  const run = async (task: () => Promise<void>) => {
    setBusy(true);
    try {
      await task();
      setProblem(null);
      onDone();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const accept = () =>
    void run(async () => {
      const trimmed = alias.trim();
      if (!trimmed) throw new Error("Enter an alias");
      await backend.setAlias(row.id, trimmed);
    });
  const dismiss = () => void run(() => backend.dismissQuickKey(row.id));

  return (
    <li className={styles.quickKey}>
      <span className={styles.name}>
        <ItemIcon icon={row.icon} kind="command" iconUrl={backend.iconUrl} size={20} />
        <span className={styles.nameText}>
          <span className={styles.title}>{row.title}</span>
          <span className={styles.subtitle}>
            You usually type “{row.typed}” · picked {row.picks} times
          </span>
        </span>
      </span>
      <label className={styles.visuallyHidden} htmlFor={inputId}>
        Quick key for {row.title}
      </label>
      <input
        id={inputId}
        className={styles.alias}
        value={alias}
        spellCheck={false}
        autoComplete="off"
        aria-describedby={problem ? problemId : undefined}
        aria-invalid={problem ? true : undefined}
        onChange={(event) => setAlias(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            accept();
          }
        }}
      />
      <Button variant="primary" disabled={busy} onClick={accept}>
        Use
      </Button>
      <Button variant="quiet" disabled={busy} onClick={dismiss}>
        Dismiss
      </Button>
      {problem && (
        <p id={problemId} className={styles.quickKeyProblem} role="alert">
          {problem}
        </p>
      )}
    </li>
  );
}
