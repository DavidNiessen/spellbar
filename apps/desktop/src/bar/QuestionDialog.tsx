import { Kbd, type Platform } from "@spellbar/ui";
import { ShieldQuestion } from "lucide-react";
import { type CSSProperties, type KeyboardEvent, useEffect, useId, useRef } from "react";
import type { PluginQuestion } from "../ipc/types";
import styles from "./ConfirmDialog.module.css";

export interface QuestionDialogProps {
  question: PluginQuestion;
  platform: Platform;
  /** The ID of the picked choice, or `null` when the user dismissed the question. */
  onAnswer(choice: string | null): void;
}

/**
 * A question a plugin asks, such as whether it may use a capability: one button per choice,
 * the last focused so ↵ picks it, Esc dismisses.
 */
export function QuestionDialog({ question, platform, onAnswer }: QuestionDialogProps) {
  const defaultRef = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const messageId = useId();
  const last = question.choices.length - 1;

  useEffect(() => {
    defaultRef.current?.focus();
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onAnswer(null);
    } else if (event.key === "Tab" || event.key === "ArrowLeft" || event.key === "ArrowRight") {
      // Keep focus inside the dialog.
      const buttons = Array.from(
        event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>("button") ?? [],
      );
      const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const back = event.key === "ArrowLeft" || (event.key === "Tab" && event.shiftKey);
      const next = buttons[(index + (back ? -1 : 1) + buttons.length) % buttons.length];
      event.preventDefault();
      next?.focus();
    }
  };

  const columns = { gridTemplateColumns: `repeat(${Math.max(1, question.choices.length)}, 1fr)` };
  return (
    <div className={styles.backdrop}>
      <div
        className={styles.dialog}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={question.message ? messageId : undefined}
      >
        <ShieldQuestion className={styles.icon} size={28} strokeWidth={1.75} aria-hidden="true" />
        <h2 id={titleId} className={styles.title}>
          {question.title}
        </h2>
        {question.message ? (
          <p id={messageId} className={styles.message}>
            {question.message}
          </p>
        ) : null}
        <div className={styles.buttons} style={columns as CSSProperties}>
          {question.choices.map((choice, index) => (
            <button
              key={choice.id}
              ref={index === last ? defaultRef : undefined}
              type="button"
              className={styles.button}
              data-primary={index === last || undefined}
              data-destructive={(index === last && choice.destructive) || undefined}
              onClick={() => onAnswer(choice.id)}
              onKeyDown={onKeyDown}
            >
              {choice.title}
              {index === last ? <Kbd shortcut="Enter" platform={platform} /> : null}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
