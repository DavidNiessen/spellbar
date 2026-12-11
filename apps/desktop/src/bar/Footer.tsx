import { Kbd, type Platform } from "@glinto/ui";
import { CircleAlert } from "lucide-react";
import type { ActionSpec } from "../ipc/types";
import styles from "./Footer.module.css";
import type { Toast } from "./useBar";

export interface FooterProps {
  platform: Platform;
  primaryAction: ActionSpec | undefined;
  hasActions: boolean;
  toast: Toast | null;
  onRunPrimary(): void;
  onOpenActions(): void;
}

/** Bottom bar: toasts on the left, the primary action and the action panel on the right. */
export function Footer({
  platform,
  primaryAction,
  hasActions,
  toast,
  onRunPrimary,
  onOpenActions,
}: FooterProps) {
  return (
    <footer className={styles.footer}>
      <div className={styles.status} role="status" aria-live="polite">
        {toast ? (
          <span className={styles.toast} data-style={toast.style}>
            <CircleAlert size={14} strokeWidth={2} aria-hidden="true" />
            {toast.message}
          </span>
        ) : (
          <span className={styles.brand}>
            <img src="/glinto.svg" width={16} height={16} alt="" />
            Glinto
          </span>
        )}
      </div>
      <div className={styles.actions}>
        {primaryAction ? (
          <button type="button" className={styles.action} onClick={onRunPrimary} tabIndex={-1}>
            <span className={styles.primaryTitle}>{primaryAction.title}</span>
            <Kbd shortcut="Enter" platform={platform} />
          </button>
        ) : null}
        {hasActions ? (
          <>
            <span className={styles.divider} aria-hidden="true" />
            <button type="button" className={styles.action} onClick={onOpenActions} tabIndex={-1}>
              Actions
              <Kbd shortcut="mod+k" platform={platform} />
            </button>
          </>
        ) : null}
      </div>
    </footer>
  );
}
