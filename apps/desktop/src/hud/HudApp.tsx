import { CircleCheck } from "lucide-react";
import { useEffect, useState } from "react";
import type { Backend } from "../ipc/backend";
import styles from "./HudApp.module.css";

/** How long the message stays fully visible. */
const VISIBLE_MS = 1300;
/** Must match the fade-out duration in HudApp.module.css. */
const FADE_OUT_MS = 160;

/** The HUD window: a short confirmation pill such as "Copied to Clipboard". */
export function HudApp({ backend }: { backend: Backend }) {
  const [message, setMessage] = useState<{ text: string; id: number } | null>(null);
  const [leaving, setLeaving] = useState(false);

  useEffect(
    () =>
      backend.onHudMessage((text) => {
        setLeaving(false);
        setMessage((current) => ({ text, id: (current?.id ?? 0) + 1 }));
      }),
    [backend],
  );

  useEffect(() => {
    if (!message) return;
    const leave = setTimeout(() => setLeaving(true), VISIBLE_MS);
    const done = setTimeout(() => {
      setMessage(null);
      backend.hudDone();
    }, VISIBLE_MS + FADE_OUT_MS);
    return () => {
      clearTimeout(leave);
      clearTimeout(done);
    };
  }, [backend, message]);

  return (
    <div className={styles.window}>
      {message ? (
        <div
          key={message.id}
          className={styles.pill}
          data-leaving={leaving || undefined}
          role="status"
        >
          <CircleCheck size={16} strokeWidth={2} aria-hidden="true" />
          {message.text}
        </div>
      ) : null}
    </div>
  );
}
