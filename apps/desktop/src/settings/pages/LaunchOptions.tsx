import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button } from "../controls";
import controls from "../controls.module.css";
import type { CommandRow, LaunchForm, LaunchPresetForm } from "../types";
import styles from "./pages.module.css";

const emptyPreset = (name: string | null): LaunchPresetForm => ({
  name,
  arguments: "",
  environment: "",
  workingDirectory: null,
  administrator: false,
});

/** True when the preset starts the app as plain Open would. */
export function isPlainPreset(preset: LaunchPresetForm): boolean {
  return (
    !preset.arguments.trim() &&
    !preset.environment.trim() &&
    !preset.workingDirectory?.trim() &&
    !preset.administrator
  );
}

/** A short summary of an application's launch settings for the commands table. */
export function launchSummary(launch: LaunchForm): string | null {
  const parts: string[] = [];
  if (!isPlainPreset(launch.default)) {
    parts.push(launch.default.administrator ? "Opens as administrator" : "Custom launch");
  }
  if (launch.presets.length) {
    parts.push(launch.presets.length === 1 ? "1 preset" : `${launch.presets.length} presets`);
  }
  return parts.length ? parts.join(" · ") : null;
}

/**
 * How an application starts (APP-2): the arguments, environment, working folder and
 * administrator rights that Open, its alias and its hotkey use, and named presets that the
 * bar offers as "Open with …" actions. Saved in `commands.toml`.
 */
export function LaunchOptionsDialog({ row, onClose }: { row: CommandRow; onClose(): void }) {
  const { backend } = useSettings();
  const launch = row.launch as LaunchForm;
  const [form, setForm] = useState<LaunchForm>(() => structuredClone(launch));
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const titleId = useId();
  const problemId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const firstRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    firstRef.current?.focus();
    return () => previous?.focus?.();
  }, []);

  const setPreset = (index: number | null, change: Partial<LaunchPresetForm>) => {
    setProblem(null);
    setForm((current) =>
      index === null
        ? { ...current, default: { ...current.default, ...change } }
        : {
            ...current,
            presets: current.presets.map((preset, at) =>
              at === index ? { ...preset, ...change } : preset,
            ),
          },
    );
  };

  const save = async () => {
    setSaving(true);
    try {
      await backend.setLaunch(row.id, form);
      onClose();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void save();
      return;
    }
    if (event.key !== "Tab") return;
    const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
      "button:not(:disabled), input, textarea",
    );
    if (!focusable?.length) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  };

  return (
    <div className={controls.scrim}>
      {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: the dialog keeps focus inside and closes on Escape. */}
      <div
        ref={dialogRef}
        className={`${controls.dialog} ${styles.launchDialog}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
      >
        <h2 id={titleId} className={controls.dialogTitle}>
          Launch Options for {row.title}
        </h2>
        <p className={controls.dialogMessage}>
          Open, the alias and the hotkey start the app this way. Presets add “Open with …” actions
          to the bar.
        </p>
        <PresetFields
          legend="Open"
          preset={form.default}
          canRunElevated={launch.canRunElevated}
          firstRef={firstRef}
          describedBy={problem ? problemId : undefined}
          onChange={(change) => setPreset(null, change)}
        />
        {form.presets.map((preset, index) => (
          <PresetFields
            // biome-ignore lint/suspicious/noArrayIndexKey: presets have no ID until they are saved.
            key={index}
            legend={preset.name?.trim() || `Preset ${index + 1}`}
            preset={preset}
            canRunElevated={launch.canRunElevated}
            describedBy={problem ? problemId : undefined}
            onChange={(change) => setPreset(index, change)}
            onRemove={() =>
              setForm((current) => ({
                ...current,
                presets: current.presets.filter((_, at) => at !== index),
              }))
            }
          />
        ))}
        <div>
          <Button
            onClick={() =>
              setForm((current) => ({
                ...current,
                presets: [...current.presets, emptyPreset("")],
              }))
            }
          >
            Add Preset
          </Button>
        </div>
        {!launch.canRunElevated && (
          <p className={styles.hint}>
            Running as administrator is not available for this app on this computer.
          </p>
        )}
        {problem && (
          <p id={problemId} className={styles.error} role="alert">
            {problem}
          </p>
        )}
        <div className={controls.dialogButtons}>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={saving} onClick={() => void save()}>
            Save
          </Button>
        </div>
      </div>
    </div>
  );
}

function PresetFields({
  legend,
  preset,
  canRunElevated,
  firstRef,
  describedBy,
  onChange,
  onRemove,
}: {
  legend: string;
  preset: LaunchPresetForm;
  canRunElevated: boolean;
  firstRef?: React.Ref<HTMLInputElement>;
  describedBy: string | undefined;
  onChange(change: Partial<LaunchPresetForm>): void;
  onRemove?(): void;
}) {
  const id = useId();
  const named = onRemove !== undefined;
  return (
    <fieldset className={styles.launchPreset}>
      <legend>{legend}</legend>
      {named && (
        <label className={styles.launchField} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={styles.alias}
            value={preset.name ?? ""}
            placeholder="Work Profile"
            aria-describedby={describedBy}
            onChange={(event) => onChange({ name: event.target.value })}
          />
        </label>
      )}
      <label className={styles.launchField} htmlFor={`${id}-arguments`}>
        <span>Arguments</span>
        <input
          ref={named ? undefined : firstRef}
          id={`${id}-arguments`}
          className={`${styles.alias} ${styles.mono}`}
          value={preset.arguments}
          placeholder={'--new-window "quoted text"'}
          spellCheck={false}
          autoComplete="off"
          aria-describedby={describedBy}
          onChange={(event) => onChange({ arguments: event.target.value })}
        />
      </label>
      <label className={styles.launchField} htmlFor={`${id}-environment`}>
        <span>Environment</span>
        <textarea
          id={`${id}-environment`}
          className={`${styles.textarea} ${styles.launchEnvironment}`}
          value={preset.environment}
          placeholder="NAME=value, one per line"
          spellCheck={false}
          rows={2}
          aria-describedby={describedBy}
          onChange={(event) => onChange({ environment: event.target.value })}
        />
      </label>
      <label className={styles.launchField} htmlFor={`${id}-folder`}>
        <span>Working Folder</span>
        <input
          id={`${id}-folder`}
          className={`${styles.alias} ${styles.mono}`}
          value={preset.workingDirectory ?? ""}
          placeholder="~/projects"
          spellCheck={false}
          autoComplete="off"
          aria-describedby={describedBy}
          onChange={(event) => onChange({ workingDirectory: event.target.value || null })}
        />
      </label>
      <div className={styles.launchFooter}>
        <label className={styles.checkbox}>
          <input
            type="checkbox"
            checked={preset.administrator}
            disabled={!canRunElevated && !preset.administrator}
            onChange={(event) => onChange({ administrator: event.target.checked })}
          />
          Run as administrator
        </label>
        {onRemove && (
          <Button variant="quiet" onClick={onRemove} aria-label={`Remove ${legend}`}>
            Remove
          </Button>
        )}
      </div>
    </fieldset>
  );
}
