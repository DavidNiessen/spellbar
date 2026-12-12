import { Glyph, type GlyphName } from "@spellbar/ui";
import type { ReactNode } from "react";
import styles from "../Onboarding.module.css";

/** A step's glyph tile, title and lead text. The title takes focus when the step opens. */
export function StepHeader({
  glyph,
  title,
  children,
}: {
  glyph: GlyphName;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className={styles.stepHeader}>
      <span className={styles.tile} aria-hidden="true">
        <Glyph name={glyph} size={22} />
      </span>
      <h1 className={styles.title} tabIndex={-1}>
        {title}
      </h1>
      {children && <p className={styles.lead}>{children}</p>}
    </div>
  );
}
