import { useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  NumberField,
  Path,
  Section,
  Segmented,
  SettingRow,
  Switch,
} from "../controls";
import { formatBytes, timeAgo, useNow } from "../privacy";
import type {
  BackupInfo,
  BackupReason,
  ConflictKind,
  FileChange,
  FileClass,
  ImportPreview,
  LocalSettings,
  MoveChoice,
  MovePreview,
  Resolution,
  SyncConflict,
  SyncOutcome,
  SyncState,
} from "../types";
import { ChangeList } from "./ChangeList";
import styles from "./SyncPage.module.css";

/** "1 file", "3 files"; `noun` names them otherwise ("changed file", "local change"). */
export function fileCount(count: number, noun = "file"): string {
  return `${count.toLocaleString()} ${count === 1 ? noun : `${noun}s`}`;
}

/** How each class of file is shown. */
const CLASS_TEXT: Record<FileClass, { label: string; tone: string }> = {
  synced: { label: "Syncs", tone: "green" },
  local: { label: "This computer only", tone: "blue" },
  secret: { label: "Never copied", tone: "red" },
};

const REASON_TEXT: Record<BackupReason, string> = {
  scheduled: "Scheduled",
  manual: "Made by hand",
  "before-import": "Before an import",
  "before-restore": "Before a restore",
  "before-sync": "Before a sync",
  "before-move": "Before the folder moved",
  "before-pack": "Before a pack changed",
};

const CONFLICT_TEXT: Record<ConflictKind, string> = {
  "both-changed": "Both computers changed the same lines.",
  "both-added": "Both computers made this file, with different contents.",
  "deleted-here": "This computer deleted the file; the other one changed it.",
  "deleted-there": "The other computer deleted the file; this one changed it.",
};

/** Names of the tables of settings.toml, for people. */
const TABLE_TEXT: Record<string, string> = {
  general: "General",
  appearance: "Appearance",
  bar: "Bar",
  "hyper-key": "Hyper Key",
  fallbacks: "Fallback Commands",
  clipboard: "Clipboard",
  files: "Files",
  browsers: "Browsers",
  automations: "Scripts & Automations",
  developer: "Developer",
  contacts: "Contacts",
  calendar: "Calendar",
  "window-management": "Window Management",
  notes: "Notes",
  focus: "Focus",
  ai: "AI",
  plugins: "Plugins",
  advanced: "Advanced",
};

const MARKERS = /^(<{7}|={7}|>{7})( |$)/m;

/** What a sync did, for a line under the button. */
export function outcomeText(outcome: SyncOutcome): string {
  if (outcome.kind === "upToDate") return "Everything is up to date.";
  if (outcome.kind === "conflicts")
    return `${fileCount(outcome.conflicts.length)} changed on both computers. Decide below; nothing was written yet.`;
  const pulled = outcome.pulled.length
    ? `Brought ${fileCount(outcome.pulled.length, "changed file")} from the other computer`
    : "Nothing new from the other computer";
  return `${pulled}${outcome.pushed ? " and sent this computer's changes." : "."}`;
}

/** A one-line description of a backup. */
function backupMeta(backup: BackupInfo, now: number): string {
  return [
    timeAgo(backup.createdMs, now),
    backup.machine,
    fileCount(backup.files),
    formatBytes(backup.size),
  ].join(" · ");
}

/** Runs work with a busy marker; shows what it did or why it failed, then reads state again. */
type Run = (what: string, work: () => Promise<unknown>) => void;

/**
 * Settings › Sync & Backup (SET-4, SET-5): where the config folder is and which of its files
 * sync, git sync with conflicts decided here, settings for this computer only, import and
 * export, and automatic backups with restore.
 */
