import { type KeyboardEvent, useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, ConfirmDialog, Path, rowAnchor, Section, Select } from "../controls";
import type {
  AiModel,
  Preset,
  PresetFields,
  PresetsState,
  ProvidersState,
  ToolInfo,
} from "../types";
import styles from "./AiPage.module.css";
import pageStyles from "./pages.module.css";

/** The value of "who answers" in the editor: default, an on-device model or a provider. */
export function answererOf(preset: { model?: string | null; provider?: string | null }): string {
  if (preset.provider) return `provider:${preset.provider}`;
  if (preset.model) return `model:${preset.model}`;
  return "";
}

/** One line about a preset: who answers, its temperature and its tools. */
export function presetSummary(
  preset: Preset,
  names: { models: Record<string, string>; providers: Record<string, string> },
): string {
  const who = preset.provider
    ? (names.providers[preset.provider] ?? preset.provider)
    : preset.model
      ? (names.models[preset.model] ?? preset.model)
      : "Default model";
  const parts = [who];
  if (preset.temperature != null) parts.push(`Temperature ${preset.temperature}`);
  if (preset.tools) {
    parts.push(
      preset.tools.length === 0
        ? "No tools"
        : `${preset.tools.length} ${preset.tools.length === 1 ? "tool" : "tools"}`,
    );
  } else {
    parts.push("All tools");
  }
  return parts.join(" · ");
}

interface Draft {
  id: string | null;
  name: string;
  instructions: string;
  answerer: string;
  temperature: string;
  /** `null` for every tool. */
  tools: string[] | null;
}

const EMPTY_DRAFT: Draft = {
  id: null,
  name: "",
  instructions: "",
  answerer: "",
  temperature: "",
  tools: null,
};

function draftOf(preset: Preset): Draft {
  return {
    id: preset.id,
    name: preset.name,
    instructions: preset.instructions,
    answerer: answererOf(preset),
    temperature: preset.temperature == null ? "" : String(preset.temperature),
    tools: preset.tools ?? null,
  };
}

/** The fields to save, or a problem with the draft. */
export function fieldsOf(draft: Draft): PresetFields | string {
  const temperature = draft.temperature.trim() === "" ? null : Number(draft.temperature);
  if (temperature !== null && (Number.isNaN(temperature) || temperature < 0 || temperature > 2)) {
    return "The temperature is between 0 and 2.";
  }
  const [kind, id] = draft.answerer.split(/:(.*)/s);
  return {
    id: draft.id,
    name: draft.name,
    instructions: draft.instructions,
    model: kind === "model" ? (id ?? null) : null,
    provider: kind === "provider" ? (id ?? null) : null,
    temperature,
    tools: draft.tools,
  };
}

