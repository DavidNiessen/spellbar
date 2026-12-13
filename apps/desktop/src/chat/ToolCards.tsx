import { Glyph } from "@spellbar/ui";
import { useEffect, useRef } from "react";
import type { ToolCard, ToolChoice, ToolRun } from "./backend";
import styles from "./ChatApp.module.css";

const STATUS: Record<ToolRun["status"], string> = {
  done: "Ran",
  failed: "Failed",
  denied: "Not allowed",
};

/** The arguments as pretty JSON, or as they came when they are not JSON. */
function pretty(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

/**
 * A tool call the model made, with its arguments and result folded away: the user can always
 * see what ran on their computer and what the model read back.
 */
export function ToolRunCard({ run, result }: { run: ToolRun; result: string }) {
  return (
    <details className={styles.toolCard} data-status={run.status}>
      <summary>
        <Glyph name={run.status === "done" ? "wrench" : "warning"} size={13} />
        <span className={styles.toolTitle}>{run.title}</span>
        {run.source && <span className={styles.toolSource}>{run.source}</span>}
        <span className={styles.toolStatus}>{STATUS[run.status]}</span>
      </summary>
      <div className={styles.toolBody}>
        <span className={styles.toolLabel}>Arguments</span>
        <pre>{pretty(run.arguments)}</pre>
        <span className={styles.toolLabel}>Result</span>
        <pre>{result}</pre>
      </div>
    </details>
  );
}

/**
 * A call waiting for the user: what runs, where it comes from, what it may reach and with
 * which arguments. Enter allows it once; stopping the answer (Escape) denies it.
 */
export function ToolApprovalCard({
  card,
  onDecide,
}: {
  card: ToolCard;
  onDecide(choice: ToolChoice): void;
}) {
  const allowRef = useRef<HTMLButtonElement>(null);
  useEffect(() => allowRef.current?.focus(), []);
  return (
    <section className={styles.toolApproval} aria-label={`Allow ${card.title}?`}>
      <div className={styles.toolApprovalHeader}>
        <Glyph name="wrench" size={14} />
        <strong>Allow “{card.title}”?</strong>
        <span className={styles.toolSource}>{card.source}</span>
      </div>
      {card.capabilities.length > 0 && (
        <ul className={styles.toolCapabilities}>
          {card.capabilities.map((capability) => (
            <li key={capability}>{capability}</li>
          ))}
        </ul>
      )}
      <pre className={styles.toolArguments}>{card.arguments}</pre>
      <div className={styles.toolButtons}>
        <button type="button" className={styles.button} onClick={() => onDecide("deny")}>
          Don’t Allow
        </button>
        <button type="button" className={styles.button} onClick={() => onDecide("alwaysAllow")}>
          Always Allow
        </button>
        <button
          ref={allowRef}
          type="button"
          className={styles.button}
          data-variant="primary"
          onClick={() => onDecide("allow")}
        >
          Allow Once
        </button>
      </div>
    </section>
  );
}