export function SyncPage() {
  const { backend } = useSettings();
  const [sync, setSync] = useState<SyncState | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .syncState()
      .then((next) => {
        setSync(next);
        setProblem(null);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(load, [load]);
  useEffect(() => backend.onSyncChanged(load), [backend, load]);
  // A sync service can drop a conflicted copy or new backups appear while the window is in
  // the back: look again whenever it comes to the front.
  useEffect(() => {
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [load]);

  const run: Run = (what, work) => {
    setBusy(what);
    setNotice(null);
    setProblem(null);
    work()
      .then((done) => {
        if (typeof done === "string") setNotice(done);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)))
      .finally(() => {
        setBusy(null);
        load();
      });
  };

  if (!sync) return problem ? <Banner tone="danger">{problem}</Banner> : null;
  const save = (settings: LocalSettings) =>
    backend
      .saveSyncSettings(settings)
      .then(() => {
        load();
        return null;
      })
      .catch((error: unknown) => errorMessage(error));

  return (
    <>
      <p className={styles.quiet} style={{ marginBottom: "var(--g-space-4)" }}>
        Your settings are plain files in one folder. Keep that folder in a synced folder or a git
        repository to share it between computers; backups of it stay on this computer.
      </p>
      {problem ? <Banner tone="danger">{problem}</Banner> : null}
      {notice ? <Banner tone="info">{notice}</Banner> : null}
      <FolderSection sync={sync} run={run} busy={busy} />
      <GitSection sync={sync} run={run} busy={busy} save={save} />
      <CopiesSection sync={sync} run={run} />
      <MachineSection sync={sync} run={run} />
      <ArchiveSection run={run} busy={busy} />
      <BackupsSection sync={sync} run={run} busy={busy} save={save} />
      <FilesSection sync={sync} />
    </>
  );
}

function FolderSection({ sync, run, busy }: { sync: SyncState; run: Run; busy: string | null }) {
  const { backend } = useSettings();
  const [preview, setPreview] = useState<MovePreview | null>(null);
  const [choice, setChoice] = useState<MoveChoice>("copy-mine");
  const fromEnvironment = sync.configSource === "environment";

  const prepare = (folder: string | null) => {
    if (!folder) return;
    run("move-preview", async () => {
      const next = await backend.previewMove(folder);
      setChoice(next.hasSettings ? "use-theirs" : "copy-mine");
      setPreview(next);
    });
  };

  return (
    <Section title="Configuration Folder">
      <SettingRow
        id="sync-folder"
        label="Folder"
        description={
          <>
            {fromEnvironment
              ? "Set by SPELLBAR_CONFIG_DIR, so it cannot be moved here."
              : sync.configSource === "chosen"
                ? "Chosen here. Put it in a synced folder (any sync service) to share it."
                : "The system's place for app settings."}{" "}
            <Path path={sync.configDir} />
          </>
        }
      >
        <div className={styles.inline}>
          <Button
            disabled={fromEnvironment || busy === "move-preview"}
            onClick={() => void backend.pickFolder("Move the configuration folder").then(prepare)}
          >
            Move…
          </Button>
          {sync.configSource === "chosen" ? (
            <Button variant="quiet" onClick={() => prepare(sync.defaultConfigDir)}>
              Use Default
            </Button>
          ) : null}
        </div>
      </SettingRow>
      {preview ? (
        <ConfirmDialog
          wide
          title="Move the configuration folder?"
          message={
            <>
              Spellbar backs up this computer's files, switches to <Path path={preview.target} />{" "}
              and restarts.
            </>
          }
          confirmLabel="Move and Restart"
          onCancel={() => setPreview(null)}
          onConfirm={() => {
            const { target } = preview;
            setPreview(null);
            run("move", async () => {
              await backend.moveConfigFolder(target, choice);
            });
          }}
        >
          {preview.hasSettings ? (
            <div className={styles.stack}>
              <p className={styles.quiet}>
                The folder holds {fileCount(preview.theirFiles, "settings file")} already
                {preview.isRepository ? " and is a git repository" : ""}.
              </p>
              <Segmented<MoveChoice>
                label="Which settings to keep"
                value={choice}
                options={[
                  { value: "use-theirs", label: "Use the folder's settings" },
                  { value: "copy-mine", label: "Copy this computer's settings" },
                ]}
                onChange={setChoice}
              />
              {choice === "copy-mine" ? (
                <ChangeList changes={preview.replaced} empty="The files there are the same." />
              ) : (
                <p className={styles.quiet}>
                  This computer's settings stay in a backup you can restore.
                </p>
              )}
            </div>
          ) : (
            <p className={styles.quiet}>
              The folder is empty: this computer's settings are copied.
            </p>
          )}
        </ConfirmDialog>
      ) : null}
    </Section>
  );
}

function FilesSection({ sync }: { sync: SyncState }) {
  return (
    <Section
      title="Files That Sync"
      description="What goes along when the folder syncs, is exported or put in git. Files Spellbar does not know stay on this computer."
    >
      <div id="setting-sync-files">
        <table className={styles.rules}>
          <thead>
            <tr>
              <th>File</th>
              <th>What it holds</th>
              <th>Treatment</th>
            </tr>
          </thead>
          <tbody>
            {sync.rules.map((rule) => (
              <tr key={rule.pattern}>
                <td>
                  <code>{rule.pattern}</code>
                </td>
                <td>{rule.what}</td>
                <td>
                  <span className={styles.tag} data-tone={CLASS_TEXT[rule.class].tone}>
                    {CLASS_TEXT[rule.class].label}
                  </span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Section>
  );
}

function GitSection({
  sync,
  run,
  busy,
  save,
}: {
  sync: SyncState;
  run: Run;
  busy: string | null;
  save(settings: LocalSettings): Promise<string | null>;
}) {
  const { backend } = useSettings();
  const now = useNow();
  const { git, settings } = sync;
  const [url, setUrl] = useState("");
  const [branch, setBranch] = useState("main");
  const [token, setToken] = useState("");
  const [newToken, setNewToken] = useState("");
  const [forgetting, setForgetting] = useState(false);
  const connected = git.repo.remote !== null;

  const status = git.conflicts.length
    ? `Waiting for you to decide ${fileCount(git.conflicts.length)} below`
    : git.lastError
      ? `Last sync failed: ${git.lastError}`
      : git.lastSyncMs
        ? `Synced ${timeAgo(git.lastSyncMs, now)}${git.lastSummary ? ` · ${git.lastSummary}` : ""}`
        : "Not synced yet";

  return (
    <Section
      title="Git Sync"
      description="Commits the synced files and pulls and pushes them with the built-in git client. HTTPS takes a token from the system's credential store or your git credential helper; SSH uses your SSH agent."
    >
      {!connected ? (
        <div className={styles.form} id="setting-sync-git">
          <label className={styles.field}>
            Repository
            <input
              value={url}
              placeholder="git@github.com:you/spellbar-settings.git"
              onChange={(event) => setUrl(event.target.value)}
              spellCheck={false}
            />
          </label>
          <label className={styles.field}>
            Branch
            <input
              value={branch}
              onChange={(event) => setBranch(event.target.value)}
              spellCheck={false}
            />
          </label>
          <label className={`${styles.field} ${styles.wideField}`}>
            Access token for HTTPS (optional, kept in the system's credential store)
            <input
              type="password"
              value={token}
              onChange={(event) => setToken(event.target.value)}
              autoComplete="off"
            />
          </label>
          <div className={styles.formButtons}>
            <Button
              variant="primary"
              disabled={!url.trim() || !branch.trim() || busy === "connect"}
              onClick={() =>
                run("connect", async () => {
                  const outcome = await backend.connectGit(
                    url.trim(),
                    branch.trim(),
                    token.trim() || null,
                  );
                  setToken("");
                  return outcomeText(outcome);
                })
              }
            >
              {busy === "connect" ? "Connecting…" : "Connect and Sync"}
            </Button>
          </div>
        </div>
      ) : (
        <>
          <SettingRow
            id="sync-git"
            label="Repository"
            description={
              <>
                <Path>{git.repo.remote}</Path> · {git.repo.branch}
                {git.repo.head ? ` · ${git.repo.head}` : ""}
                <br />
                {status}
                {git.repo.changes.length
                  ? ` · ${fileCount(git.repo.changes.length, "local change")} to send`
                  : ""}
              </>
            }
          >
            <Button
              variant="primary"
              disabled={busy === "sync" || git.conflicts.length > 0}
              onClick={() => run("sync", async () => outcomeText(await backend.syncNow(null)))}
            >
              {busy === "sync" ? "Syncing…" : "Sync Now"}
            </Button>
          </SettingRow>
          <SettingRow
            id="sync-git-auto"
            label="Sync Automatically"
            description="At start and on a schedule. A sync with conflicts waits for you."
            controlId="sync-git-auto"
          >
            <div className={styles.inline}>
              <NumberField
                id="sync-git-interval"
                value={settings.git.intervalMinutes}
                min={5}
                max={1440}
                unit="min"
                onCommit={(intervalMinutes) =>
                  save({ ...settings, git: { ...settings.git, intervalMinutes } })
                }
              />
              <Switch
                id="sync-git-auto"
                checked={settings.git.autoSync}
                onChange={(autoSync) =>
                  void save({ ...settings, git: { ...settings.git, autoSync } })
                }
              />
            </div>
          </SettingRow>
          <SettingRow
            id="sync-git-token"
            label="Access Token"
            description={
              git.hasToken
                ? "Kept in the system's credential store, never in the synced files."
                : "None stored: HTTPS asks your git credential helper; SSH uses your agent."
            }
          >
            {git.hasToken ? (
              <Button variant="danger" onClick={() => setForgetting(true)}>
                Forget
              </Button>
            ) : (
              <div className={styles.inline}>
                <label className={styles.field}>
                  <input
                    type="password"
                    aria-label="New access token"
                    value={newToken}
                    onChange={(event) => setNewToken(event.target.value)}
                    autoComplete="off"
                  />
                </label>
                <Button
                  disabled={!newToken.trim()}
                  onClick={() =>
                    run("token", async () => {
                      await backend.setGitToken(newToken.trim());
                      setNewToken("");
                      return "Token saved";
                    })
                  }
                >
                  Save
                </Button>
              </div>
            )}
          </SettingRow>
        </>
      )}
      {git.conflicts.length ? (
        <ConflictResolver
          key={git.conflicts.map((c) => c.path).join("\n")}
          conflicts={git.conflicts}
          run={run}
          busy={busy}
        />
      ) : null}
      {forgetting ? (
        <ConfirmDialog
          title="Forget the access token?"
          message="Syncing over HTTPS then needs your git credential helper."
          confirmLabel="Forget"
          destructive
          onCancel={() => setForgetting(false)}
          onConfirm={() => {
            setForgetting(false);
            run("token", async () => {
              await backend.setGitToken(null);
              return "Token forgotten";
            });
          }}
        />
      ) : null}
    </Section>
  );
}

type Choice = "ours" | "theirs" | "edited";

/** Each conflicting file with both versions; the sync finishes once every one is decided. */
export function ConflictResolver({
  conflicts,
  run,
  busy,
}: {
  conflicts: SyncConflict[];
  run: Run;
  busy: string | null;
}) {
  const { backend } = useSettings();
  const headingId = useId();
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  const [texts, setTexts] = useState<Record<string, string>>(() =>
    Object.fromEntries(conflicts.map((conflict) => [conflict.path, conflict.marked ?? ""])),
  );
  const pending = conflicts.filter((conflict) => {
    const choice = choices[conflict.path];
    if (!choice) return true;
    return choice === "edited" && MARKERS.test(texts[conflict.path] ?? "");
  });

  const finish = () =>
    run("resolve", async () => {
      const decisions = conflicts.map((conflict) => {
        const choice = choices[conflict.path] ?? "ours";
        const resolution: Resolution =
          choice === "edited"
            ? { kind: "edited", text: texts[conflict.path] ?? "" }
            : { kind: choice };
        return { path: conflict.path, resolution };
      });
      return outcomeText(await backend.syncNow(decisions));
    });

  return (
    <section id="setting-sync-conflicts-git" aria-labelledby={headingId}>
      <h3 id={headingId} className={styles.conflictsTitle}>
        {conflicts.length === 1 ? "1 Conflict" : `${conflicts.length} Conflicts`}
      </h3>
      <p className={styles.conflictsIntro}>
        These files changed on this computer and on another one since the last sync. Choose which
        version to keep for each, or edit a text file into one; the sync finishes once every file is
        decided.
      </p>
      {conflicts.map((conflict) => {
        const choice = choices[conflict.path];
        const options: { value: Choice; label: string }[] = [
          { value: "ours", label: "Keep this computer's" },
          { value: "theirs", label: "Take the other's" },
          ...(conflict.binary || conflict.marked === null
            ? []
            : [{ value: "edited" as const, label: "Edit" }]),
        ];
        return (
          <div key={conflict.path} className={styles.conflict}>
            <div className={styles.conflictHead}>
              <div className={styles.stack} style={{ alignItems: "flex-start" }}>
                <Path>{conflict.path}</Path>
                <span className={styles.quiet}>{CONFLICT_TEXT[conflict.kind]}</span>
              </div>
              <Segmented<Choice>
                label={`Decide ${conflict.path}`}
                value={choice ?? ("" as Choice)}
                options={options}
                onChange={(next) =>
                  setChoices((current) => ({ ...current, [conflict.path]: next }))
                }
              />
            </div>
            {choice === "edited" ? (
              <>
                <textarea
                  className={styles.editor}
                  aria-label={`Merged ${conflict.path}`}
                  value={texts[conflict.path] ?? ""}
                  onChange={(event) =>
                    setTexts((current) => ({ ...current, [conflict.path]: event.target.value }))
                  }
                  spellCheck={false}
                />
                {MARKERS.test(texts[conflict.path] ?? "") ? (
                  <p className={styles.itemNote}>
                    Remove the conflict markers (&lt;&lt;&lt;&lt;&lt;&lt;&lt;, =======,
                    &gt;&gt;&gt;&gt;&gt;&gt;&gt;) to use this text.
                  </p>
                ) : null}
              </>
            ) : (
              <div className={styles.sides}>
                <div className={styles.side} data-chosen={choice === "ours" || undefined}>
                  This computer
                  <pre>{conflict.binary ? "(not text)" : (conflict.ours ?? "(deleted)")}</pre>
                </div>
                <div className={styles.side} data-chosen={choice === "theirs" || undefined}>
                  The other computer
                  <pre>{conflict.binary ? "(not text)" : (conflict.theirs ?? "(deleted)")}</pre>
                </div>
              </div>
            )}
          </div>
        );
      })}
      <div className={styles.footer}>
        <p className={styles.quiet}>
          {pending.length
            ? `${pending.length} of ${fileCount(conflicts.length)} left to decide.`
            : "A backup is made before the merged files are written."}
        </p>
        <Button
          variant="primary"
          disabled={pending.length > 0 || busy === "resolve"}
          onClick={finish}
        >
          {busy === "resolve" ? "Syncing…" : "Finish Sync"}
        </Button>
      </div>
    </section>
  );
}

function CopiesSection({ sync, run }: { sync: SyncState; run: Run }) {
  const { backend } = useSettings();
  return (
    <Section
      title="Conflicted Copies"
      description="Copies a sync service made when two computers changed a file at once. Use one in place of the file, or delete it."
    >
      <div id="setting-sync-conflicts">
        {sync.conflictCopies.length === 0 ? (
          <p className={styles.quiet} style={{ padding: "var(--g-space-3) var(--g-space-4)" }}>
            None found.
          </p>
        ) : (
          <ul className={styles.list}>
            {sync.conflictCopies.map((copy) => (
              <li key={copy.copy} className={styles.listRow}>
                <div className={styles.listMain}>
                  <span className={styles.listTitle}>{copy.copy}</span>
                  <span className={styles.listMeta}>A copy of {copy.original}</span>
                  {copy.change ? <ChangeList changes={[copy.change]} /> : null}
                </div>
                <Button
                  onClick={() =>
                    run("copy", async () => {
                      await backend.resolveConflictCopy(copy.copy, true);
                      return `${copy.original} now has the copy's contents`;
                    })
                  }
                >
                  Use Copy
                </Button>
                <Button
                  variant="danger"
                  onClick={() =>
                    run("copy", async () => {
                      await backend.resolveConflictCopy(copy.copy, false);
                      return "Copy deleted";
                    })
                  }
                >
                  Delete
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Section>
  );
}

function MachineSection({ sync, run }: { sync: SyncState; run: Run }) {
  const { backend, state } = useSettings();
  const key = sync.machineKey;
  return (
    <Section
      title="This Computer"
      description={
        key ? (
          <>
            Checked groups of settings are kept for this computer only, in{" "}
            <code>[machine.{key}.…]</code> of settings.toml, so they sync without changing other
            computers. <code>[os.linux.…]</code>, <code>[os.macos.…]</code> and{" "}
            <code>[os.windows.…]</code> work the same for each system.
          </>
        ) : (
          "This computer has no name to keep settings under."
        )
      }
    >
      <div id="setting-sync-machine">
        <SettingRow
          id="sync-machine-name"
          label="Computer Name"
          description={
            key ? (
              <>
                Its settings are kept under <code>{key}</code> in settings.toml.
              </>
            ) : undefined
          }
        >
          <span className={styles.machineName}>{sync.machine}</span>
        </SettingRow>
        {key ? (
          <fieldset className={styles.tables} aria-label="Settings kept for this computer">
            {sync.tables.map((table) => (
              <label key={table}>
                <input
                  type="checkbox"
                  checked={state.pinned.includes(table)}
                  onChange={(event) => {
                    const pinned = event.target.checked;
                    run("pin", () => backend.pinSettingsTable(table, pinned));
                  }}
                />
                {TABLE_TEXT[table] ?? table}
              </label>
            ))}
          </fieldset>
        ) : null}
        {state.overrides.length ? (
          <SettingRow
            id="sync-machine-overrides"
            label="Values Kept Apart"
            description={state.overrides
              .map(
                (entry) =>
                  `${entry.key} (${entry.layer === "machine" ? "this computer" : "this system"})`,
              )
              .join(", ")}
          />
        ) : null}
      </div>
    </Section>
  );
}

function ArchiveSection({ run, busy }: { run: Run; busy: string | null }) {
  const { backend } = useSettings();
  const [importing, setImporting] = useState<{
    path: string;
    preview: ImportPreview;
    selected: Set<string>;
  } | null>(null);

  return (
    <Section title="Import and Export">
      <SettingRow
        id="sync-archive"
        label="Settings File"
        description="All synced files in one .spellbar-settings file, to move to another computer. Tokens and keys are never in it."
      >
        <div className={styles.inline}>
          <Button
            disabled={busy === "export"}
            onClick={() =>
              run("export", async () => {
                const path = await backend.pickSettingsExport();
                if (!path) return null;
                const files = await backend.exportSettings(path);
                return `Exported ${fileCount(files)}`;
              })
            }
          >
            Export…
          </Button>
          <Button
            disabled={busy === "import-preview"}
            onClick={() =>
              run("import-preview", async () => {
                const path = await backend.pickSettingsImport();
                if (!path) return null;
                const preview = await backend.previewImport(path);
                setImporting({
                  path,
                  preview,
                  selected: new Set(preview.changes.map((change) => change.path)),
                });
              })
            }
          >
            Import…
          </Button>
        </div>
      </SettingRow>
      {importing ? (
        <ConfirmDialog
          wide
          title="Import settings?"
          message={`Exported on ${importing.preview.machine} with Spellbar ${importing.preview.appVersion}, ${fileCount(importing.preview.files)}. Checked files are replaced after a backup.`}
          confirmLabel="Import"
          confirmDisabled={importing.selected.size === 0}
          onCancel={() => setImporting(null)}
          onConfirm={() => {
            const { path, selected } = importing;
            setImporting(null);
            run("import", async () => {
              const changed = await backend.importSettings(path, [...selected]);
              return `Imported ${fileCount(changed.length)}`;
            });
          }}
        >
          <ChangeList
            changes={importing.preview.changes}
            selected={importing.selected}
            onToggle={(path, on) => {
              const selected = new Set(importing.selected);
              if (on) selected.add(path);
              else selected.delete(path);
              setImporting({ ...importing, selected });
            }}
            empty="The file has the same settings as this computer."
          />
        </ConfirmDialog>
      ) : null}
    </Section>
  );
}

function BackupsSection({
  sync,
  run,
  busy,
  save,
}: {
  sync: SyncState;
  run: Run;
  busy: string | null;
  save(settings: LocalSettings): Promise<string | null>;
}) {
  const { backend } = useSettings();
  const now = useNow();
  const { settings } = sync;
  const [restoring, setRestoring] = useState<{
    backup: BackupInfo;
    changes: FileChange[];
    selected: Set<string>;
  } | null>(null);
  const [deleting, setDeleting] = useState<BackupInfo | null>(null);
  const backups = (patch: Partial<LocalSettings["backups"]>) =>
    save({ ...settings, backups: { ...settings.backups, ...patch } });

  return (
    <Section
      title="Backups"
      description={
        <>
          Snapshots of the config folder on this computer, also made before imports, restores,
          syncs, moves and pack changes. <Path path={sync.backupsDir} />
        </>
      }
    >
      <SettingRow
        id="backups"
        label="Back Up Automatically"
        description="Skipped when nothing changed since the newest backup."
        controlId="backups-enabled"
      >
        <div className={styles.inline}>
          <NumberField
            id="backups-interval"
            label="Back up every so many hours"
            value={settings.backups.intervalHours}
            min={1}
            max={168}
            unit="h"
            onCommit={(intervalHours) => backups({ intervalHours })}
          />
          <Switch
            id="backups-enabled"
            checked={settings.backups.enabled}
            onChange={(enabled) => void backups({ enabled })}
          />
        </div>
      </SettingRow>
      <SettingRow
        id="backups-retention"
        label="Keep"
        stacked
        description="The newest backups, then the newest of each day and of each week. Backups made by hand stay until you delete them."
      >
        <div className={styles.inline}>
          <NumberField
            id="backups-keep-last"
            label="Newest backups to keep"
            value={settings.backups.keepLast}
            min={1}
            max={1000}
            unit="newest"
            onCommit={(keepLast) => backups({ keepLast })}
          />
          <NumberField
            id="backups-days"
            label="Days to keep a backup of each day"
            value={settings.backups.days}
            min={0}
            max={365}
            unit="days"
            onCommit={(days) => backups({ days })}
          />
          <NumberField
            id="backups-weeks"
            label="Weeks to keep a backup of each week"
            value={settings.backups.weeks}
            min={0}
            max={520}
            unit="weeks"
            onCommit={(weeks) => backups({ weeks })}
          />
        </div>
      </SettingRow>
      <div className={styles.footer}>
        <Button variant="quiet" onClick={() => run("reveal", () => backend.revealBackups())}>
          Show Folder
        </Button>
        <Button
          disabled={busy === "backup"}
          onClick={() =>
            run("backup", async () =>
              (await backend.backupNow()) ? "Backed up" : "Nothing changed since the newest backup",
            )
          }
        >
          Back Up Now
        </Button>
      </div>
      {sync.backups.length ? (
        <ul className={styles.list} aria-label="Backups">
          {sync.backups.map((backup) => (
            <li key={backup.id} className={styles.listRow}>
              <div className={styles.listMain}>
                <span className={styles.listTitle}>
                  {REASON_TEXT[backup.reason]}
                  {backup.reason === "manual" ? (
                    <span className={styles.tag} data-tone="blue">
                      Kept
                    </span>
                  ) : null}
                </span>
                <span className={styles.listMeta}>{backupMeta(backup, now)}</span>
              </div>
              <Button
                onClick={() =>
                  run("restore-preview", async () => {
                    const changes = await backend.previewBackup(backup.id);
                    setRestoring({
                      backup,
                      changes,
                      selected: new Set(changes.map((change) => change.path)),
                    });
                  })
                }
              >
                Restore…
              </Button>
              <Button variant="quiet" onClick={() => setDeleting(backup)}>
                Delete
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <p className={styles.quiet} style={{ padding: "var(--g-space-3) var(--g-space-4)" }}>
          No backups yet.
        </p>
      )}
      {restoring ? (
        <ConfirmDialog
          wide
          title="Restore this backup?"
          message={`${REASON_TEXT[restoring.backup.reason]}, ${backupMeta(restoring.backup, now)}. Checked files go back to how they were; the current ones are backed up first.${restoring.changes.some((change) => change.kind === "removed") ? " Files made since this backup are deleted." : ""}`}
          confirmLabel="Restore"
          confirmDisabled={restoring.selected.size === 0}
          onCancel={() => setRestoring(null)}
          onConfirm={() => {
            const { backup, selected } = restoring;
            setRestoring(null);
            run("restore", async () => {
              const changed = await backend.restoreBackup(backup.id, [...selected]);
              return `Restored ${fileCount(changed.length)}`;
            });
          }}
        >
          <ChangeList
            changes={restoring.changes}
            selected={restoring.selected}
            onToggle={(path, on) => {
              const selected = new Set(restoring.selected);
              if (on) selected.add(path);
              else selected.delete(path);
              setRestoring({ ...restoring, selected });
            }}
            empty="The config folder is the same as this backup."
          />
        </ConfirmDialog>
      ) : null}
      {deleting ? (
        <ConfirmDialog
          title="Delete this backup?"
          message={`${REASON_TEXT[deleting.reason]}, ${backupMeta(deleting, now)}.`}
          confirmLabel="Delete"
          destructive
          onCancel={() => setDeleting(null)}
          onConfirm={() => {
            const { id } = deleting;
            setDeleting(null);
            run("delete", async () => {
              await backend.deleteBackup(id);
              return "Backup deleted";
            });
          }}
        />
      ) : null}
    </Section>
  );
}
