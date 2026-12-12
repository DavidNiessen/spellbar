import { Glyph } from "@spellbar/ui";
import { ArrowLeft, ChevronDown, Search, X } from "lucide-react";
import { forwardRef, type KeyboardEvent, type Ref } from "react";
import type { ArgumentSpec, ScopeInfo, SearchDropdown } from "../ipc/types";
import styles from "./SearchField.module.css";

export interface SearchFieldProps {
  value: string;
  onChange(value: string): void;
  onKeyDown(event: KeyboardEvent<HTMLInputElement>): void;
  listId: string;
  activeDescendant: string | undefined;
  expanded: boolean;
  loading: boolean;
  placeholder: string;
  /** Accessible name; stays the same while placeholders change. */
  label: string;
  /** Detail views have nothing to search; the field only takes keys. */
  readOnly?: boolean;
  /** Title of the view to go back to, shown on the back button; `null` at the root. */
  back: string | null;
  onBack(): void;
  /** The scope root search is narrowed to (BAR-17), shown as a chip before the text. */
  scope: ScopeInfo | null;
  /** The chip's remove button. */
  onLeaveScope(): void;
  /** Inline arguments of the selected command. */
  arguments: ArgumentSpec[];
  argumentValues: string[];
  /** Arguments without a value that the last run attempt needed. */
  invalidArgument: number;
  argumentRef(index: number): Ref<HTMLInputElement & HTMLSelectElement>;
  onArgumentChange(index: number, value: string): void;
  onArgumentKeyDown(index: number, event: KeyboardEvent<HTMLElement>): void;
  /** A view's dropdown next to the field. */
  dropdown: SearchDropdown | null;
  dropdownRef: Ref<HTMLSelectElement>;
  onDropdownChange(value: string): void;
  /** Keys in the dropdown; Escape and Enter return to the search field. */
  onDropdownKeyDown(event: KeyboardEvent<HTMLSelectElement>): void;
}

/** The bar's search input: a combobox that controls the list, with inline argument fields. */
export const SearchField = forwardRef<HTMLInputElement, SearchFieldProps>(function SearchField(
  {
    value,
    onChange,
    onKeyDown,
    listId,
    activeDescendant,
    expanded,
    loading,
    placeholder,
    label,
    readOnly = false,
    back,
    onBack,
    scope,
    onLeaveScope,
    arguments: specs,
    argumentValues,
    invalidArgument,
    argumentRef,
    onArgumentChange,
    onArgumentKeyDown,
    dropdown,
    dropdownRef,
    onDropdownChange,
    onDropdownKeyDown,
  },
  ref,
) {
  return (
    <div className={styles.field}>
      {back === null ? (
        <Search className={styles.icon} size={20} strokeWidth={1.75} aria-hidden="true" />
      ) : (
        <button
          type="button"
          className={styles.back}
          onClick={onBack}
          tabIndex={-1}
          aria-label={`Back to ${back}`}
          title={`Back to ${back}`}
        >
          <ArrowLeft size={16} strokeWidth={2} aria-hidden="true" />
        </button>
      )}
      {scope ? (
        <span className={styles.scope} data-scope={scope.id}>
          {scope.icon.type === "glyph" ? <Glyph name={scope.icon.name} size={13} /> : null}
          <span>{scope.title}</span>
          <button
            type="button"
            className={styles.scopeRemove}
            onClick={onLeaveScope}
            tabIndex={-1}
            aria-label={`Search everything, not only ${scope.title}`}
            title="Search everything (Backspace)"
          >
            <X size={12} strokeWidth={2.25} aria-hidden="true" />
          </button>
        </span>
      ) : null}
      <input
        ref={ref}
        className={styles.input}
        type="text"
        role="combobox"
        aria-label={label}
        aria-autocomplete="list"
        aria-controls={listId}
        aria-expanded={expanded}
        aria-activedescendant={activeDescendant}
        placeholder={placeholder}
        value={value}
        readOnly={readOnly}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
      />
      {specs.length ? (
        <div className={styles.arguments}>
          {specs.map((spec, index) => {
            const common = {
              className: styles.argument,
              "aria-label": spec.placeholder,
              "aria-required": spec.required,
              "aria-invalid": invalidArgument === index || undefined,
              "data-invalid": invalidArgument === index || undefined,
              value: argumentValues[index] ?? "",
              onKeyDown: (event: KeyboardEvent<HTMLElement>) => onArgumentKeyDown(index, event),
            };
            if (spec.kind.type === "dropdown") {
              return (
                <span key={spec.name} className={styles.selectWrap}>
                  <select
                    {...common}
                    ref={argumentRef(index)}
                    data-empty={!argumentValues[index] || undefined}
                    onChange={(event) => onArgumentChange(index, event.target.value)}
                  >
                    <option value="">{spec.placeholder}</option>
                    {spec.kind.options.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.title}
                      </option>
                    ))}
                  </select>
                  <ChevronDown size={12} strokeWidth={2} aria-hidden="true" />
                </span>
              );
            }
            const placeholder = spec.required ? spec.placeholder : `${spec.placeholder} (optional)`;
            return (
              <input
                key={spec.name}
                {...common}
                ref={argumentRef(index)}
                type={spec.kind.type === "password" ? "password" : "text"}
                placeholder={placeholder}
                // Wide enough for what it shows, the placeholder included.
                size={Math.max(6, Math.min(24, (argumentValues[index] || placeholder).length + 2))}
                onChange={(event) => onArgumentChange(index, event.target.value)}
                autoComplete="off"
                spellCheck={false}
              />
            );
          })}
        </div>
      ) : null}
      {dropdown ? (
        <span className={styles.selectWrap} data-dropdown>
          <select
            ref={dropdownRef}
            className={styles.dropdown}
            aria-label={dropdown.tooltip}
            aria-keyshortcuts="Control+P Meta+P"
            title={dropdown.tooltip}
            value={dropdown.value}
            tabIndex={-1}
            onChange={(event) => onDropdownChange(event.target.value)}
            onKeyDown={onDropdownKeyDown}
          >
            {dropdown.options.map((option) => (
              <option key={option.value} value={option.value}>
                {option.title}
              </option>
            ))}
          </select>
          <ChevronDown size={12} strokeWidth={2} aria-hidden="true" />
        </span>
      ) : null}
      <div className={styles.progress} data-active={loading || undefined} aria-hidden="true" />
    </div>
  );
});
