import { Kbd, type Platform } from "@spellbar/ui";
import { CircleAlert } from "lucide-react";
import { type KeyboardEvent, useEffect, useId, useRef } from "react";
import type { Confirmation } from "../ipc/types";
import styles from "./ConfirmDialog.module.css";

export interface ConfirmDialogProps {
  confirmation: Confirmation;
  platform: Platform;
  onConfirm(): void;
  onCancel(): void;
}

/** Asks before an action with consequences runs: ↵ confirms, Esc cancels. */
export function ConfirmDialog({ confirmation, platform, onConfirm, onCancel }: ConfirmDialogProps) {
  const confirmRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const messageId = useId();

  useEffect(() => {
    confirmRef.current?.focus();
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === "Tab") {
      // Keep focus inside the dialog: there are only the two buttons.
      const buttons = Array.from(
        dialogRef.current?.querySelectorAll<HTMLButtonElement>("button") ?? [],
      );
      const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const next = buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length];
      event.preventDefault();
      next?.focus();
    }
  };

  return (
    <div className={styles.backdrop}>
      <div
        ref={dialogRef}
        className={styles.dialog}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={confirmation.message ? messageId : undefined}
      >
        <CircleAlert
          className={styles.icon}
          data-destructive={confirmation.destructive || undefined}
          size={28}
          strokeWidth={1.75}
          aria-hidden="true"
        />
        <h2 id={titleId} className={styles.title}>
          {confirmation.title}
        </h2>
        {confirmation.message ? (
          <p id={messageId} className={styles.message}>
            {confirmation.message}
          </p>
        ) : null}
        <div className={styles.buttons}>
          <button type="button" className={styles.button} onClick={onCancel} onKeyDown={onKeyDown}>
            Cancel
            <Kbd shortcut="Escape" platform={platform} />
          </button>
          <button
            ref={confirmRef}
            type="button"
            className={styles.button}
            data-primary
            data-destructive={confirmation.destructive || undefined}
            onClick={onConfirm}
            onKeyDown={onKeyDown}
          >
            {confirmation.confirmTitle}
            <Kbd shortcut="Enter" platform={platform} />
          </button>
        </div>
      </div>
    </div>
  );
}
