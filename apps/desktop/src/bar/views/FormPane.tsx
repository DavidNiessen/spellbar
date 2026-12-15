import { HotkeyRecorder, type Platform } from "@spellbar/ui";
import { ChevronDown, CircleAlert, FolderOpen, X } from "lucide-react";
import { forwardRef, type KeyboardEvent, type ReactNode, useId } from "react";
import type { FormValue, FormValues, FormView } from "../../ipc/types";
import { displayPath } from "../../paths";
import type { FormInput } from "../model";
import styles from "./FormPane.module.css";

export interface FormPaneProps {
  view: FormView;
  /** Accessible name of the form: the view's title. */
  label: string;
  /** The value of every input field, by field ID. */
  values: FormValues;
  /** Messages to show under fields, by field ID. */
  errors: Readonly<Record<string, string>>;
  onChange(id: string, value: FormValue): void;
  /** Keys pressed in any field; the bar handles submitting, Tab, Escape and shortcuts. */
  onKeyDown(event: KeyboardEvent<HTMLFormElement>): void;
  /** A field received focus, so the bar can return to it later. */
  onFocusField(id: string): void;
  /** Decides how hotkeys are recorded and drawn. */
  platform: Platform;
  /**
   * Opens the system's dialog for a file picker field; resolves with the chosen paths, empty
   * when the user cancelled.
   */
  onPickFiles(title: string, multiple: boolean, directories: boolean): Promise<string[]>;
  /**
   * `"pane"` (the default) fills a view of the bar with its own padding; `"embedded"` sits in
   * a section of Settings: no padding of its own, and one label column as wide as the longest
   * label, so labels do not wrap.
   */
  layout?: "pane" | "embedded";
}

/** The last part of a path, for a file picker's list. */
export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** Attribute that marks the focusable control of each input field, holding the field's ID. */
export const FIELD_ATTRIBUTE = "data-field";

/** The focusable controls of a rendered form, in order. */
export function fieldControls(form: HTMLFormElement | null): HTMLElement[] {
  return form ? Array.from(form.querySelectorAll<HTMLElement>(`[${FIELD_ATTRIBUTE}]`)) : [];
}

