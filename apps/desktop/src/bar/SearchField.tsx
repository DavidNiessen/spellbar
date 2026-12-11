import { Search } from "lucide-react";
import { forwardRef, type KeyboardEvent } from "react";
import styles from "./SearchField.module.css";

export interface SearchFieldProps {
  value: string;
  onChange(value: string): void;
  onKeyDown(event: KeyboardEvent<HTMLInputElement>): void;
  listId: string;
  activeDescendant: string | undefined;
  expanded: boolean;
  loading: boolean;
}

/** The bar's search input: a combobox that controls the result list. */
export const SearchField = forwardRef<HTMLInputElement, SearchFieldProps>(function SearchField(
  { value, onChange, onKeyDown, listId, activeDescendant, expanded, loading },
  ref,
) {
  return (
    <div className={styles.field}>
      <Search className={styles.icon} size={20} strokeWidth={1.75} aria-hidden="true" />
      <input
        ref={ref}
        className={styles.input}
        type="text"
        role="combobox"
        aria-label="Search for apps and commands"
        aria-autocomplete="list"
        aria-controls={listId}
        aria-expanded={expanded}
        aria-activedescendant={activeDescendant}
        placeholder="Search for apps and commands…"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
      />
      <div className={styles.progress} data-active={loading || undefined} aria-hidden="true" />
    </div>
  );
});
