import { AlarmClock } from "lucide-react";
import { useEffect, useState } from "react";
import type { Backend } from "../ipc/backend";
import type { Alert } from "../ipc/types";
import { Button } from "../settings/controls";
import styles from "./AlertApp.module.css";

/** The time of day an alert was shown, such as "14:32". */
function shownAt(alert: Alert): string | null {
  if (alert.shownAtMs === null) return null;
  return new Date(alert.shownAtMs).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/**
 * The alert window: what a notification would have said, when the system cannot show
 * notifications, such as a timer that ended. Each alert stays until dismissed; Escape
 * dismisses the newest.
 */
export function AlertApp({ backend }: { backend: Backend }) {
  const [alerts, setAlerts] = useState<Alert[]>([]);

  useEffect(() => backend.onAlertsChanged(setAlerts), [backend]);

  useEffect(() => {
    const newest = alerts[0];
    if (!newest) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void backend.alertDismiss(newest.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [alerts, backend]);

  return (
    <div className={styles.window}>
      <ul className={styles.list}>
        {alerts.map((alert) => {
          const time = shownAt(alert);
          const titleId = `alert-${alert.id}-title`;
          return (
            <li key={alert.id} className={styles.item}>
              <div
                className={styles.card}
                role="alert"
                aria-labelledby={titleId}
                data-single={alert.action ? undefined : ""}
              >
                <span className={styles.icon} aria-hidden="true">
                  <AlarmClock size={18} strokeWidth={2} />
                </span>
                <div className={styles.text}>
                  <div className={styles.heading}>
                    <span id={titleId} className={styles.title}>
                      {alert.title}
                    </span>
                    {time && <time className={styles.time}>{time}</time>}
                  </div>
                  <p className={styles.body}>{alert.body}</p>
                </div>
                <div className={styles.actions}>
                  {alert.action && (
                    <Button onClick={() => backend.alertPerform(alert.id)}>{alert.action}</Button>
                  )}
                  <Button variant="primary" onClick={() => backend.alertDismiss(alert.id)}>
                    Dismiss
                  </Button>
                </div>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
