import { Kbd, type Platform } from "@spellbar/ui";
import { type KeyboardEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import type { ActionSpec } from "../ipc/types";
import styles from "./ActionPanel.module.css";

export interface ActionPanelProps {
  title: string;
  actions: ActionSpec[];
  platform: Platform;
  onRun(action: ActionSpec): void;
  onClose(): void;
}

/** The ⌘K popover: every action of the selected result, searchable. */
export function ActionPanel({ title, actions, platform, onRun, onClose }: ActionPanelProps) {
  const [filter, setFilter] = useState("");
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();

  const visible = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return needle
      ? actions.filter((action) => action.title.toLowerCase().includes(needle))
      : actions;
  }, [actions, filter]);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        setSelected((index) => (visible.length ? (index + 1) % visible.length : 0));
        break;
      case "ArrowUp":
        event.preventDefault();
        setSelected((index) =>
          visible.length ? (index - 1 + visible.length) % visible.length : 0,
        );
        break;
      case "Enter": {
        event.preventDefault();
        const action = visible[selected];
        if (action) onRun(action);
        break;
      }
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        onClose();
        break;
      case "Tab":
        // The filter is the panel's only stop; arrows move through the actions.
        event.preventDefault();
        break;
      case "k":
        if (event.metaKey || event.ctrlKey) {
          event.preventDefault();
          onClose();
        }
        break;
    }
  };

  return (
    <div className={styles.panel} role="dialog" aria-label={`Actions for ${title}`}>
      <div className={styles.heading}>{title}</div>
      <div className={styles.list} id={listId} role="listbox" aria-label="Actions">
        {visible.map((action, index) => (
          // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the combobox that owns this listbox (aria-activedescendant pattern).
          <div
            key={action.id}
            id={`${listId}-${index}`}
            role="option"
            tabIndex={-1}
            aria-selected={index === selected}
            className={styles.item}
            data-selected={index === selected || undefined}
            data-destructive={action.style === "destructive" || undefined}
            onPointerMove={() => setSelected(index)}
            onClick={() => onRun(action)}
          >
            <span className={styles.title}>{action.title}</span>
            {action.shortcut ? <Kbd shortcut={action.shortcut} platform={platform} /> : null}
          </div>
        ))}
        {visible.length === 0 ? <div className={styles.empty}>No matching actions</div> : null}
      </div>
      <input
        ref={inputRef}
        className={styles.search}
        type="text"
        role="combobox"
        aria-label="Search actions"
        aria-controls={listId}
        aria-expanded="true"
        aria-activedescendant={visible.length ? `${listId}-${selected}` : undefined}
        placeholder="Search for actions…"
        value={filter}
        onChange={(event) => {
          setFilter(event.target.value);
          setSelected(0);
        }}
        onKeyDown={onKeyDown}
        spellCheck={false}
        autoComplete="off"
      />
    </div>
  );
}
