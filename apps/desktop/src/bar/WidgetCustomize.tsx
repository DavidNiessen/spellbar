import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { errorMessage } from "../ipc/backend";
import type { Icon, WidgetContent, WidgetInfo, WidgetPlacement, WidgetSize } from "../ipc/types";
import { SIZE_COLUMNS, WidgetCard } from "../widgets/WidgetCard";
import { ItemIcon } from "./ItemIcon";
import styles from "./WidgetCustomize.module.css";
import { widgetTitle } from "./WidgetRow";

/** Most widgets the row holds, as the main process allows. */
export const MAX_ROW = 12;

const SIZE_NAMES: Record<WidgetSize, string> = { small: "Small", medium: "Medium", large: "Large" };

export interface WidgetCustomizeProps {
  row: WidgetPlacement[];
  catalog: WidgetInfo[];
  contents: ReadonlyMap<string, WidgetContent>;
  iconUrl(icon: Icon, size: number): string | null;
  /** Saves the new row; rejects with what is wrong with it. */
  onSave(row: WidgetPlacement[]): Promise<void>;
  onCancel(): void;
  /** Places a copy of a saved placement on the desktop or in the dock. */
  onCopy(instance: string, surface: "desktop" | "dock"): Promise<void>;
}

type Zone = "row" | "gallery";

/**
 * Customize mode for the widget row: add widgets from the gallery, remove, reorder and resize
 * them. Keyboard: ← → choose, ↑ ↓ switch between the row and the gallery, ⌥← ⌥→ move the
 * chosen widget, S changes its size, ⌫ removes it, ↵ adds the chosen gallery widget or saves,
 * Esc cancels.
 */
