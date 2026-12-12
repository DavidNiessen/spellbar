import { Search } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { ItemIcon } from "../bar/ItemIcon";
import { useSettings } from "./context";
import { Button } from "./controls";
import styles from "./pages/pages.module.css";
import type { AppChoice } from "./types";

/** Picks an installed application: a filter field over the list, arrows and Enter. */
export function AppPicker({
  title,
  confirmLabel,
  excluded = [],
  onPick,
  onCancel,
}: {
  title: string;
  confirmLabel: string;
  /** Values not offered, such as those already in a list. */
  excluded?: readonly string[];
  onPick(app: string): void;
  onCancel(): void;
}) {
  const { backend } = useSettings();
  const [apps, setApps] = useState<AppChoice[] | null>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const titleId = useId();
  const listId = useId();
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    backend
      .installedApps()
      .then(setApps)
      .catch(() => setApps([]));
    input.current?.focus();
  }, [backend]);

  const shown = useMemo(() => {
    const folded = query.trim().toLowerCase();
    return (apps ?? []).filter(
      (app) => !excluded.includes(app.value) && app.name.toLowerCase().includes(folded),
    );
  }, [apps, excluded, query]);

  const pickSelected = () => {
    const app = shown[selected];
    if (app) onPick(app.value);
  };

  return (
    <div className={styles.scrim}>
      {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: Escape closes the dialog. */}
      <div
        className={styles.picker}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onCancel();
          }
        }}
      >
        <h2 id={titleId} className={styles.pickerTitle}>
          {title}
        </h2>
        <label className={styles.filter}>
          <Search size={15} aria-hidden="true" />
          <input
            ref={input}
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={shown[selected] ? `${listId}-${selected}` : undefined}
            aria-label="Filter applications"
            placeholder="Filter applications"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setSelected(0);
            }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                const step = event.key === "ArrowDown" ? 1 : -1;
                setSelected((index) => Math.max(0, Math.min(shown.length - 1, index + step)));
              } else if (event.key === "Enter") {
                event.preventDefault();
                pickSelected();
              }
            }}
          />
        </label>
        <div id={listId} role="listbox" aria-label="Applications" className={styles.pickerList}>
          {apps === null && <p className={styles.hint}>Loading applications…</p>}
          {shown.map((app, index) => (
            // biome-ignore lint/a11y/useFocusableInteractive: the filter field moves through the options (aria-activedescendant).
            // biome-ignore lint/a11y/useKeyWithClickEvents: arrows and Enter in the filter field pick an option.
            <div
              key={app.value}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === selected}
              className={styles.pickerOption}
              onMouseMove={() => setSelected(index)}
              onClick={() => onPick(app.value)}
            >
              <ItemIcon icon={app.icon} kind="application" iconUrl={backend.iconUrl} size={20} />
              {app.name}
            </div>
          ))}
          {apps !== null && !shown.length && <p className={styles.hint}>No applications match.</p>}
        </div>
        <div className={styles.pickerButtons}>
          <Button onClick={onCancel}>Cancel</Button>
          <Button variant="primary" onClick={pickSelected} disabled={!shown[selected]}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
