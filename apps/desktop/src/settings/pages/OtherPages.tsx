import { X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, ConfirmDialog, Path, Section, Select, SettingRow, Switch } from "../controls";
import type { AppInfo, ConfigFile, LibrarySummary, LogLevel } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";
import { ReleaseNotes, UpdateRows, useUpdateState } from "./Updates";

/** Where the source code and its licenses are. */
export const PROJECT_URL = "https://github.com/DavidNiessen/spellbar";

/** Opens or reveals a file of the config folder, reporting failures in place. */
function useOpenFile() {
  const { backend } = useSettings();
  const [failure, setFailure] = useState<string | null>(null);
  const open = useCallback(
    (file: ConfigFile, mode: "reveal" | "edit") => {
      backend
        .openConfigFile(file, mode)
        .then(() => setFailure(null))
        .catch((error: unknown) => setFailure(errorMessage(error)));
    },
    [backend],
  );
  return { open, failure };
}

function useLibrary() {
  const { backend } = useSettings();
  const [summary, setSummary] = useState<LibrarySummary | null>(null);
  const load = useCallback(() => {
    backend
      .librarySummary()
      .then(setSummary)
      .catch(() => setSummary(null));
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onCommandsChanged(load);
  }, [backend, load]);
  return { summary, load };
}

function count(value: number | undefined, one: string, many: string) {
  if (value === undefined) return "";
  return `${value.toLocaleString()} ${value === 1 ? one : many}`;
}

function LibraryFilePage({
  id,
  label,
  file,
  description,
  total,
}: {
  id: string;
  label: string;
  file: ConfigFile;
  description: string;
  total: (summary: LibrarySummary) => string;
}) {
  const { summary } = useLibrary();
  const { open, failure } = useOpenFile();
  return (
    <>
      <Section>
        <SettingRow
          id={id}
          label={label}
          description={summary ? `${description} ${total(summary)}.` : description}
          problem={failure}
        >
          <Button onClick={() => open(file, "edit")}>Open File</Button>
          <Button variant="quiet" onClick={() => open(file, "reveal")}>
            Reveal
          </Button>
        </SettingRow>
      </Section>
      {summary && summary.problems.length > 0 && (
        <Section title="Problems">
          {summary.problems.map((problem) => (
            <p key={problem} className={styles.problemLine}>
              {problem}
            </p>
          ))}
        </Section>
      )}
    </>
  );
}

export function SnippetsPage() {
  return (
    <LibraryFilePage
      id="snippets-file"
      label="Snippets File"
      file="snippets"
      description="Your snippets are kept in snippets.toml. Make them with Create Snippet in the bar and change them from Search Snippets, or edit the file; changes apply at once."
      total={(summary) => count(summary.snippets, "snippet", "snippets")}
    />
  );
}

export function QuicklinksPage() {
  return (
    <LibraryFilePage
      id="quicklinks-file"
      label="Quicklinks File"
      file="quicklinks"
      description="Your quicklinks are kept in quicklinks.toml. Make them with Create Quicklink or Browse Quicklink Presets in the bar and change them from Search Quicklinks, or edit the file; changes apply at once."
      total={(summary) => count(summary.quicklinks, "quicklink", "quicklinks")}
    />
  );
}

export function ScriptsPage() {
  const { backend, platform, settings } = useSettings();
  const shortcuts = useField("automations.shortcuts-in-root");
  const { summary, load } = useLibrary();
  const [failure, setFailure] = useState<string | null>(null);
  const run = async (task: Promise<void>) => {
    try {
      await task;
      setFailure(null);
    } catch (error) {
      setFailure(errorMessage(error));
    }
    load();
  };
  const add = async () => {
    const path = await backend.pickFolder("Add a Script Folder");
    if (path) await run(backend.addScriptFolder(path));
  };
  return (
    <>
      <Section title="Scripts">
        <SettingRow
          id="script-folders"
          label="Script Folders"
          description={`Every script in these folders is a command. ${count(summary?.scripts, "script", "scripts")} found.`}
          problem={failure}
          stacked
        >
          <ul className={styles.pathList} aria-label="Script folders">
            {summary?.scriptFolders.map((folder) => (
              <li key={folder.path}>
                <Path path={folder.path} />
                {folder.isDefault && <span className={styles.hint}>Default</span>}
                {folder.problem && <span className={styles.rowProblem}>{folder.problem}</span>}
                {!folder.isDefault && (
                  <Button
                    variant="quiet"
                    aria-label={`Remove script folder ${folder.path}`}
                    onClick={() => void run(backend.removeScriptFolder(folder.path))}
                  >
                    <X size={14} aria-hidden="true" />
                  </Button>
                )}
              </li>
            ))}
          </ul>
          <div className={styles.buttonRow}>
            <Button onClick={() => void add()}>Add Folder…</Button>
            <Button
              variant="quiet"
              onClick={() => void run(backend.openConfigFile("scripts", "reveal"))}
            >
              Reveal Scripts Folder
            </Button>
          </div>
        </SettingRow>
      </Section>
      <Section title="Automations">
        {platform === "macos" ? (
          <SettingRow
            id="automations"
            label="Shortcuts in Root Search"
            description="Every shortcut from the Shortcuts app is a command you can run with input, the clipboard or the selected text. Open Automations in the bar to see them by folder next to your scripts."
            controlId="automations-shortcuts"
            problem={shortcuts.problem}
            setting={shortcuts.key}
          >
            <Switch
              id="automations-shortcuts"
              checked={settings.automations.shortcutsInRoot}
              describedBy="automations-shortcuts-description"
              onChange={(value) => void shortcuts.save({ setting: "shortcutsInRoot", value })}
            />
          </SettingRow>
        ) : (
          <SettingRow
            id="automations"
            label="Your Automations"
            description="Script commands are your automations here: any script with a header (PowerShell, Python, shell…) is a command that takes arguments. Open Automations in the bar to see and run them all."
          />
        )}
      </Section>
    </>
  );
}

