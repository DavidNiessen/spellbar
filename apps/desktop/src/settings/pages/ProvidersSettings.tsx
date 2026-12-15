import { Tag } from "@spellbar/ui";
import { type KeyboardEvent, useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, ConfirmDialog, rowAnchor, Section, Select, SettingRow } from "../controls";
import type { ProviderFields, ProviderKind, ProviderRow, ProvidersState } from "../types";
import styles from "./AiPage.module.css";
import pageStyles from "./pages.module.css";

/** The features a provider can answer for, in the order Settings shows them. */
export const PROVIDER_FEATURES: { feature: string; label: string; description: string }[] = [
  { feature: "chat", label: "Chat", description: "The chat window, with its tools." },
  { feature: "quick-ai", label: "Quick AI", description: "Questions asked in the bar." },
  {
    feature: "commands",
    label: "AI Commands",
    description: "Writing tools and your own AI commands.",
  },
  { feature: "translate", label: "Translate", description: "Translate and Translate Selection." },
  {
    feature: "extensions",
    label: "Extensions",
    description: "Plugins that ask the model, when you allow them to.",
  },
];

/** The value of the on-device choice in the feature selects. */
const ON_DEVICE = "";

/** Where a provider's answers come from, in words. */
export function providerReach(row: ProviderRow): string {
  return row.leavesDevice ? "Leaves this computer" : "On this computer";
}

interface Draft {
  id: string | null;
  name: string;
  kind: ProviderKind;
  baseUrl: string;
  model: string;
  /** A new key; empty keeps the stored one unless `forgetKey`. */
  key: string;
  hasKey: boolean;
  forgetKey: boolean;
}

function fieldsOf(draft: Draft): ProviderFields {
  return {
    id: draft.id,
    name: draft.name,
    kind: draft.kind,
    baseUrl: draft.baseUrl,
    model: draft.model,
  };
}

/** The key to send with a save: `null` keeps the stored one, `""` deletes it. */
export function keyOf(draft: { key: string; forgetKey: boolean }): string | null {
  if (draft.key.trim()) return draft.key.trim();
  return draft.forgetKey ? "" : null;
}

