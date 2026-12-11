import styles from "./Tag.module.css";

/** Tag colours available to providers and plugins. */
export type TagColor = "gray" | "blue" | "green" | "yellow" | "orange" | "red" | "purple" | "pink";

export interface TagProps {
  children: string;
  color?: TagColor;
}

/** A small rounded label. */
export function Tag({ children, color = "gray" }: TagProps) {
  return (
    <span className={styles.tag} data-color={color}>
      {children}
    </span>
  );
}
