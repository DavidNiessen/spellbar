import { type KeyboardEvent, type ReactNode, useCallback, useEffect, useId, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { fieldErrors, formInputs, formValues } from "../../bar/model";
import { FormPane } from "../../bar/views/FormPane";
import { errorMessage } from "../../ipc/backend";
import type { FormValue } from "../../ipc/types";
import { pluginAnchor } from "../catalog";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  Path,
  rowAnchor,
  Section,
  Segmented,
  SettingRow,
  Switch,
} from "../controls";
import type {
  CapabilityDecision,
  CommandRow,
  ExtensionCommand,
  ExtensionSettings,
  FormErrors,
  InstalledPlugin,
  StorePlan,
} from "../types";
import { AliasField, HotkeyCell } from "./CommandsPage";
import styles from "./pages.module.css";
import { InstallDialog, UninstallDialog } from "./StorePage";

/** What the extension tree has selected: a plugin, or one of its commands. */
interface Selection {
  plugin: string;
  command: string | null;
}

const DECISIONS: readonly { value: CapabilityDecision; label: string }[] = [
  { value: "allow", label: "Allow" },
  { value: "ask", label: "Ask" },
  { value: "deny", label: "Don't allow" },
];

const MODES: Record<string, string> = {
  view: "Opens a view",
  "no-view": "Runs without a view",
  background: "Runs in the background",
  tray: "Shows a menu in the menu bar or tray",
};

/** "every 15 minutes", for background and tray commands. */
export function intervalText(seconds: number): string {
  const units: [number, string][] = [
    [86_400, "day"],
    [3_600, "hour"],
    [60, "minute"],
  ];
  for (const [size, unit] of units) {
    if (seconds % size === 0) {
      const count = seconds / size;
      return count === 1 ? `every ${unit}` : `every ${count} ${unit}s`;
    }
  }
  return `every ${seconds} seconds`;
}

/**
 * Settings › Extensions (EXT-3, SET-1): the loaded plugins as a tree of plugins and their
 * commands. A plugin shows what it may do and its own preferences; a command its preferences.
 */
