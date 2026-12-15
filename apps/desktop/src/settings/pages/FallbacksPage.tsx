import { ArrowDown, ArrowUp, GripVertical, X } from "lucide-react";
import {
  type DragEvent,
  type KeyboardEvent,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, rowAnchor, Section, Select, Switch } from "../controls";
import type { FallbackList, FallbackRow } from "../types";
import styles from "./pages.module.css";

/** `list` with the entry at `from` moved to `to`. */
export function move<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  const [entry] = next.splice(from, 1);
  if (entry === undefined) return next;
  next.splice(Math.max(0, Math.min(to, next.length)), 0, entry);
  return next;
}

/**
 * Fallback commands (BAR-7): what root search offers to do with the query when nothing
 * matches, in order. Reorder by dragging or with Alt+↑ / Alt+↓; the order and the ones
 * turned off are saved in settings.toml.
 */
export function FallbacksPage() {
  const { backend, settings, update, problem } = useSettings();
  const [list, setList] = useState<FallbackList | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const [dragging, setDragging] = useState<number | null>(null);
  const helpId = useId();
  const rows = useRef<(HTMLLIElement | null)[]>([]);
  const focusAfter = useRef<number | null>(null);

  const load = useCallback(() => {
    backend
      .fallbackList()
      .then(setList)
      .catch((error: unknown) => setRefused(errorMessage(error)));
  }, [backend]);
  // Reload whenever the file's fallbacks change, by this page or by hand.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the settings are the trigger.
  useEffect(load, [load, settings.fallbacks]);
  useEffect(() => backend.onCommandsChanged(load), [backend, load]);
  useEffect(() => {
    if (focusAfter.current === null) return;
    rows.current[focusAfter.current]?.focus();
    focusAfter.current = null;
  });

  const fallbacks = list?.fallbacks ?? [];

  const saveOrder = async (order: FallbackRow[]) => {
    setList((current) => (current ? { ...current, fallbacks: order } : current));
    setRefused(await update({ setting: "fallbackOrder", value: order.map((row) => row.id) }));
  };

  const reorder = (from: number, to: number) => {
    if (to < 0 || to >= fallbacks.length || from === to) return;
    const order = move(fallbacks, from, to);
    focusAfter.current = to;
    setAnnouncement(`${fallbacks[from]?.title} moved to position ${to + 1} of ${order.length}`);
    void saveOrder(order);
  };

  const setEnabled = async (row: FallbackRow, enabled: boolean) => {
    const disabled = new Set(settings.fallbacks.disabled);
    if (enabled) disabled.delete(row.id);
    else disabled.add(row.id);
    setRefused(await update({ setting: "disabledFallbacks", value: [...disabled] }));
  };

  const remove = async (index: number) => {
    const row = fallbacks[index];
    if (!row) return;
    focusAfter.current = Math.min(index, fallbacks.length - 2);
    setAnnouncement(`${row.title} removed`);
    await saveOrder(fallbacks.filter((_, at) => at !== index));
  };

  const add = async (id: string) => {
    const candidate = list?.candidates.find((row) => row.id === id);
    if (!candidate) return;
    setAnnouncement(`${candidate.title} added`);
    await saveOrder([...fallbacks, candidate]);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLLIElement>, index: number) => {
    if (event.target !== event.currentTarget) return;
    if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      reorder(index, index + (event.key === "ArrowUp" ? -1 : 1));
    } else if (!event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      event.preventDefault();
      rows.current[index + (event.key === "ArrowUp" ? -1 : 1)]?.focus();
    } else if (event.key === " ") {
      event.preventDefault();
      const row = fallbacks[index];
      if (row) void setEnabled(row, !row.enabled);
    } else if (
      (event.key === "Delete" || event.key === "Backspace") &&
      !fallbacks[index]?.builtIn
    ) {
      event.preventDefault();
      void remove(index);
    }
  };

  const onDrop = (event: DragEvent<HTMLLIElement>, index: number) => {
    event.preventDefault();
    if (dragging !== null) reorder(dragging, index);
    setDragging(null);
  };

  const fileProblem = problem("fallbacks.order") ?? problem("fallbacks.disabled");

  return (
    <div id={rowAnchor("fallbacks")}>
      <p className={styles.intro}>
        When nothing matches what you typed, root search offers these commands to use the text with,
        in this order. Press Alt+↑ or Alt+↓ on a row to move it, Space to turn it on or off.
      </p>
      {(refused ?? fileProblem) && (
        <p className={styles.error} role="alert">
          {refused ?? fileProblem}
        </p>
      )}
      <Section>
        <ol className={styles.reorderList} aria-label="Fallback commands, in order">
          {fallbacks.map((row, index) => (
            // biome-ignore lint/a11y/noNoninteractiveElementInteractions: a focusable row is moved with Alt+arrows and dragged.
            <li
              key={row.id}
              ref={(element) => {
                rows.current[index] = element;
              }}
              className={styles.reorderRow}
              // biome-ignore lint/a11y/noNoninteractiveTabindex: a focusable row is how the list is reordered from the keyboard.
              tabIndex={0}
              aria-label={`${row.title}, position ${index + 1} of ${fallbacks.length}${row.enabled ? "" : ", off"}`}
              aria-describedby={helpId}
              data-disabled={row.enabled ? undefined : true}
              data-dragging={dragging === index || undefined}
              draggable
              onDragStart={(event) => {
                setDragging(index);
                event.dataTransfer.effectAllowed = "move";
                event.dataTransfer.setData("text/plain", row.id);
              }}
              onDragOver={(event) => {
                event.preventDefault();
                event.dataTransfer.dropEffect = "move";
              }}
              onDrop={(event) => onDrop(event, index)}
              onDragEnd={() => setDragging(null)}
              onKeyDown={(event) => onKeyDown(event, index)}
            >
              <GripVertical size={16} className={styles.grip} aria-hidden="true" />
              <span className={styles.position} aria-hidden="true">
                {index + 1}
              </span>
              <ItemIcon icon={row.icon} kind="command" iconUrl={backend.iconUrl} size={20} />
              <span className={styles.nameText}>
                <span className={styles.title}>{row.title}</span>
                {row.subtitle && <span className={styles.subtitle}>{row.subtitle}</span>}
              </span>
              <span className={styles.rowButtons}>
                <Button
                  variant="quiet"
                  tabIndex={-1}
                  aria-label={`Move ${row.title} up`}
                  disabled={index === 0}
                  onClick={() => reorder(index, index - 1)}
                >
                  <ArrowUp size={14} aria-hidden="true" />
                </Button>
                <Button
                  variant="quiet"
                  tabIndex={-1}
                  aria-label={`Move ${row.title} down`}
                  disabled={index === fallbacks.length - 1}
                  onClick={() => reorder(index, index + 1)}
                >
                  <ArrowDown size={14} aria-hidden="true" />
                </Button>
                {!row.builtIn && (
                  <Button
                    variant="quiet"
                    tabIndex={-1}
                    aria-label={`Remove ${row.title}`}
                    onClick={() => void remove(index)}
                  >
                    <X size={14} aria-hidden="true" />
                  </Button>
                )}
              </span>
              <Switch
                checked={row.enabled}
                label={`Use ${row.title} as a fallback`}
                onChange={(enabled) => void setEnabled(row, enabled)}
              />
            </li>
          ))}
        </ol>
      </Section>
      <p id={helpId} className={styles.visuallyHidden}>
        Alt+Up and Alt+Down move the command. Space turns it on or off. Delete removes a command you
        added.
      </p>
      {list && list.candidates.length > 0 && (
        <div className={styles.addRow}>
          <Select
            label="Add a fallback command"
            value=""
            options={[
              { value: "", label: "Add a command…" },
              ...list.candidates.map((row) => ({
                value: row.id,
                label: row.subtitle ? `${row.title} (${row.subtitle})` : row.title,
              })),
            ]}
            onChange={(id) => void add(id)}
          />
          <span className={styles.hint}>Commands that take text first can be fallbacks.</span>
        </div>
      )}
      <p className={styles.visuallyHidden} role="status" aria-live="polite">
        {announcement}
      </p>
    </div>
  );
}
