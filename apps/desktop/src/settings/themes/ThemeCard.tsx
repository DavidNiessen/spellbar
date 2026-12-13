import { type Appearance, type ThemeFile, themeAppearances } from "@spellbar/ui";
import { Check } from "lucide-react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { themeScope } from "./ThemePreview";
import styles from "./themes.module.css";

/**
 * Shows `children`, laid out at `width` × `height`, scaled down to the width it is given, so
 * a preview keeps the bar's real proportions in any column. `maxHeight` limits the scale.
 */
export function ScaledStage({
  width,
  height,
  maxHeight,
  children,
}: {
  width: number;
  height: number;
  maxHeight?: number;
  children: ReactNode;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const [available, setAvailable] = useState(width);
  useLayoutEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const measure = () => setAvailable(box.clientWidth || width);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [width]);
  const scale = Math.min(1, available / width, maxHeight ? maxHeight / height : 1);
  // The box takes the scaled size; the outer element measures what the column offers.
  return (
    <div ref={boxRef} className={styles.stageSlot}>
      <div
        className={styles.stageBox}
        style={{ height: Math.round(height * scale), width: Math.round(width * scale) }}
      >
        <div className={styles.stage} style={{ width, height, transform: `scale(${scale})` }}>
          {children}
        </div>
      </div>
    </div>
  );
}

/** A miniature of the bar in one appearance of a theme. */
function Mini({ theme, appearance }: { theme: ThemeFile; appearance: Appearance }) {
  const scope = themeScope(theme, appearance);
  return (
    <div className={styles.miniHalf} data-theme={scope.appearance} style={scope.style}>
      <div className={styles.miniSearch} />
      {[true, false, false].map((selected, index) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: three fixed rows.
          key={index}
          className={styles.miniRow}
          data-selected={selected || undefined}
        >
          <span className={styles.miniDot} />
          <span className={styles.miniLine} style={{ width: `${70 - index * 12}%` }} />
        </div>
      ))}
    </div>
  );
}

/** "Light and Dark", "Dark only". */
export function appearanceText(appearances: readonly string[]): string {
  if (appearances.length > 1) return "Light and Dark";
  return appearances[0] === "light" ? "Light only" : "Dark only";
}

export interface ThemeCardProps {
  theme: ThemeFile;
  /** Marks the theme in use. */
  current?: boolean;
  /** Extra badges, such as where the theme comes from. */
  badges?: string[];
  /** What clicking the card does, with its accessible name. */
  onChoose(): void;
  chooseLabel: string;
  children?: ReactNode;
}

/** A theme in a gallery: a miniature of each appearance, its name and badges. */
export function ThemeCard({
  theme,
  current = false,
  badges = [],
  onChoose,
  chooseLabel,
  children,
}: ThemeCardProps) {
  const appearances = themeAppearances(theme);
  return (
    <div className={styles.card} data-current={current || undefined}>
      <button
        type="button"
        className={styles.cardButton}
        aria-label={chooseLabel}
        aria-pressed={current}
        onClick={onChoose}
      >
        <span className={styles.mini}>
          {appearances.map((appearance) => (
            <Mini key={appearance} theme={theme} appearance={appearance} />
          ))}
        </span>
        <span className={styles.cardName}>
          <span>{theme.name}</span>
          {current ? <Check className={styles.check} size={14} aria-label="In use" /> : null}
        </span>
        <span className={styles.cardMeta}>
          <span className={styles.badge}>{appearanceText(appearances)}</span>
          {theme.highContrast ? <span className={styles.badge}>High Contrast</span> : null}
          {badges.map((badge) => (
            <span key={badge} className={styles.badge}>
              {badge}
            </span>
          ))}
        </span>
      </button>
      {children ? <div className={styles.cardActions}>{children}</div> : null}
    </div>
  );
}