const LOG_LEVELS: readonly { value: LogLevel; label: string }[] = [
  { value: "error", label: "Errors" },
  { value: "warn", label: "Warnings" },
  { value: "info", label: "Information" },
  { value: "debug", label: "Debugging" },
  { value: "trace", label: "Everything" },
];

export function AdvancedPage() {
  const { backend, settings, state, openPage } = useSettings();
  const logLevel = useField("advanced.log-level");
  const { open, failure } = useOpenFile();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  useEffect(() => {
    backend
      .appInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
  }, [backend]);

  const reset = async () => {
    setConfirming(false);
    try {
      await backend.resetAllRanking();
      setNotice("Ranking reset. Results start from their default order again.");
    } catch (error) {
      setNotice(errorMessage(error));
    }
  };

  return (
    <>
      <Section title="Files">
        <SettingRow
          id="config-folder"
          label="Configuration Folder"
          description={
            <>
              Every setting is a TOML file here, safe to edit by hand. Edits show at once. Sync &
              Backup moves it, syncs it and keeps backups. <Path path={info?.configDir ?? ""} />
            </>
          }
          problem={failure}
        >
          <Button onClick={() => open("folder", "reveal")}>Reveal</Button>
          <Button variant="quiet" onClick={() => open("settings", "edit")}>
            Edit settings.toml
          </Button>
          <Button variant="quiet" onClick={() => openPage("sync")}>
            Sync & Backup
          </Button>
        </SettingRow>
        <SettingRow
          id="log-level"
          label="Log Level"
          description="How much Spellbar writes to its log. More detail helps when reporting a problem."
          controlId="advanced-log-level"
          problem={logLevel.problem}
          setting={logLevel.key}
        >
          <Select
            id="advanced-log-level"
            value={settings.advanced.logLevel}
            options={LOG_LEVELS}
            describedBy="advanced-log-level-description"
            onChange={(value) => void logLevel.save({ setting: "logLevel", value })}
          />
          <Button variant="quiet" onClick={() => open("logs", "reveal")}>
            Show Logs
          </Button>
        </SettingRow>
      </Section>
      <Section title="Search">
        <SettingRow
          id="reset-ranking"
          label="Reset Ranking"
          description="Forgets which results you pick most, for every search and in every app, site and repository, and the quick keys you dismissed. Aliases, favorites and hotkeys stay."
        >
          <Button variant="danger" onClick={() => setConfirming(true)}>
            Reset Ranking…
          </Button>
        </SettingRow>
      </Section>
      <Section title="Setup">
        <SettingRow
          id="run-setup"
          label="Run Setup Again"
          description="Walks through the hotkey, permissions, file search and clipboard history again, as on the first start."
        >
          <Button
            onClick={() =>
              void backend
                .openOnboarding()
                .catch((error: unknown) => setNotice(errorMessage(error)))
            }
          >
            Run Setup Again
          </Button>
        </SettingRow>
      </Section>
      {notice && (
        <p className={styles.notice} role="status">
          {notice}
        </p>
      )}
      <p className={styles.hint}>
        Settings file: <Path path={state.path} />
      </p>
      {confirming && (
        <ConfirmDialog
          title="Reset ranking?"
          message="Spellbar forgets how often and how recently you picked each result. This can't be undone."
          confirmLabel="Reset Ranking"
          destructive
          onConfirm={() => void reset()}
          onCancel={() => setConfirming(false)}
        />
      )}
    </>
  );
}

export function AboutPage() {
  const { backend } = useSettings();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [updates, setUpdates] = useUpdateState();
  useEffect(() => {
    backend
      .appInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
  }, [backend]);
  return (
    <>
      <div className={styles.about}>
        <img
          className={styles.aboutIcon}
          src={`${import.meta.env.BASE_URL}spellbar.svg`}
          alt=""
          width={64}
          height={64}
        />
        <h2 className={styles.aboutName}>Spellbar</h2>
        <p className={styles.hint} id={`setting-version`}>
          Version {info?.version ?? "…"}
        </p>
      </div>
      {updates && (
        <>
          <Section title="Updates">
            <UpdateRows state={updates} setState={setUpdates} version={info?.version ?? null} />
          </Section>
          <ReleaseNotes state={updates} />
        </>
      )}
      <Section>
        <SettingRow
          id="licenses"
          label="Source Code and Licenses"
          description="Spellbar is open source. The project page lists its license and the licenses of the software it uses."
        >
          <Button onClick={() => void backend.openUrl(PROJECT_URL)}>Open Project Page</Button>
        </SettingRow>
      </Section>
    </>
  );
}