/** A form view: labelled fields in two columns, with hints and errors under the fields. */
export const FormPane = forwardRef<HTMLFormElement, FormPaneProps>(function FormPane(
  {
    view,
    label,
    values,
    errors,
    onChange,
    onKeyDown,
    onFocusField,
    platform,
    onPickFiles,
    layout = "pane",
  },
  ref,
) {
  const base = useId();

  const field = (input: FormInput, index: number): ReactNode => {
    const controlId = `${base}-${index}`;
    const error = errors[input.id];
    const errorId = `${controlId}-error`;
    const infoId = `${controlId}-info`;
    const describedBy =
      [error ? errorId : null, input.info ? infoId : null].filter(Boolean).join(" ") || undefined;
    const value = values[input.id];
    const text = typeof value === "string" ? value : "";
    const list = Array.isArray(value) ? value : [];
    const required = input.type !== "checkbox" && input.required;
    const common = {
      id: controlId,
      [FIELD_ATTRIBUTE]: input.id,
      "aria-invalid": error ? true : undefined,
      "aria-describedby": describedBy,
      onFocus: () => onFocusField(input.id),
    };

    let control: ReactNode;
    switch (input.type) {
      case "textField":
      case "passwordField":
        control = (
          <input
            {...common}
            className={styles.input}
            type={input.type === "passwordField" ? "password" : "text"}
            value={text}
            placeholder={input.placeholder ?? undefined}
            aria-required={required || undefined}
            onChange={(event) => onChange(input.id, event.target.value)}
            autoComplete="off"
            spellCheck={false}
          />
        );
        break;
      case "textArea":
        control = (
          <textarea
            {...common}
            className={styles.textarea}
            data-monospace={input.monospace || undefined}
            value={text}
            placeholder={input.placeholder ?? undefined}
            aria-required={required || undefined}
            rows={5}
            onChange={(event) => onChange(input.id, event.target.value)}
            spellCheck={!input.monospace}
          />
        );
        break;
      case "checkbox":
        control = (
          <span className={styles.checkbox}>
            <input
              {...common}
              type="checkbox"
              checked={value === true}
              onChange={(event) => onChange(input.id, event.target.checked)}
            />
            <label htmlFor={controlId}>{input.label}</label>
          </span>
        );
        break;
      case "hotkeyField":
        control = (
          <HotkeyRecorder
            control={common}
            label={input.title}
            value={text}
            placeholder={input.placeholder}
            required={required}
            platform={platform}
            onChange={(chord) => onChange(input.id, chord)}
          />
        );
        break;
      case "dropdown":
        control = (
          <span className={styles.selectWrap}>
            <select
              {...common}
              className={styles.select}
              value={text}
              data-empty={!text || undefined}
              aria-required={required || undefined}
              onChange={(event) => onChange(input.id, event.target.value)}
            >
              {input.placeholder != null ? <option value="">{input.placeholder}</option> : null}
              {input.sections.map((section, sectionIndex) => {
                const options = section.options.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.title}
                  </option>
                ));
                return section.title ? (
                  // biome-ignore lint/suspicious/noArrayIndexKey: sections have no IDs and never move within a rendering.
                  <optgroup key={sectionIndex} label={section.title}>
                    {options}
                  </optgroup>
                ) : (
                  options
                );
              })}
            </select>
            <ChevronDown size={14} strokeWidth={2} aria-hidden="true" />
          </span>
        );
        break;
      case "datePicker":
        control = (
          <input
            {...common}
            className={styles.input}
            type={input.kind === "dateTime" ? "datetime-local" : "date"}
            value={text}
            data-empty={!text || undefined}
            aria-required={required || undefined}
            onChange={(event) => onChange(input.id, event.target.value)}
          />
        );
        break;
      case "tagPicker": {
        const chosen = input.options.filter((option) => list.includes(option.value));
        const rest = input.options.filter((option) => !list.includes(option.value));
        control = (
          <div className={styles.tags}>
            {chosen.length > 0 ? (
              <ul className={styles.chips} aria-label={`${input.title}: chosen`}>
                {chosen.map((option) => (
                  <li key={option.value} className={styles.chip}>
                    {option.title}
                    <button
                      type="button"
                      tabIndex={-1}
                      className={styles.chipRemove}
                      aria-label={`Remove ${option.title}`}
                      onClick={() =>
                        onChange(
                          input.id,
                          list.filter((value) => value !== option.value),
                        )
                      }
                    >
                      <X size={12} strokeWidth={2.25} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : null}
            <span className={styles.selectWrap}>
              <select
                {...common}
                className={styles.select}
                value=""
                data-empty
                aria-required={required || undefined}
                disabled={rest.length === 0 && chosen.length === 0}
                onChange={(event) => {
                  if (event.target.value) onChange(input.id, [...list, event.target.value]);
                }}
                onKeyDown={(event) => {
                  // ⌫ takes back the tag chosen last.
                  if (event.key === "Backspace" && list.length > 0) {
                    event.preventDefault();
                    onChange(input.id, list.slice(0, -1));
                  }
                }}
              >
                <option value="">
                  {rest.length === 0
                    ? "All tags chosen"
                    : (input.placeholder ?? (chosen.length ? "Add another…" : "Choose tags…"))}
                </option>
                {rest.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.title}
                  </option>
                ))}
              </select>
              <ChevronDown size={14} strokeWidth={2} aria-hidden="true" />
            </span>
          </div>
        );
        break;
      }
      case "filePicker": {
        const pick = async () => {
          const picked = await onPickFiles(input.title, input.multiple, input.directories);
          if (picked.length === 0) return;
          const next = input.multiple
            ? [...list, ...picked.filter((p) => !list.includes(p))]
            : picked.slice(0, 1);
          onChange(input.id, next);
        };
        const noun = input.directories ? "Folder" : "File";
        control = (
          <div className={styles.files}>
            {list.length > 0 ? (
              <ul className={styles.fileList} aria-label={`${input.title}: chosen`}>
                {list.map((path) => (
                  <li key={path} className={styles.file} title={path}>
                    <span className={styles.fileName}>{baseName(path)}</span>
                    <span className={styles.filePath}>{displayPath(path)}</span>
                    <button
                      type="button"
                      tabIndex={-1}
                      className={styles.chipRemove}
                      aria-label={`Remove ${baseName(path)}`}
                      onClick={() =>
                        onChange(
                          input.id,
                          list.filter((other) => other !== path),
                        )
                      }
                    >
                      <X size={12} strokeWidth={2.25} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : null}
            <button
              {...common}
              type="button"
              className={styles.pickButton}
              onClick={() => void pick()}
              onKeyDown={(event) => {
                // ↵ opens the dialog here; ⌘↵ still submits the form.
                if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
                  event.preventDefault();
                  event.stopPropagation();
                  void pick();
                }
              }}
            >
              <FolderOpen size={14} strokeWidth={2} aria-hidden="true" />
              {list.length > 0 && !input.multiple
                ? `Choose Another ${noun}…`
                : `Choose ${noun}${input.multiple ? "s" : ""}…`}
            </button>
          </div>
        );
        break;
      }
    }

    return (
      <div key={input.id} className={styles.row}>
        {input.type === "checkbox" ? (
          <span className={styles.label}>{input.title}</span>
        ) : (
          <label className={styles.label} htmlFor={controlId}>
            {input.title}
            {required ? (
              <span className={styles.required} aria-hidden="true">
                *
              </span>
            ) : null}
          </label>
        )}
        <div className={styles.control}>
          {control}
          {error ? (
            <p id={errorId} className={styles.error}>
              <CircleAlert size={12} strokeWidth={2.25} aria-hidden="true" />
              {error}
            </p>
          ) : null}
          {input.info ? (
            <p id={infoId} className={styles.info}>
              {input.info}
            </p>
          ) : null}
        </div>
      </div>
    );
  };

  return (
    // biome-ignore lint/a11y/noNoninteractiveElementInteractions: keys bubble up from the fields, which are the interactive elements; the form only delegates.
    <form
      ref={ref}
      className={styles.form}
      data-layout={layout}
      aria-label={label}
      noValidate
      onSubmit={(event) => event.preventDefault()}
      onKeyDown={onKeyDown}
    >
      {view.description ? <p className={styles.description}>{view.description}</p> : null}
      {view.fields.map((entry, index) => {
        switch (entry.type) {
          case "separator":
            // biome-ignore lint/suspicious/noArrayIndexKey: separators have no IDs.
            return <hr key={`separator-${index}`} className={styles.separator} />;
          case "description":
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: descriptions have no IDs.
              <div key={`description-${index}`} className={styles.row}>
                <span className={styles.label}>{entry.title}</span>
                <p className={styles.text}>{entry.text}</p>
              </div>
            );
          default:
            return field(entry, index);
        }
      })}
    </form>
  );
});
