import { Glyph } from "@glinto/ui";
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
  snippet: "text",
  setting: "settings",
  systemCommand: "power",
  answer: "calculator",
  other: "command",
};

export interface ItemIconProps {
  icon: Icon;
  kind: ItemKind;
  appIconUrl(appId: string, size: number): string;
  size?: number;
}

/** Draws an item's icon: the real app icon, a glyph tile, or an emoji. */
export function ItemIcon({ icon, kind, appIconUrl, size = 24 }: ItemIconProps) {
  const [failed, setFailed] = useState(false);

  if (icon.type === "app" && !failed) {
    return (
      // biome-ignore lint/a11y/noNoninteractiveElementInteractions: onError is a load event, not an interaction.
      <img
        className={styles.image}
        src={appIconUrl(icon.appId, size)}
        width={size}
        height={size}
        alt=""
        draggable={false}
        decoding="async"
        onError={() => setFailed(true)}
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
  const glyph = icon.type === "glyph" ? icon.name : KIND_GLYPHS[kind];
  return (
    <span className={styles.tile} style={{ width: size, height: size }} aria-hidden="true">
      <Glyph name={glyph} size={Math.round(size * 0.62)} />
    </span>
  );
}