/** Settings › AI › Presets: named assistants, offered in chat and as "Ask …" in the bar. */
export function PresetsSettings({ models, tools }: { models: AiModel[]; tools: ToolInfo[] }) {
  const { backend } = useSettings();
  const [state, setState] = useState<PresetsState | null>(null);
  const [providers, setProviders] = useState<ProvidersState | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [removing, setRemoving] = useState<Preset | null>(null);

  const load = useCallback(() => {
    backend
      .aiPresets()
      .then(setState)
      .catch((error: unknown) => setProblem(errorMessage(error)));
    backend
      .aiProviders()
      .then(setProviders)
      .catch(() => {});
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onAiChanged(load);
  }, [backend, load]);

  const run = (work: () => Promise<PresetsState>, after?: () => void) => {
    setProblem(null);
    setNotice(null);
    work()
      .then((next) => {
        setState(next);
        after?.();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  if (!state) return null;
  const installed = models.filter(
    (model) => model.status.state === "installed" || model.status.state === "updateAvailable",
  );
  const names = {
    models: Object.fromEntries(models.map((model) => [model.id, model.title])),
    providers: Object.fromEntries(
      (providers?.providers ?? []).map((row) => [row.provider.id, row.provider.name]),
    ),
  };
  const answerers = [
    { value: "", label: "Default model" },
    ...installed.map((model) => ({ value: `model:${model.id}`, label: model.title })),
    ...(providers?.providers ?? []).map((row) => ({
      value: `provider:${row.provider.id}`,
      label: row.leavesDevice
        ? `${row.provider.name} (leaves this computer)`
        : `${row.provider.name} (on this computer)`,
    })),
  ];
  const save = (current: Draft) => {
    const fields = fieldsOf(current);
    if (typeof fields === "string") {
      setProblem(fields);
      return;
    }
    run(
      () => backend.saveAiPreset(fields),
      () => setDraft(null),
    );
  };

  return (
    <Section
      title="Presets"
      description="Named assistants with their own instructions, model, temperature and tools. Each one is a chat option and an “Ask …” command in the bar."
    >
      <div id={rowAnchor("ai-presets")}>
        {state.error && (
          <p className={pageStyles.problemLine} role="alert">
            The presets file has an error, so the last good presets stay in use: {state.error}
          </p>
        )}
        {state.presets.map(({ preset, problems }) => (
          <div className={styles.command} key={preset.id}>
            <div className={styles.modelText}>
              <span className={styles.commandName}>{preset.name}</span>
              <span className={styles.commandPrompt}>
                {preset.instructions || "Default instructions"}
              </span>
              <span className={styles.toolCapabilities}>{presetSummary(preset, names)}</span>
              {problems.map((text) => (
                <span key={text} className={pageStyles.rowProblem} role="alert">
                  {text}
                </span>
              ))}
            </div>
            <div className={styles.buttons}>
              <Button
                onClick={() =>
                  backend
                    .shareAiPreset(preset.id)
                    .then(() => setNotice(`Copied “${preset.name}” to share.`))
                    .catch((error: unknown) => setProblem(errorMessage(error)))
                }
              >
                Share
              </Button>
              <Button
                onClick={() => {
                  setProblem(null);
                  setDraft(draftOf(preset));
                }}
              >
                Edit
              </Button>
              <Button onClick={() => setRemoving(preset)}>Remove</Button>
            </div>
          </div>
        ))}
        {notice && (
          <p className={pageStyles.hint} role="status">
            {notice}
          </p>
        )}
        {problem && !draft && (
          <p className={pageStyles.problemLine} role="alert">
            {problem}
          </p>
        )}
        {draft ? (
          <PresetEditor
            draft={draft}
            answerers={answerers}
            tools={tools}
            problem={problem}
            onChange={setDraft}
            onCancel={() => {
              setDraft(null);
              setProblem(null);
            }}
            onSave={() => save(draft)}
          />
        ) : (
          <div className={styles.modelsFooter}>
            <span className={pageStyles.hint}>
              {state.presets.length === 0 ? "No presets yet. " : ""}
              Kept in <Path path={state.path} />
            </span>
            <Button onClick={() => run(() => backend.importAiPreset(null))}>
              Import from Clipboard
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                setProblem(null);
                setDraft({ ...EMPTY_DRAFT });
              }}
            >
              Add Preset
            </Button>
          </div>
        )}
      </div>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.name}”?`}
          message="Chats that used it answer with the default assistant again."
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            run(() => backend.removeAiPreset(id));
          }}
        />
      )}
    </Section>
  );
}

function PresetEditor({
  draft,
  answerers,
  tools,
  problem,
  onChange,
  onCancel,
  onSave,
}: {
  draft: Draft;
  answerers: { value: string; label: string }[];
  tools: ToolInfo[];
  problem: string | null;
  onChange(draft: Draft): void;
  onCancel(): void;
  onSave(): void;
}) {
  const id = useId();
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) =>
    onChange({ ...draft, [key]: value });
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      onSave();
    }
  };
  // A model or provider that is gone stays selectable, so saving keeps it.
  const options = answerers.some((option) => option.value === draft.answerer)
    ? answerers
    : [...answerers, { value: draft.answerer, label: `${draft.answerer} (not here)` }];
  return (
    <div className={styles.editor}>
      <div className={styles.fieldRow}>
        <label className={styles.field} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={styles.input}
            value={draft.name}
            placeholder="Code Reviewer"
            // biome-ignore lint/a11y/noAutofocus: the editor opened to add a preset.
            autoFocus
            onKeyDown={onKeyDown}
            onChange={(event) => set("name", event.target.value)}
          />
        </label>
        <label className={styles.field} htmlFor={`${id}-answerer`}>
          <span>Answers With</span>
          <Select
            id={`${id}-answerer`}
            value={draft.answerer}
            options={options}
            onChange={(value) => set("answerer", value)}
          />
        </label>
        <label className={`${styles.field} ${styles.narrowField}`} htmlFor={`${id}-temperature`}>
          <span>Temperature</span>
          <input
            id={`${id}-temperature`}
            className={styles.input}
            inputMode="decimal"
            value={draft.temperature}
            placeholder="Default"
            onKeyDown={onKeyDown}
            onChange={(event) => set("temperature", event.target.value)}
          />
        </label>
      </div>
      <label className={styles.field} htmlFor={`${id}-instructions`}>
        <span>Instructions</span>
        <textarea
          id={`${id}-instructions`}
          className={styles.input}
          rows={4}
          value={draft.instructions}
          placeholder="You review code. Point out bugs first, then style. Be brief."
          onKeyDown={onKeyDown}
          onChange={(event) => set("instructions", event.target.value)}
        />
      </label>
      <fieldset className={`${styles.field} ${styles.toolsField}`}>
        <legend>Tools in Chat</legend>
        <label className={styles.toolCheck}>
          <input
            type="checkbox"
            checked={draft.tools === null}
            onChange={(event) => set("tools", event.target.checked ? null : [])}
          />
          Every tool
        </label>
        {draft.tools !== null && (
          <div className={styles.toolChecks}>
            {tools.map((tool) => (
              <label key={tool.key} className={styles.toolCheck}>
                <input
                  type="checkbox"
                  checked={draft.tools?.includes(tool.key) ?? false}
                  onChange={(event) =>
                    set(
                      "tools",
                      event.target.checked
                        ? [...(draft.tools ?? []), tool.key]
                        : (draft.tools ?? []).filter((key) => key !== tool.key),
                    )
                  }
                />
                {tool.title}
              </label>
            ))}
          </div>
        )}
      </fieldset>
      {problem && (
        <p className={pageStyles.rowProblem} role="alert">
          {problem}
        </p>
      )}
      <div className={styles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.id === null ? "Add Preset" : "Save"}
        </Button>
      </div>
    </div>
  );
}
