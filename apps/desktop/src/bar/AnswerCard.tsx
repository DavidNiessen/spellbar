import { Glyph } from "@spellbar/ui";
import { ArrowRight } from "lucide-react";
import { isHexColor } from "../ipc/media";
import styles from "./AnswerCard.module.css";
import type { Entry } from "./model";

/** Answers longer than this many characters are set a size smaller, so most still fit. */
const LONG_ANSWER = 16;

export interface AnswerCardProps {
  id: string;
  entry: Entry;
  index: number;
  selected: boolean;
  onHover(index: number): void;
  onRun(index: number): void;
}

/**
 * An inline answer (calculator, conversions, timers, colors): the question on the left, the
 * answer on the right.
 */
export function AnswerCard({ id, entry: item, index, selected, onHover, onRun }: AnswerCardProps) {
  const kind = item.accessories.find((accessory) => accessory.type === "tag")?.text;
  const glyph = item.icon.type === "glyph" ? item.icon.name : "calculator";
  // Color answers (BAR-4) show the color itself.
  const swatch = item.icon.type === "color" && isHexColor(item.icon.color) ? item.icon.color : null;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: keyboard input is handled by the combobox that owns this listbox (aria-activedescendant pattern).
    <div
      id={id}
      role="option"
      tabIndex={-1}
      aria-selected={selected}
      aria-label={`${item.subtitle ?? ""} equals ${item.title}`}
      className={styles.card}
      data-kind="answer"
      data-selected={selected || undefined}
      onPointerMove={() => onHover(index)}
      onClick={() => onRun(index)}
    >
      <div className={styles.side}>
        <span className={styles.value}>{item.subtitle}</span>
        <span className={styles.caption}>
          {swatch ? (
            <span className={styles.swatch} style={{ background: swatch }} aria-hidden="true" />
          ) : (
            <Glyph name={glyph} size={13} />
          )}
          {kind ?? "Answer"}
        </span>
      </div>
      <ArrowRight className={styles.arrow} size={18} strokeWidth={1.75} aria-hidden="true" />
      <div className={styles.side}>
        <span
          className={styles.value}
          data-answer
          data-long={item.title.length > LONG_ANSWER || undefined}
        >
          {swatch ? (
            <span
              className={styles.largeSwatch}
              style={{ background: swatch }}
              data-testid="answer-swatch"
              aria-hidden="true"
            />
          ) : null}
          <span className={styles.answerText}>{item.title}</span>
        </span>
        {/* An empty caption keeps the answer level with the question; the section is already
            headed "Answer", so the card needs no label of its own. */}
        <span className={styles.caption} aria-hidden="true" />
      </div>
    </div>
  );
}
