import { Glyph } from "@spellbar/ui";
import { useState } from "react";
import { isHexColor } from "../ipc/media";
import type { Icon, ItemKind } from "../ipc/types";
import styles from "./ItemIcon.module.css";

const KIND_GLYPHS: Record<ItemKind, string> = {
  application: "app",
  command: "command",
  file: "file",
  folder: "folder",
  quicklink: "globe",
  bookmark: "bookmark",
  contact: "user",
  snippet: "text",
  note: "sticky-note",
  setting: "settings",
  systemCommand: "power",
  answer: "calculator",
  other: "command",
};

export interface ItemIconProps {
  icon: Icon;
  kind: ItemKind;
  /** URL of an app, file or image icon; `null` when there is none. */
  iconUrl(icon: Icon, size: number): string | null;
  size?: number;
}

/** Draws an item's icon: the real app or file icon, an image, a glyph tile, or an emoji. */
export function ItemIcon({ icon, kind, iconUrl, size = 24 }: ItemIconProps) {
  const [failed, setFailed] = useState<string | null>(null);
  const url =
    icon.type === "app" || icon.type === "file" || icon.type === "image"
      ? iconUrl(icon, size)
      : null;

  if (url !== null && failed !== url) {
    return (
      // biome-ignore lint/a11y/noNoninteractiveElementInteractions: onError is a load event, not an interaction.
      <img
        className={styles.image}
        src={url}
        width={size}
        height={size}
        alt=""
        draggable={false}
        decoding="async"
        onError={() => setFailed(url)}
      />
    );
  }
  if (icon.type === "emoji") {
    return (
      <span
        className={styles.emoji}
        style={{ fontSize: size * 0.8, width: size, height: size }}
        aria-hidden="true"
      >
        {icon.emoji}
      </span>
    );
  }
  if (icon.type === "color" && isHexColor(icon.color)) {
    return (
      <span className={styles.swatch} style={{ width: size, height: size }} aria-hidden="true">
        <span style={{ background: icon.color }} />
      </span>
    );
  }
  const glyph =
    icon.type === "glyph" ? icon.name : icon.type === "file" ? fileGlyph(kind) : KIND_GLYPHS[kind];
  return (
    <span className={styles.tile} style={{ width: size, height: size }} aria-hidden="true">
      <Glyph name={glyph} size={Math.round(size * 0.62)} />
    </span>
  );
}

/** The glyph of a file whose icon did not load: rows in views have no kind, so files. */
function fileGlyph(kind: ItemKind): string {
  return kind === "folder" ? "folder" : "file";
}
