import { Kbd, type Platform } from "@spellbar/ui";
import { CircleAlert, CircleCheck } from "lucide-react";
import type { ActionSpec, Icon } from "../ipc/types";
import styles from "./Footer.module.css";
import { ItemIcon } from "./ItemIcon";
import type { Toast } from "./useBar";

export interface FooterProps {
  platform: Platform;
  primaryAction: ActionSpec | undefined;
  /** The keys that run the primary action: ↵, or ⌘↵ in forms, where ↵ may add a line. */
  primaryShortcut?: string;
  hasActions: boolean;
  toast: Toast | null;
  /** The current view's title and icon, shown instead of the brand. */
  location: { title: string; icon: Icon } | null;
  iconUrl(icon: Icon, size: number): string | null;
  onRunPrimary(): void;
  onOpenActions(): void;
  /** Left out of the layout, while compact mode shows only the search field (BAR-11). */
  hidden?: boolean;
}

/** Bottom bar: toasts on the left, the primary action and the action panel on the right. */
export function Footer({
  platform,
  primaryAction,
  primaryShortcut = "Enter",
  hasActions,
  toast,
  location,
  iconUrl,
  onRunPrimary,
  onOpenActions,
  hidden = false,
}: FooterProps) {
  return (
    <footer className={styles.footer} hidden={hidden}>
      <div className={styles.status} role="status" aria-live="polite">
        {toast ? (
          <span className={styles.toast} data-style={toast.style}>
            {toast.style === "success" ? (
              <CircleCheck size={14} strokeWidth={2} aria-hidden="true" />
            ) : (
              <CircleAlert size={14} strokeWidth={2} aria-hidden="true" />
            )}
            {toast.message}
          </span>
        ) : location ? (
          <span className={styles.brand}>
            <ItemIcon icon={location.icon} kind="command" iconUrl={iconUrl} size={16} />
            {location.title}
          </span>
        ) : (
          <span className={styles.brand}>
            <img src={`${import.meta.env.BASE_URL}spellbar.svg`} width={16} height={16} alt="" />
            Spellbar
          </span>
        )}
      </div>
      <div className={styles.actions}>
        {primaryAction ? (
          <button type="button" className={styles.action} onClick={onRunPrimary} tabIndex={-1}>
            <span className={styles.primaryTitle}>{primaryAction.title}</span>
            <Kbd shortcut={primaryShortcut} platform={platform} />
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