export function WidgetCustomize({
  row,
  catalog,
  contents,
  iconUrl,
  onSave,
  onCancel,
  onCopy,
}: WidgetCustomizeProps) {
  const [draft, setDraft] = useState<WidgetPlacement[]>(row);
  const [zone, setZone] = useState<Zone>(row.length ? "row" : "gallery");
  const [index, setIndex] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const helpId = useId();

  useEffect(() => rootRef.current?.focus(), []);

  const count = zone === "row" ? draft.length : catalog.length;
  const current = Math.min(index, Math.max(0, count - 1));
  const full = draft.length >= MAX_ROW;

  const change = (next: WidgetPlacement[]) => {
    setError(null);
    setDraft(next);
  };

  const add = (info: WidgetInfo) => {
    if (full) {
      setError(`The widget row holds at most ${MAX_ROW} widgets`);
      return;
    }
    const size = info.sizes[0] ?? "small";
    change([...draft, { instance: "", widget: info.id, size }]);
  };

  const remove = (at: number) => {
    change(draft.filter((_, position) => position !== at));
    setIndex(Math.max(0, at - 1));
  };

  const moveBy = (at: number, delta: number) => {
    const target = at + delta;
    if (target < 0 || target >= draft.length) return;
    const next = [...draft];
    const [moved] = next.splice(at, 1);
    if (moved) next.splice(target, 0, moved);
    change(next);
    setIndex(target);
  };

  const resize = (at: number) => {
    const placement = draft[at];
    if (!placement) return;
    const sizes = catalog.find((info) => info.id === placement.widget)?.sizes ?? [placement.size];
    const next = sizes[(sizes.indexOf(placement.size) + 1) % sizes.length] ?? placement.size;
    change(draft.map((item, position) => (position === at ? { ...item, size: next } : item)));
  };

  const chosenPlacement = zone === "row" ? draft[current] : undefined;
  const copy = async (surface: "desktop" | "dock") => {
    const placement = chosenPlacement;
    if (!placement) return;
    if (!placement.instance) {
      setError("Save the row first, then pin the new widget");
      return;
    }
    try {
      await onCopy(placement.instance, surface);
      const title = widgetTitle(catalog, placement.widget);
      setError(null);
      setNotice(surface === "desktop" ? `${title} is on the desktop` : `${title} is in the dock`);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  };

  const save = async () => {
    if (saving) return;
    setSaving(true);
    try {
      await onSave(draft);
    } catch (failure) {
      setError(errorMessage(failure));
      setSaving(false);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target instanceof HTMLButtonElement && (event.key === "Enter" || event.key === " "))
      return;
    const moveKey = event.altKey || event.metaKey || event.ctrlKey;
    let handled = true;
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowRight": {
        const delta = event.key === "ArrowLeft" ? -1 : 1;
        if (zone === "row" && moveKey) moveBy(current, delta);
        else setIndex(Math.min(Math.max(0, current + delta), Math.max(0, count - 1)));
        break;
      }
      // Switching between the row and the gallery starts at the first widget; within one,
      // the choice stays where it is.
      case "ArrowUp":
        if (zone !== "row") {
          setZone("row");
          setIndex(0);
        }
        break;
      case "ArrowDown":
        if (zone !== "gallery") {
          setZone("gallery");
          setIndex(0);
        }
        break;
      case "Backspace":
      case "Delete":
        if (zone === "row" && draft.length) remove(current);
        break;
      case "s":
      case "S":
        if (zone === "row") resize(current);
        break;
      case "d":
      case "D":
        void copy("desktop");
        break;
      case "k":
      case "K":
        if (moveKey) handled = false;
        else void copy("dock");
        break;
      case "Enter": {
        const info = catalog[current];
        if (zone === "gallery" && info && !(event.metaKey || event.ctrlKey)) add(info);
        else void save();
        break;
      }
      case "Escape":
        onCancel();
        break;
      default:
        handled = false;
    }
    if (handled) {
      event.preventDefault();
      event.stopPropagation();
    }
  };

  return (
    <div
      ref={rootRef}
      className={styles.customize}
      tabIndex={0}
      role="listbox"
      aria-label="Customize widgets"
      aria-describedby={helpId}
      aria-activedescendant={count ? `${helpId}-${zone}-${current}` : undefined}
      onKeyDown={onKeyDown}
    >
      <div className={styles.heading}>
        <span>Widget Row</span>
        <span className={styles.hint} id={helpId}>
          ← → choose · ⌥← ⌥→ move · S size · ⌫ remove · D desktop · K dock · ↓ gallery
        </span>
      </div>
      <div className={styles.row} data-zone-active={zone === "row" || undefined}>
        {draft.length ? (
          draft.map((placement, position) => {
            const title = widgetTitle(catalog, placement.widget);
            const chosen = zone === "row" && position === current;
            return (
              <div
                // Unsaved placements have no ID yet; their widget and position tell them apart.
                key={placement.instance || `${placement.widget}-${position}`}
                id={`${helpId}-row-${position}`}
                role="option"
                tabIndex={-1}
                aria-selected={chosen}
                aria-label={`${title}, ${SIZE_NAMES[placement.size]}`}
                className={styles.slot}
                data-chosen={chosen || undefined}
                data-testid="customize-slot"
                style={{ gridColumn: `span ${SIZE_COLUMNS[placement.size]}` }}
                onPointerDown={() => {
                  setZone("row");
                  setIndex(position);
                }}
              >
                <WidgetCard
                  id={`customize-${position}`}
                  title={title}
                  size={placement.size}
                  content={contents.get(placement.instance) ?? null}
                  pending={placement.instance ? undefined : "Shows once you press Done"}
                  selected={chosen}
                  iconUrl={iconUrl}
                />
                <div className={styles.tools}>
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={`Move ${title} left`}
                    onClick={() => moveBy(position, -1)}
                  >
                    ‹
                  </button>
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={`Size of ${title}: ${SIZE_NAMES[placement.size]}`}
                    onClick={() => resize(position)}
                  >
                    {SIZE_NAMES[placement.size][0]}
                  </button>
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={`Move ${title} right`}
                    onClick={() => moveBy(position, 1)}
                  >
                    ›
                  </button>
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={`Remove ${title}`}
                    onClick={() => remove(position)}
                  >
                    ×
                  </button>
                </div>
              </div>
            );
          })
        ) : (
          <div className={styles.placeholder}>Add widgets from the gallery below</div>
        )}
      </div>
      <div className={styles.heading}>
        <span>Gallery</span>
      </div>
      <div className={styles.gallery}>
        {catalog.map((info, position) => (
          <div
            key={info.id}
            id={`${helpId}-gallery-${position}`}
            role="option"
            tabIndex={-1}
            aria-selected={zone === "gallery" && position === current}
            className={styles.entry}
            data-chosen={(zone === "gallery" && position === current) || undefined}
          >
            <button
              type="button"
              tabIndex={-1}
              className={styles.entryButton}
              disabled={full}
              onClick={() => add(info)}
              aria-label={`Add ${info.title}`}
            >
              <ItemIcon icon={info.icon} kind="other" iconUrl={iconUrl} size={20} />
              <span className={styles.entryText}>
                <span className={styles.entryTitle}>{info.title}</span>
                <span className={styles.entrySource}>
                  {info.source} · {info.sizes.map((size) => SIZE_NAMES[size]).join(", ")}
                </span>
              </span>
            </button>
          </div>
        ))}
      </div>
      <div className={styles.footer}>
        {error ? (
          <span className={styles.error} role="alert">
            {error}
          </span>
        ) : (
          <span className={styles.notice} role="status">
            {notice}
          </span>
        )}
        <button
          type="button"
          tabIndex={-1}
          className={styles.button}
          disabled={!chosenPlacement}
          onClick={() => void copy("desktop")}
        >
          Pin to Desktop
        </button>
        <button
          type="button"
          tabIndex={-1}
          className={styles.button}
          disabled={!chosenPlacement}
          onClick={() => void copy("dock")}
        >
          Add to Dock
        </button>
        <button type="button" tabIndex={-1} className={styles.button} onClick={onCancel}>
          Cancel
        </button>
        <button
          type="button"
          tabIndex={-1}
          className={styles.primary}
          disabled={saving}
          onClick={() => void save()}
        >
          Done
        </button>
      </div>
    </div>
  );
}
