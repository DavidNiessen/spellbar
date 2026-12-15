import { hotkeyShortcut, Kbd, type Platform, Tag } from "@spellbar/ui";
import { memo } from "react";
import type { Icon } from "../ipc/types";
import { Highlight } from "./Highlight";
import { ItemIcon } from "./ItemIcon";
import type { Entry } from "./model";
import styles from "./ResultRow.module.css";

const KIND_LABELS: Partial<Record<string, string>> = {
  application: "Application",
  command: "Command",
  file: "File",
  folder: "Folder",
  bookmark: "Bookmark",
  contact: "Contact",
  quicklink: "Quicklink",
  snippet: "Snippet",
  note: "Note",
  setting: "Setting",
  systemCommand: "Command",
};

export interface ResultRowProps {
  id: string;
  entry: Entry;
  index: number;
  selected: boolean;
  /** ⌘1…⌘9 hint, shown while the modifier is held, for the first nine results. */
  quickKey: number | null;
  showQuickKey: boolean;
  platform: Platform;
  iconUrl(icon: Icon, size: number): string | null;
  onHover(index: number): void;
  onRun(index: number): void;
}

/** One result in the list. */
export const ResultRow = memo(function ResultRow({
  id,
  entry,
  index,
  selected,
  quickKey,
  showQuickKey,
  platform,
  iconUrl,
  onHover,
  onRun,
}: ResultRowProps) {
  const { matchRanges } = entry;
  const item = entry;
  const kindLabel = KIND_LABELS[item.kind];
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the combobox that owns this listbox (aria-activedescendant pattern).
    <div
      id={id}
      role="option"
      tabIndex={-1}
      aria-selected={selected}
      className={styles.row}
      data-selected={selected || undefined}
      onPointerMove={() => onHover(index)}
      onClick={() => onRun(index)}
    >
      <ItemIcon icon={item.icon} kind={item.kind} iconUrl={iconUrl} />
      <span className={styles.text}>
        <span className={styles.title}>
          <Highlight text={item.title} ranges={matchRanges} />
        </span>
        {item.subtitle ? (
          <span className={styles.subtitle}>
            <Highlight text={item.subtitle} ranges={item.subtitleRanges ?? []} />
          </span>
        ) : null}
      </span>
      <span className={styles.accessories}>
        {item.alias ? <Tag color="purple">{item.alias}</Tag> : null}
        {item.hotkey ? (
          <span className={styles.hotkey}>
            <Kbd shortcut={hotkeyShortcut(item.hotkey)} platform={platform} />
          </span>
        ) : null}
        {item.accessories.map((accessory) =>
          accessory.type === "tag" ? (
            <span key={`tag:${accessory.text}`} className={styles.accessoryTag}>
              <Tag>{accessory.text}</Tag>
            </span>
          ) : (
            <span key={`text:${accessory.text}`} className={styles.accessoryText}>
              {accessory.text}
            </span>
          ),
        )}
        {showQuickKey && quickKey !== null ? (
          <Kbd shortcut={`mod+${quickKey}`} platform={platform} />
        ) : kindLabel ? (
          <span className={styles.kind}>{kindLabel}</span>
        ) : null}
      </span>
    </div>
  );
});
