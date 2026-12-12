import type { Platform } from "@glinto/ui";
import { ChevronDown, CircleAlert } from "lucide-react";
import { forwardRef, type KeyboardEvent, type ReactNode, useId } from "react";
import type { FormValue, FormValues, FormView } from "../../ipc/types";
import type { FormInput } from "../model";
import styles from "./FormPane.module.css";
import { HotkeyRecorder } from "./HotkeyRecorder";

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
}

/** Attribute that marks the focusable control of each input field, holding the field's ID. */
export const FIELD_ATTRIBUTE = "data-field";

/** The focusable controls of a rendered form, in order. */
export function fieldControls(form: HTMLFormElement | null): HTMLElement[] {
  return form ? Array.from(form.querySelectorAll<HTMLElement>(`[${FIELD_ATTRIBUTE}]`)) : [];
}

/** A form view: labelled fields in two columns, with hints and errors under the fields. */
export const FormPane = forwardRef<HTMLFormElement, FormPaneProps>(function FormPane(
  { view, label, values, errors, onChange, onKeyDown, onFocusField, platform },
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
