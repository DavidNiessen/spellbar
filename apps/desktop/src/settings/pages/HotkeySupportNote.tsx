import { useEffect, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, Path } from "../controls";
import type { HotkeySupport } from "../types";
import styles from "./pages.module.css";

/** How global hotkeys reach the app, once the backend says. */
export function useHotkeySupport(): HotkeySupport | null {
  const { backend } = useSettings();
  const [support, setSupport] = useState<HotkeySupport | null>(null);
  useEffect(() => {
    let cancelled = false;
    backend
      .hotkeySupport()
      .then((found) => {
        if (!cancelled) setSupport(found);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [backend]);
  return support;
}

/**
 * What Wayland changes about global hotkeys (BAR-1): the desktop binds them through its
 * global shortcuts portal and may ask first, or, without the portal, a desktop shortcut that
 * runs `spellbar toggle` takes the hotkey's place. Nothing on other systems.
 */
export function HotkeySupportNote() {
  const { backend } = useSettings();
  const support = useHotkeySupport();
  const [problem, setProblem] = useState<string | null>(null);
  if (support === "portal") {
    return (
      <span className={styles.hotkeyNote}>
        Your desktop binds {PRODUCT_NAME}'s hotkeys: it may ask you to confirm them, and its
        keyboard settings can change them.{" "}
        <Button
          variant="quiet"
          className={styles.launchButton}
          onClick={() =>
            void backend
              .configureDesktopHotkeys()
              .then(() => setProblem(null))
              .catch((error: unknown) => setProblem(errorMessage(error)))
          }
        >
          Desktop Shortcut Settings…
        </Button>
        {problem && <span role="alert"> {problem}</span>}
      </span>
    );
  }
  if (support === "unavailable") {
    return (
      <span className={styles.hotkeyNote} role="note">
        Your desktop does not let apps register global hotkeys. Add a shortcut in its keyboard
        settings that runs <Path>spellbar toggle</Path>; item hotkeys need the same.
      </span>
    );
  }
  return null;
}