export function ExtensionsPage() {
  const { backend, openPage } = useSettings();
  const [extensions, setExtensions] = useState<ExtensionSettings[] | null>(null);
  const [installed, setInstalled] = useState<InstalledPlugin[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [selection, setSelection] = useState<Selection | null>(null);

  const load = useCallback(() => {
    backend
      .extensionList()
      .then((list) => {
        setExtensions(list);
        setProblem(null);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
    backend
      .installedPlugins()
      .then(setInstalled)
      .catch(() => setInstalled([]));
  }, [backend]);
  useEffect(load, [load]);
  useEffect(() => backend.onCommandsChanged(load), [backend, load]);

  if (problem) return <Banner tone="danger">{problem}</Banner>;
  if (!extensions) return null;
  if (extensions.length === 0) {
    return (
      <div className={styles.emptyState}>
        <p className={styles.empty}>
          No plugins are loaded. Install some from the Store, or add a folder of plugins under{" "}
          <code>[plugins] dev-folders</code> in <code>settings.toml</code> and run Reload Plugins.
        </p>
        <Button variant="primary" onClick={() => openPage("store")}>
          Open Store
        </Button>
      </div>
    );
  }

  const current = selection ?? { plugin: extensions[0]?.id ?? "", command: null };
  const extension = extensions.find((candidate) => candidate.id === current.plugin);
  const command = extension?.commands.find((candidate) => candidate.name === current.command);

  return (
    <div className={styles.extensions}>
      <nav id={rowAnchor("extensions")} className={styles.extensionTree} aria-label="Extensions">
        <ul>
          {extensions.map((item) => (
            <li key={item.id} id={rowAnchor(pluginAnchor(item.id))} data-open-on-reveal="">
              <TreeButton
                selected={current.plugin === item.id && current.command === null}
                onClick={() => setSelection({ plugin: item.id, command: null })}
              >
                <ItemIcon icon={item.icon} kind="command" iconUrl={backend.iconUrl} size={18} />
                <span>{item.name}</span>
              </TreeButton>
              <ul>
                {item.commands.map((entry) => (
                  <li key={entry.name}>
                    <TreeButton
                      selected={current.plugin === item.id && current.command === entry.name}
                      onClick={() => setSelection({ plugin: item.id, command: entry.name })}
                    >
                      <span>{entry.title}</span>
                    </TreeButton>
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ul>
      </nav>
      <div className={styles.extensionDetail}>
        {extension && command ? (
          <CommandSettings
            key={`${extension.id}/${command.name}`}
            extension={extension}
            command={command}
            onSaved={load}
          />
        ) : extension ? (
          <PluginSettings
            key={extension.id}
            extension={extension}
            installed={installed.find((candidate) => candidate.id === extension.id) ?? null}
            onChanged={load}
          />
        ) : null}
      </div>
    </div>
  );
}

function TreeButton({
  selected,
  onClick,
  children,
}: {
  selected: boolean;
  onClick(): void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className={styles.treeButton}
      aria-current={selected || undefined}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function PluginSettings({
  extension,
  installed,
  onChanged,
}: {
  extension: ExtensionSettings;
  installed: InstalledPlugin | null;
  onChanged(): void;
}) {
  const { backend } = useSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const [plan, setPlan] = useState<StorePlan | null>(null);
  const [checking, setChecking] = useState(false);
  const [uninstalling, setUninstalling] = useState(false);
  const update = () => {
    setChecking(true);
    backend
      .prepareUpdate(extension.id)
      .then(setPlan)
      .catch((error: unknown) => setProblem(errorMessage(error)))
      .finally(() => setChecking(false));
  };
  const decide = (key: string, decision: CapabilityDecision) => {
    backend
      .setExtensionCapability(extension.id, key, decision)
      .then(() => {
        setProblem(null);
        onChanged();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };
  return (
    <>
      <Section title={`${extension.name} ${extension.version}`} description={extension.description}>
        {extension.disabled ? <p className={styles.problemLine}>{extension.disabled}</p> : null}
        {installed?.revoked ? (
          <p className={styles.problemLine}>Withdrawn by its marketplace: {installed.revoked}</p>
        ) : null}
        {installed ? (
          <SettingRow
            id={`extension-${extension.id}-source`}
            label="Installed From"
            description={[installed.source, installed.pinned].filter(Boolean).join(" · ")}
          >
            <div className={styles.buttonRow}>
              {installed.update ? (
                <Button variant="primary" disabled={checking} onClick={update}>
                  {checking ? "Checking…" : `Update to ${installed.update}`}
                </Button>
              ) : null}
              <Button variant="danger" onClick={() => setUninstalling(true)}>
                Uninstall
              </Button>
            </div>
          </SettingRow>
        ) : null}
        <SettingRow id={`extension-${extension.id}-folder`} label="Folder" stacked>
          <Path path={extension.folder} />
        </SettingRow>
      </Section>
      {plan ? (
        <InstallDialog
          plan={plan}
          onDone={() => {
            setPlan(null);
            onChanged();
          }}
        />
      ) : null}
      {uninstalling ? (
        <UninstallDialog
          id={extension.id}
          name={extension.name}
          onDone={() => {
            setUninstalling(false);
            onChanged();
          }}
        />
      ) : null}
      <Section
        title="Permissions"
        description="What the plugin may do beyond its own folder. Ask shows a question in the bar the first time it tries."
      >
        {problem ? <p className={styles.problemLine}>{problem}</p> : null}
        {extension.capabilities.length === 0 ? (
          <p className={styles.problemLine} data-tone="quiet">
            This plugin asks for no permissions.
          </p>
        ) : (
          extension.capabilities.map((capability) => (
            <SettingRow
              key={capability.key}
              id={`extension-${extension.id}-${capability.key}`}
              label={capability.summary}
              description={
                capability.warning
                  ? "Broad access: allow it only if you trust the plugin."
                  : undefined
              }
            >
              <Segmented
                label={capability.summary}
                value={capability.state}
                options={DECISIONS}
                onChange={(decision) => decide(capability.key, decision)}
              />
            </SettingRow>
          ))
        )}
      </Section>
      <PreferencesForm
        title="Preferences"
        extension={extension}
        command={null}
        view={extension.preferences}
        onSaved={onChanged}
      />
    </>
  );
}

function CommandSettings({
  extension,
  command,
  onSaved,
}: {
  extension: ExtensionSettings;
  command: ExtensionCommand;
  onSaved(): void;
}) {
  const mode = MODES[command.mode] ?? command.mode;
  return (
    <>
      <Section title={command.title} description={extension.name}>
        <SettingRow id={`extension-${extension.id}-${command.name}-mode`} label="Kind">
          <span className={styles.hint}>
            {command.intervalSecs ? `${mode}, ${intervalText(command.intervalSecs)}` : mode}
          </span>
        </SettingRow>
      </Section>
      {command.command ? (
        <SearchSettings extension={extension} row={command.command} onSaved={onSaved} />
      ) : null}
      <PreferencesForm
        title="Command Preferences"
        extension={extension}
        command={command.name}
        view={command.preferences}
        onSaved={onSaved}
      />
    </>
  );
}

/**
 * A plugin command's place in search (SET-1): shown in root search or not, its alias and its
 * hotkey, saved in `commands.toml` like the rows of Settings › Commands.
 */
function SearchSettings({
  extension,
  row,
  onSaved,
}: {
  extension: ExtensionSettings;
  row: CommandRow;
  onSaved(): void;
}) {
  const { backend } = useSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const base = `extension-${extension.id}-${row.id}`;
  const problemId = useId();
  const run = async (task: Promise<void>) => {
    try {
      await task;
      setProblem(null);
      onSaved();
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };
  const describedBy = problem ? problemId : undefined;
  return (
    <Section
      title="Search"
      description="Saved in commands.toml, like the rows of Settings › Commands."
    >
      <SettingRow id={`${base}-enabled`} label="Show in Root Search">
        <Switch
          checked={row.enabled}
          label={`Show ${row.title} in root search`}
          onChange={(enabled) => void run(backend.setEnabled(row.id, enabled))}
        />
      </SettingRow>
      <SettingRow
        id={`${base}-alias`}
        label="Alias"
        description="Typing it ranks the command first."
      >
        <span className={styles.extensionAlias}>
          <AliasField
            row={row}
            describedBy={describedBy}
            onSave={(alias) => run(backend.setAlias(row.id, alias))}
            onCancel={() => setProblem(null)}
          />
        </span>
      </SettingRow>
      <SettingRow id={`${base}-hotkey`} label="Hotkey" description="Runs the command from any app.">
        <span className={styles.extensionHotkey}>
          <HotkeyCell
            row={row}
            describedBy={describedBy}
            onSave={(hotkey, mode) => run(backend.setHotkey(row.id, hotkey, mode))}
          />
        </span>
      </SettingRow>
      {problem ? (
        <p id={problemId} className={styles.problemLine} role="alert">
          {problem}
        </p>
      ) : null}
    </Section>
  );
}

function PreferencesForm({
  title,
  extension,
  command,
  view,
  onSaved,
}: {
  title: string;
  extension: ExtensionSettings;
  command: string | null;
  view: ExtensionSettings["preferences"];
  onSaved(): void;
}) {
  const { backend, platform } = useSettings();
  const [edited, setEdited] = useState<Record<string, FormValue>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [status, setStatus] = useState<string | null>(null);

  if (formInputs(view).length === 0) {
    return (
      <Section title={title}>
        <p className={styles.problemLine} data-tone="quiet">
          No preferences.
        </p>
      </Section>
    );
  }

  const save = async () => {
    setStatus(null);
    try {
      const rejected: FormErrors | null = await backend.saveExtensionPreferences(
        extension.id,
        command,
        formValues(view, edited),
      );
      if (rejected) {
        setErrors(fieldErrors(rejected.fields));
        setStatus(rejected.message);
        return;
      }
      setErrors({});
      setEdited({});
      setStatus("Saved");
      onSaved();
    } catch (error) {
      setStatus(errorMessage(error));
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void save();
    }
  };

  return (
    <Section title={title}>
      <div className={styles.extensionForm}>
        <FormPane
          view={view}
          label={`${extension.name} ${title}`}
          values={formValues(view, edited)}
          errors={errors}
          onChange={(id, value) => {
            setEdited((current) => ({ ...current, [id]: value }));
            setStatus(null);
          }}
          onKeyDown={onKeyDown}
          onFocusField={() => {}}
          platform={platform}
          onPickFiles={backend.pickFiles}
          layout="embedded"
        />
        {extension.secretsInFile &&
        formInputs(view).some((input) => input.type === "passwordField") ? (
          <p className={styles.hint} role="note">
            Passwords are stored in an encrypted file because no keyring is available.
          </p>
        ) : null}
        <div className={styles.buttonRow}>
          <Button variant="primary" onClick={() => void save()}>
            Save
          </Button>
          {status ? (
            <span className={styles.hint} role="status">
              {status}
            </span>
          ) : null}
        </div>
      </div>
    </Section>
  );
}
