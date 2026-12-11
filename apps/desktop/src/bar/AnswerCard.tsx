import { Glyph, Tag } from "@glinto/ui";
import { ArrowRight } from "lucide-react";
import type { ScoredItem } from "../ipc/types";
import styles from "./AnswerCard.module.css";

export interface AnswerCardProps {
  id: string;
  result: ScoredItem;
  index: number;
  selected: boolean;
  onHover(index: number): void;
  onRun(index: number): void;
}

/** An inline answer (calculator, conversions): the question on the left, the answer on the right. */
export function AnswerCard({ id, result, index, selected, onHover, onRun }: AnswerCardProps) {
  const { item } = result;
  const kind = item.accessories.find((accessory) => accessory.type === "tag")?.text;
  const glyph = item.icon.type === "glyph" ? item.icon.name : "calculator";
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
          <Glyph name={glyph} size={13} />
          {kind ?? "Answer"}
        </span>
      </div>
      <ArrowRight className={styles.arrow} size={18} strokeWidth={1.75} aria-hidden="true" />
      <div className={styles.side}>
        <span className={styles.value} data-answer>
          {item.title}
        </span>
        <span className={styles.caption}>
          <Tag color="purple">Answer</Tag>
        </span>
      </div>
    </div>
  );
}
