import { Glyph, Tag } from "@spellbar/ui";
import { type KeyboardEvent, useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  NumberField,
  Path,
  rowAnchor,
  Section,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import { TOOL_POLICIES } from "../privacy";
import type {
  AiCommandFields,
  AiCommandRow,
  AiModel,
  AiOutput,
  AiState,
  ModelProgress,
  ToolInfo,
  ToolPolicy,
} from "../types";
import { useField } from "../useField";
import styles from "./AiPage.module.css";
import { McpSettings } from "./McpSettings";
import { PresetsSettings } from "./PresetsSettings";
import { PROVIDER_FEATURES, ProvidersSettings } from "./ProvidersSettings";
import pageStyles from "./pages.module.css";

/** "1.3 GB", "540 MB". */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit >= 3 && value < 10 ? 1 : 0;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

/** What a model's row says about where it stands. */
export function statusText(model: AiModel, progress: ModelProgress | null): string {
  if (progress) {
    if (progress.verifying) return "Checking the download…";
    const total = progress.total ?? model.size ?? 0;
    const done = progress.downloaded ?? 0;
    const percent = total ? Math.floor((done / total) * 100) : 0;
    return `Downloading… ${percent}% of ${formatBytes(total)}`;
  }
  switch (model.status.state) {
    case "installed":
      return model.inUse ? "Installed · in use" : "Installed";
    case "updateAvailable":
      return "Update available";
    case "partial":
      return `Paused at ${formatBytes(model.status.downloaded ?? 0)} of ${formatBytes(model.size ?? 0)}`;
    default:
      return formatBytes(model.size ?? 0);
  }
}

/** "A", "A and B", "A, B and C". */
function listOf(items: readonly string[]): string {
  if (items.length <= 1) return items[0] ?? "";
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

function featureLabel(feature: string): string {
  return PROVIDER_FEATURES.find((entry) => entry.feature === feature)?.label ?? feature;
}

/**
 * What the page says when no model is installed or downloading: a prompt to download one for
 * the features that answer on this computer, or nothing when a provider answers for all of
 * them.
 */
export function modelBanner(routes: AiState["routes"]): string | null {
  const onDevice = routes
    .filter((route) => !route.provider)
    .map((route) => featureLabel(route.feature));
  if (onDevice.length === routes.length) return "Download a model below to start using AI.";
  if (onDevice.length === 0) return null;
  const elsewhere = routes.filter((route) => route.provider);
  const names = [...new Set(elsewhere.map((route) => route.provider as string))];
  const who =
    names.length === 1
      ? `answer${elsewhere.length === 1 ? "s" : ""} with ${names[0]}`
      : "use your providers";
  return `${listOf(elsewhere.map((route) => featureLabel(route.feature)))} ${who}. Download a model below to use ${listOf(onDevice)} on this computer.`;
}

/** The page's introduction: where answers come from. */
export function aiIntro(routes: AiState["routes"] | undefined): string {
  const leaving = (routes ?? []).filter((route) => route.leavesDevice);
  if (leaving.length === 0) {
    return "Spellbar's AI runs on this computer: no account, no usage limits, and nothing you ask leaves it. Press Tab on any search to ask, or open AI Chat.";
  }
  const names = listOf([...new Set(leaving.map((route) => route.provider as string))]);
  const features = listOf(leaving.map((route) => featureLabel(route.feature)));
  return `Spellbar's AI runs on this computer with no account and no usage limits, except where you picked a provider: ${features} send${leaving.length === 1 ? "s" : ""} what you ask to ${names}. Press Tab on any search to ask, or open AI Chat.`;
}

const OUTPUTS: readonly { value: AiOutput; label: string }[] = [
  { value: "view", label: "Show the answer" },
  { value: "replace", label: "Replace the selection" },
  { value: "copy", label: "Copy the answer" },
];

const EMPTY_COMMAND: AiCommandFields = {
  name: "",
  prompt: "",
  system: "",
  output: "view",
  icon: "",
};

/** The AI state, kept current with downloads and changes. */
function useAiState() {
  const { backend } = useSettings();
  const [state, setState] = useState<AiState | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [progress, setProgress] = useState<Record<string, ModelProgress>>({});
  const load = useCallback(() => {
    backend
      .aiState()
      .then((next) => {
        setState(next);
        setFailure(null);
        // Downloads that ended are no longer in progress.
        setProgress((current) =>
          Object.fromEntries(
            Object.entries(current).filter(([id]) =>
              next.models.some((model) => model.id === id && model.progress),
            ),
          ),
        );
      })
      .catch((error: unknown) => setFailure(errorMessage(error)));
  }, [backend]);
  useEffect(() => {
    load();
    const stopChanges = backend.onAiChanged(load);
    const stopProgress = backend.onModelProgress((id, next) =>
      setProgress((current) => ({ ...current, [id]: next })),
    );
    return () => {
      stopChanges();
      stopProgress();
    };
  }, [backend, load]);
  return { state, setState, failure, progress, load };
}

/**
 * Settings › AI (AI-1): the models published with Spellbar's releases, where each stands on
 * this computer, which one answers, the limits of the AI runtime, chat history, and the
 * user's own AI commands.
 */
export function AiPage() {
  const { backend, settings } = useSettings();
  const { state, setState, failure, progress, load } = useAiState();
  const [problem, setProblem] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<AiModel | null>(null);
  const [clearing, setClearing] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const download = useField("ai.download-model");
  const model = useField("ai.model");
  const context = useField("ai.context-length");
  const threads = useField("ai.threads");
  const gpu = useField("ai.gpu");
  const idle = useField("ai.idle-minutes");
  const memory = useField("ai.memory-limit-gb");
  const keep = useField("ai.keep-chats");
  const translateTo = useField("ai.translate-to");
  const [localProblems, setLocalProblems] = useState<Record<string, string | null>>({});

  const run = useCallback(async (work: () => Promise<unknown>) => {
    setProblem(null);
    try {
      await work();
    } catch (error) {
      setProblem(errorMessage(error));
    }
  }, []);

  const installed = state?.models.filter(
    (entry) => entry.status.state === "installed" || entry.status.state === "updateAvailable",
  );
  const anyInstalled = Boolean(installed?.length);
  const banner =
    state && !anyInstalled && !state.models.some((entry) => entry.progress)
      ? modelBanner(state.routes)
      : null;
  const openModels = () => void run(() => backend.openConfigFile("models", "reveal"));

  return (
    <>
      <p className={pageStyles.intro}>{aiIntro(state?.routes)}</p>
      {failure && <Banner tone="danger">{failure}</Banner>}
      {problem && <Banner tone="danger">{problem}</Banner>}
      {banner && <Banner tone="info">{banner}</Banner>}

      <Section
        title="Models"
        description={
          state && (
            <>
              Published with Spellbar's releases ({state.release}) and checked after download.
              {state.memoryGb !== null && ` This computer has ${state.memoryGb} GB of memory.`}
            </>
          )
        }
      >
        <div id={rowAnchor("ai-models")}>
          {state?.models.map((entry) => (
            <ModelRow
              key={entry.id}
              model={entry}
              progress={progress[entry.id] ?? entry.progress}
              recommended={entry.id === state.recommended}
              memoryGb={state.memoryGb}
              onDownload={() => void run(() => backend.downloadModel(entry.id))}
              onCancel={() => void run(() => backend.cancelModelDownload(entry.id))}
              onDelete={() => setDeleting(entry)}
              onLicense={() => void backend.openUrl(entry.licenseUrl).catch(() => {})}
            />
          ))}
          {state && (
            <div className={styles.modelsFooter}>
              <span className={pageStyles.hint}>
                Kept in <Path path={state.modelsDir} />
                {state.freeSpace !== null && ` · ${formatBytes(state.freeSpace)} free`}
              </span>
              <Button onClick={openModels}>Show Folder</Button>
              <Button
                disabled={refreshing || state.customManifest}
                onClick={() => {
                  setRefreshing(true);
                  void run(async () => setState(await backend.refreshModels())).finally(() =>
                    setRefreshing(false),
                  );
                }}
              >
                {refreshing ? "Checking…" : "Check for New Models"}
              </Button>
            </div>
          )}
        </div>
      </Section>

      <Section title="Answers">
        <SettingRow
          id="ai-model"
          label="Model"
          description="The installed model that answers. Best installed picks the largest one that fits this computer's memory."
          controlId="ai-model-select"
          problem={model.problem}
          setting={model.key}
        >
          <Select
            id="ai-model-select"
            value={settings.ai.model}
            options={[
              { value: "", label: "Best installed" },
              ...(installed ?? []).map((entry) => ({ value: entry.id, label: entry.title })),
              ...(settings.ai.model && !installed?.some((entry) => entry.id === settings.ai.model)
                ? [{ value: settings.ai.model, label: `${settings.ai.model} (not installed)` }]
                : []),
            ]}
            onChange={(value) => void model.save({ setting: "aiModel", value })}
          />
        </SettingRow>
        <SettingRow
          id="translate-to"
          label="Translate To"
          description="The language Translate writes unless you name one. Text already in it is translated into English (or your other language)."
          controlId="ai-translate-to"
          problem={translateTo.problem}
          setting={translateTo.key}
        >
          <Select
            id="ai-translate-to"
            value={settings.ai.translateTo}
            options={[
              {
                value: "",
                label: state?.systemLanguage
                  ? `System Language (${state.systemLanguage})`
                  : "System Language",
              },
              ...(state?.languages ?? []).map((name) => ({ value: name, label: name })),
            ]}
            onChange={(value) => void translateTo.save({ setting: "translateTo", value })}
          />
        </SettingRow>
        <SettingRow
          id="context-length"
          label="Context Length"
          description="Tokens the model reads and writes per answer. Longer chats and texts need more, and more memory."
          controlId="ai-context"
          problem={localProblems.context ?? context.problem}
        >
          <NumberField
            id="ai-context"
            value={settings.ai.contextLength}
            min={1024}
            max={131072}
            unit="tokens"
            onCommit={(value) => context.save({ setting: "contextLength", value })}
            onProblem={(message) =>
              setLocalProblems((current) => ({ ...current, context: message }))
            }
          />
        </SettingRow>
        <SettingRow
          id="download-model"
          label="Download the Recommended Model"
          description="Downloads the model that suits this computer when none is installed, as chosen during setup."
          controlId="ai-download"
          problem={download.problem}
          setting={download.key}
        >
          <Switch
            id="ai-download"
            checked={settings.ai.downloadModel}
            describedBy="ai-download-description"
            onChange={(value) => void download.save({ setting: "downloadModel", value })}
          />
        </SettingRow>
      </Section>

      <Section
        title="Performance"
        description={
          state &&
          (state.running ? (
            <>
              A model is loaded
              {state.backends.length > 0 && ` (${state.backends.join(", ")})`}.{" "}
              <button
                type="button"
                className={styles.inlineButton}
                onClick={() => void run(backend.unloadModel)}
              >
                Unload Now
              </button>
            </>
          ) : (
            "No model is loaded; the first question loads one."
          ))
        }
      >
        <SettingRow
          id="ai-gpu"
          label="Use the GPU"
          description="Runs the model on the graphics processor where Spellbar supports it (Metal on macOS)."
          controlId="ai-gpu-switch"
          problem={gpu.problem}
          setting={gpu.key}
        >
          <Switch
            id="ai-gpu-switch"
            checked={settings.ai.gpu}
            onChange={(value) => void gpu.save({ setting: "aiGpu", value })}
          />
        </SettingRow>
        <SettingRow
          id="ai-threads"
          label="CPU Threads"
          description="0 lets Spellbar choose: all cores but one, at most 8."
          controlId="ai-threads-field"
          problem={localProblems.threads ?? threads.problem}
        >
          <NumberField
            id="ai-threads-field"
            value={settings.ai.threads}
            min={0}
            max={64}
            onCommit={(value) => threads.save({ setting: "aiThreads", value })}
            onProblem={(message) =>
              setLocalProblems((current) => ({ ...current, threads: message }))
            }
          />
        </SettingRow>
        <SettingRow
          id="ai-memory"
          label="Memory Limit"
          description="A model that needs more memory than this is not loaded. 0 allows up to 80% of this computer's memory."
          controlId="ai-memory-field"
          problem={localProblems.memory ?? memory.problem}
        >
          <NumberField
            id="ai-memory-field"
            value={settings.ai.memoryLimitGb}
            min={0}
            max={1024}
            unit="GB"
            onCommit={(value) => memory.save({ setting: "aiMemoryLimit", value })}
            onProblem={(message) =>
              setLocalProblems((current) => ({ ...current, memory: message }))
            }
          />
        </SettingRow>
        <SettingRow
          id="ai-idle"
          label="Unload After"
          description="Minutes without questions before the model is unloaded and its memory freed. 0 unloads it after every answer."
          controlId="ai-idle-field"
          problem={localProblems.idle ?? idle.problem}
        >
          <NumberField
            id="ai-idle-field"
            value={settings.ai.idleMinutes}
            min={0}
            max={1440}
            unit="min"
            onCommit={(value) => idle.save({ setting: "aiIdleMinutes", value })}
            onProblem={(message) => setLocalProblems((current) => ({ ...current, idle: message }))}
          />
        </SettingRow>
      </Section>

      <Section title="Chat">
        <SettingRow
          id="keep-chats"
          label="Keep Chat History"
          description="Saves conversations on this computer so you can search and continue them. When off, chats are forgotten when Spellbar quits."
          controlId="ai-keep-chats"
          problem={keep.problem}
          setting={keep.key}
        >
          <Switch
            id="ai-keep-chats"
            checked={settings.ai.keepChats}
            onChange={(value) => void keep.save({ setting: "keepChats", value })}
          />
        </SettingRow>
        <SettingRow
          id="clear-chats"
          label="Chat History"
          description={
            state
              ? `${state.chats} ${state.chats === 1 ? "conversation" : "conversations"}`
              : undefined
          }
        >
          <div className={styles.buttons}>
            <Button onClick={() => void run(backend.openChat)}>Open Chat</Button>
            <Button variant="danger" disabled={!state?.chats} onClick={() => setClearing(true)}>
              Delete All…
            </Button>
          </div>
        </SettingRow>
      </Section>

      {state && <AiCommands state={state} onChanged={load} />}
      {state && (
        <AiTools
          tools={state.tools}
          onChanged={(tools) => setState((current) => current && { ...current, tools })}
        />
      )}
      {state && <PresetsSettings models={state.models} tools={state.tools} />}
      {state && <ProvidersSettings />}
      {state && <McpSettings />}

      {deleting && (
        <ConfirmDialog
          title={`Delete ${deleting.title}?`}
          message={`This frees ${formatBytes(deleting.onDisk ?? 0)}. You can download it again later.`}
          confirmLabel="Delete"
          destructive
          onCancel={() => setDeleting(null)}
          onConfirm={() => {
            const id = deleting.id;
            setDeleting(null);
            void run(() => backend.deleteModel(id));
          }}
        />
      )}
      {clearing && (
        <ConfirmDialog
          title="Delete every chat?"
          message="Conversations cannot be brought back."
          confirmLabel="Delete All"
          destructive
          onCancel={() => setClearing(false)}
          onConfirm={() => {
            setClearing(false);
            void run(backend.clearChats);
          }}
        />
      )}
    </>
  );
}

function ModelRow({
  model,
  progress,
  recommended,
  memoryGb,
  onDownload,
  onCancel,
  onDelete,
  onLicense,
}: {
  model: AiModel;
  progress: ModelProgress | null;
  recommended: boolean;
  memoryGb: number | null;
  onDownload(): void;
  onCancel(): void;
  onDelete(): void;
  onLicense(): void;
}) {
  const state = model.status.state;
  const total = progress?.total ?? model.size ?? 0;
  const done = progress?.downloaded ?? 0;
  const tooBig = memoryGb !== null && model.minRamGb > memoryGb;
  return (
    <div className={styles.model} id={`model-${model.id}`}>
      <Glyph name="bot" size={20} />
      <div className={styles.modelText}>
        <div className={styles.modelTitle}>
          <span>{model.title}</span>
          {recommended && <Tag color="blue">Recommended</Tag>}
          {model.inUse && <Tag color="green">In Use</Tag>}
        </div>
        <p className={styles.modelMeta}>
          {model.family} · {model.quantization} · needs {model.minRamGb} GB of memory ·{" "}
          <button type="button" className={styles.inlineButton} onClick={onLicense}>
            {model.license}
          </button>
        </p>
        {model.description && <p className={styles.modelDescription}>{model.description}</p>}
        <p className={styles.modelStatus} aria-live="polite">
          {statusText(model, progress)}
          {tooBig && !progress && " · more memory than this computer has"}
        </p>
        {progress && (
          <progress
            className={styles.progress}
            max={total || 1}
            value={progress.verifying ? undefined : done}
            aria-label={`Downloading ${model.title}`}
          />
        )}
        {model.error && (
          <p className={pageStyles.rowProblem} role="alert">
            {model.error}
          </p>
        )}
      </div>
      <div className={styles.buttons}>
        {progress ? (
          <Button onClick={onCancel}>{progress.verifying ? "Checking…" : "Pause"}</Button>
        ) : state === "installed" ? (
          <Button onClick={onDelete}>Delete</Button>
        ) : (
          <>
            <Button variant="primary" onClick={onDownload}>
              {state === "partial" ? "Resume" : state === "updateAvailable" ? "Update" : "Download"}
            </Button>
            {(state === "partial" || state === "updateAvailable") && (
              <Button onClick={onDelete}>Delete</Button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** The user's AI commands in `ai-commands.toml`: listed, added, edited and removed. */
function AiCommands({ state, onChanged }: { state: AiState; onChanged(): void }) {
  const { backend } = useSettings();
  const [editing, setEditing] = useState<{ id: string | null; fields: AiCommandFields } | null>(
    null,
  );
  const [problem, setProblem] = useState<string | null>(null);
  const [removing, setRemoving] = useState<AiCommandRow | null>(null);

  const save = async () => {
    if (!editing) return;
    try {
      if (editing.id === null) await backend.addAiCommand(editing.fields);
      else await backend.updateAiCommand(editing.id, editing.fields);
      setEditing(null);
      setProblem(null);
      onChanged();
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };

  return (
    <Section
      title="AI Commands"
      description={
        <>
          Your own prompts, run from search on the selected text. Write <code>{"{selection}"}</code>
          , <code>{"{clipboard}"}</code> or <code>{'{argument name="Language"}'}</code> where the
          text goes.
        </>
      }
    >
      <div id={rowAnchor("ai-commands")}>
        {state.problems.map((message) => (
          <p key={message} className={pageStyles.problemLine} role="alert">
            {message}
          </p>
        ))}
        {state.commands.map((command) => (
          <div key={command.id} className={styles.command}>
            <span className={styles.commandIcon} aria-hidden="true">
              {command.fields.icon || <Glyph name="sparkles" size={16} />}
            </span>
            <div className={styles.modelText}>
              <span className={styles.commandName}>{command.fields.name}</span>
              <span className={styles.commandPrompt}>{command.fields.prompt}</span>
            </div>
            <div className={styles.buttons}>
              <Button
                onClick={() => {
                  setProblem(null);
                  setEditing({ id: command.id, fields: { ...command.fields } });
                }}
              >
                Edit
              </Button>
              <Button onClick={() => setRemoving(command)}>Remove</Button>
            </div>
          </div>
        ))}
        {editing ? (
          <CommandEditor
            fields={editing.fields}
            problem={problem}
            isNew={editing.id === null}
            onChange={(fields) => setEditing({ ...editing, fields })}
            onCancel={() => {
              setEditing(null);
              setProblem(null);
            }}
            onSave={() => void save()}
          />
        ) : (
          <div className={styles.modelsFooter}>
            <span className={pageStyles.hint}>
              <Path path={state.commandsPath} />
            </span>
            <Button
              onClick={() =>
                void backend.openConfigFile("aiCommands", "edit").catch((error: unknown) => {
                  setProblem(errorMessage(error));
                })
              }
            >
              Edit File
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                setProblem(null);
                setEditing({ id: null, fields: { ...EMPTY_COMMAND } });
              }}
            >
              Add Command
            </Button>
          </div>
        )}
      </div>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.fields.name}”?`}
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            backend
              .removeAiCommand(id)
              .then(onChanged)
              .catch((error: unknown) => setProblem(errorMessage(error)));
          }}
        />
      )}
    </Section>
  );
}

/** Who offers a tool, for its row. */
export function toolSource(tool: ToolInfo): string {
  switch (tool.source.kind) {
    case "spellbar":
      return "Spellbar";
    case "plugin":
      return tool.source.name;
    case "mcp":
      return `MCP · ${tool.source.server}`;
  }
}

/** The tools the model may call in chat, grouped by who offers them, each with its policy. */
function AiTools({ tools, onChanged }: { tools: ToolInfo[]; onChanged(tools: ToolInfo[]): void }) {
  const { backend } = useSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const change = (tool: ToolInfo, policy: ToolPolicy) => {
    setProblem(null);
    backend
      .setToolPolicy(tool.key, policy === tool.defaultPolicy ? null : policy)
      .then(onChanged)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };
  return (
    <Section
      title="Tools"
      description="What the model may do for you in chat. Calls that ask show a card where you allow or deny them; every call is in the Privacy Dashboard's audit log."
    >
      <div id={rowAnchor("ai-tools")}>
        {problem && (
          <p className={pageStyles.problemLine} role="alert">
            {problem}
          </p>
        )}
        {tools.length === 0 && <p className={pageStyles.hint}>No tools yet.</p>}
        {tools.map((tool) => (
          <div key={tool.key} className={styles.command}>
            <span className={styles.commandIcon} aria-hidden="true">
              <Glyph name={tool.source.kind === "spellbar" ? "wrench" : "blocks"} size={16} />
            </span>
            <div className={styles.modelText}>
              <span className={styles.commandName}>
                {tool.title} <Tag>{toolSource(tool)}</Tag>
              </span>
              <span className={styles.commandPrompt}>{tool.description}</span>
              {tool.capabilities.length > 0 && (
                <span className={styles.toolCapabilities}>{tool.capabilities.join(" · ")}</span>
              )}
            </div>
            <Select
              id={`ai-tool-${tool.key}`}
              label={`${tool.title}: approval`}
              value={tool.policy}
              options={TOOL_POLICIES}
              onChange={(policy) => change(tool, policy)}
            />
          </div>
        ))}
      </div>
    </Section>
  );
}

function CommandEditor({
  fields,
  problem,
  isNew,
  onChange,
  onCancel,
  onSave,
}: {
  fields: AiCommandFields;
  problem: string | null;
  isNew: boolean;
  onChange(fields: AiCommandFields): void;
  onCancel(): void;
  onSave(): void;
}) {
  const id = useId();
  const set = <K extends keyof AiCommandFields>(key: K, value: AiCommandFields[K]) =>
    onChange({ ...fields, [key]: value });
  // In every field: Escape cancels, mod+Enter saves.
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
  return (
    <div className={styles.editor}>
      <label className={styles.field} htmlFor={`${id}-name`}>
        <span>Name</span>
        <input
          id={`${id}-name`}
          className={styles.input}
          value={fields.name}
          placeholder="Reply Politely"
          // biome-ignore lint/a11y/noAutofocus: the editor opened to type a command.
          autoFocus
          onKeyDown={onKeyDown}
          onChange={(event) => set("name", event.target.value)}
        />
      </label>
      <label className={styles.field} htmlFor={`${id}-prompt`}>
        <span>Prompt</span>
        <textarea
          id={`${id}-prompt`}
          className={styles.input}
          rows={4}
          value={fields.prompt}
          placeholder={"Write a polite reply to this message:\n\n{selection}"}
          onKeyDown={onKeyDown}
          onChange={(event) => set("prompt", event.target.value)}
        />
      </label>
      <label className={styles.field} htmlFor={`${id}-system`}>
        <span>Instructions for the model (optional)</span>
        <textarea
          id={`${id}-system`}
          className={styles.input}
          rows={2}
          value={fields.system}
          placeholder="Answer with the reply only."
          onKeyDown={onKeyDown}
          onChange={(event) => set("system", event.target.value)}
        />
      </label>
      <div className={styles.fieldRow}>
        <label className={styles.field} htmlFor={`${id}-output`}>
          <span>Answer</span>
          <Select
            id={`${id}-output`}
            value={fields.output}
            options={OUTPUTS}
            onChange={(value) => set("output", value)}
          />
        </label>
        <label className={styles.field} htmlFor={`${id}-icon`}>
          <span>Emoji</span>
          <input
            id={`${id}-icon`}
            className={styles.input}
            value={fields.icon}
            placeholder="✉️"
            maxLength={8}
            onKeyDown={onKeyDown}
            onChange={(event) => set("icon", event.target.value)}
          />
        </label>
      </div>
      {problem && (
        <p className={pageStyles.rowProblem} role="alert">
          {problem}
        </p>
      )}
      <div className={styles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {isNew ? "Add Command" : "Save"}
        </Button>
      </div>
    </div>
  );
}