/** Settings › AI › Providers: external models, and which feature answers with which. */
export function ProvidersSettings() {
  const { backend } = useSettings();
  const [state, setState] = useState<ProvidersState | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [removing, setRemoving] = useState<ProviderRow | null>(null);

  const load = useCallback(() => {
    backend
      .aiProviders()
      .then(setState)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onAiChanged(load);
  }, [backend, load]);

  const run = (work: () => Promise<ProvidersState>, after?: () => void) => {
    setProblem(null);
    work()
      .then((next) => {
        setState(next);
        after?.();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  if (!state) return null;
  const keyPlace = state.keysInFile ? "an encrypted file" : "the keychain";
  const newDraft = (): Draft => {
    const kind = state.kinds[0];
    return {
      id: null,
      name: "",
      kind: kind?.kind ?? "openai",
      baseUrl: kind?.baseUrl ?? "",
      model: "",
      key: "",
      hasKey: false,
      forgetKey: false,
    };
  };
  const options = [
    { value: ON_DEVICE, label: "On-device model" },
    ...state.providers.map((row) => ({
      value: row.provider.id,
      label: row.leavesDevice
        ? `${row.provider.name} (leaves this computer)`
        : `${row.provider.name} (on this computer)`,
    })),
  ];
  const sending = state.features
    .map((choice) => ({
      choice,
      row: state.providers.find((row) => row.provider.id === choice.provider),
    }))
    .filter(({ row }) => row?.leavesDevice);

  return (
    <>
      <Section
        title="Providers"
        description={`Models outside Spellbar: a service compatible with the OpenAI or Anthropic API, or Ollama and LM Studio on this computer. Nothing uses a provider until you pick it for a feature below. ${
          state.keysInFile
            ? "API keys are stored in an encrypted file because no keyring is available."
            : "API keys are kept in the system keychain."
        }`}
      >
        <div id={rowAnchor("ai-providers")}>
          {state.error && (
            <p className={pageStyles.problemLine} role="alert">
              The providers file has an error, so the last good providers stay in use: {state.error}
            </p>
          )}
          {state.providers.map((row) => (
            <div className={styles.command} key={row.provider.id}>
              <div className={styles.modelText}>
                <span className={styles.commandName}>
                  {row.provider.name}{" "}
                  <Tag>
                    {state.kinds.find((kind) => kind.kind === row.provider.kind)?.title ?? ""}
                  </Tag>{" "}
                  <Tag color={row.leavesDevice ? "orange" : "green"}>{providerReach(row)}</Tag>
                </span>
                <span className={styles.commandPrompt}>
                  {row.provider.model} · {row.provider.baseUrl}
                </span>
                {row.problem ? (
                  <span className={pageStyles.rowProblem} role="alert">
                    {row.problem}
                  </span>
                ) : (
                  <span className={styles.toolCapabilities}>
                    {row.hasKey ? `API key in ${keyPlace}` : "No API key"}
                  </span>
                )}
              </div>
              <div className={styles.buttons}>
                <Button
                  onClick={() => {
                    setProblem(null);
                    setDraft({
                      ...row.provider,
                      key: "",
                      hasKey: row.hasKey,
                      forgetKey: false,
                    });
                  }}
                >
                  Edit
                </Button>
                <Button onClick={() => setRemoving(row)}>Remove</Button>
              </div>
            </div>
          ))}
          {problem && !draft && (
            <p className={pageStyles.problemLine} role="alert">
              {problem}
            </p>
          )}
          {draft ? (
            <ProviderEditor
              draft={draft}
              kinds={state.kinds}
              keyPlace={keyPlace}
              problem={problem}
              onChange={setDraft}
              onCancel={() => {
                setDraft(null);
                setProblem(null);
              }}
              onSave={() =>
                run(
                  () => backend.saveAiProvider(fieldsOf(draft), keyOf(draft)),
                  () => setDraft(null),
                )
              }
            />
          ) : (
            <div className={styles.modelsFooter}>
              {state.providers.length === 0 && (
                <span className={pageStyles.hint}>No providers yet.</span>
              )}
              <Button
                variant="primary"
                onClick={() => {
                  setProblem(null);
                  setDraft(newDraft());
                }}
              >
                Add Provider
              </Button>
            </div>
          )}
        </div>
      </Section>
      <Section
        title="Answer With"
        description="The model each feature uses. The on-device model keeps everything on this computer."
      >
        {PROVIDER_FEATURES.map(({ feature, label, description }) => {
          const choice = state.features.find((candidate) => candidate.feature === feature);
          return (
            <SettingRow
              key={feature}
              id={`ai-provider-${feature}`}
              label={label}
              description={description}
            >
              <Select
                label={`${label} answers with`}
                value={choice?.provider ?? ON_DEVICE}
                options={options}
                onChange={(value) =>
                  run(() => backend.chooseAiProvider(feature, value === ON_DEVICE ? null : value))
                }
              />
            </SettingRow>
          );
        })}
        {sending.length > 0 && (
          <p className={pageStyles.hint} role="note">
            {sending
              .map(
                ({ choice, row }) =>
                  `${PROVIDER_FEATURES.find((entry) => entry.feature === choice.feature)?.label} sends what you ask, and the text it works on, to ${row?.provider.name}.`,
              )
              .join(" ")}
          </p>
        )}
      </Section>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.provider.name}”?`}
          message={`Its API key is deleted from ${keyPlace}, and the features that used it answer on this computer again.`}
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.provider.id;
            setRemoving(null);
            run(() => backend.removeAiProvider(id));
          }}
        />
      )}
    </>
  );
}

function ProviderEditor({
  draft,
  kinds,
  keyPlace,
  problem,
  onChange,
  onCancel,
  onSave,
}: {
  draft: Draft;
  kinds: ProvidersState["kinds"];
  /** Where API keys are kept: "the keychain" or "an encrypted file". */
  keyPlace: string;
  problem: string | null;
  onChange(draft: Draft): void;
  onCancel(): void;
  onSave(): void;
}) {
  const { backend } = useSettings();
  const id = useId();
  const [models, setModels] = useState<string[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [check, setCheck] = useState<string | null>(null);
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
  const changeKind = (kind: ProviderKind) => {
    const before = kinds.find((entry) => entry.kind === draft.kind);
    const after = kinds.find((entry) => entry.kind === kind);
    // A URL the user typed stays; the previous kind's default does not.
    const baseUrl =
      !draft.baseUrl.trim() || draft.baseUrl === before?.baseUrl
        ? (after?.baseUrl ?? "")
        : draft.baseUrl;
    const name =
      !draft.name.trim() || draft.name === before?.title ? (after?.title ?? "") : draft.name;
    onChange({ ...draft, kind, baseUrl, name });
  };
  const checkConnection = () => {
    setChecking(true);
    setCheck(null);
    backend
      .aiProviderModels(fieldsOf(draft), draft.key.trim() || null)
      .then((found) => {
        setModels(found);
        setCheck(
          found.length === 0
            ? "Connected; the provider lists no models."
            : `Connected · ${found.length} ${found.length === 1 ? "model" : "models"}`,
        );
      })
      .catch((error: unknown) => setCheck(errorMessage(error)))
      .finally(() => setChecking(false));
  };
  const input = (key: "name" | "baseUrl" | "model", label: string, placeholder: string) => (
    <label className={styles.field} htmlFor={`${id}-${key}`}>
      <span>{label}</span>
      <input
        id={`${id}-${key}`}
        className={styles.input}
        value={draft[key]}
        placeholder={placeholder}
        list={key === "model" && models ? `${id}-models` : undefined}
        onKeyDown={onKeyDown}
        onChange={(event) => set(key, event.target.value)}
      />
    </label>
  );
  return (
    <div className={styles.editor}>
      <div className={styles.fieldRow}>
        <label className={styles.field} htmlFor={`${id}-kind`}>
          <span>Kind</span>
          <Select
            id={`${id}-kind`}
            value={draft.kind}
            options={kinds.map((kind) => ({ value: kind.kind, label: kind.title }))}
            onChange={changeKind}
          />
        </label>
        {input("name", "Name", "My provider")}
      </div>
      {input("baseUrl", "Base URL", "https://api.example.com/v1")}
      {input("model", "Model", "model-name")}
      {models && (
        <datalist id={`${id}-models`}>
          {models.map((model) => (
            <option key={model} value={model} />
          ))}
        </datalist>
      )}
      <label className={styles.field} htmlFor={`${id}-key`}>
        <span>API Key</span>
        <input
          id={`${id}-key`}
          className={styles.input}
          type="password"
          autoComplete="off"
          value={draft.key}
          placeholder={
            draft.hasKey && !draft.forgetKey
              ? `Kept in ${keyPlace}`
              : draft.kind === "ollama" || draft.kind === "lmStudio"
                ? "None (usually not needed)"
                : "Paste the key from the service"
          }
          onKeyDown={onKeyDown}
          onChange={(event) => set("key", event.target.value)}
        />
      </label>
      {check && (
        <p className={pageStyles.hint} role="status">
          {check}
        </p>
      )}
      {problem && (
        <p className={pageStyles.rowProblem} role="alert">
          {problem}
        </p>
      )}
      <div className={styles.buttons}>
        {draft.hasKey && !draft.forgetKey && (
          <Button onClick={() => onChange({ ...draft, key: "", forgetKey: true })}>
            Forget Key
          </Button>
        )}
        <Button onClick={checkConnection} disabled={checking}>
          {checking ? "Checking…" : "Check Connection"}
        </Button>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.id === null ? "Add Provider" : "Save"}
        </Button>
      </div>
    </div>
  );
}
