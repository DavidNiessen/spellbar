import { RefreshCw, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, describedBy, NumberField, Path, Section, SettingRow, Switch } from "../controls";
import { IndexedFolders, useIndexedFolders } from "../IndexedFolders";
import type { ContentPhase, FileIndexStatus, IndexPhase, OwnContentIndexStatus } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

const PHASES: Record<IndexPhase, string> = {
  unavailable: "File search is not available",
  loading: "Loading the index…",
  crawling: "Indexing…",
  verifying: "Checking for changes…",
  ready: "Up to date",
};

const CONTENT_PHASES: Record<ContentPhase, string> = {
  off: "Turned off",
  waiting: "Waiting for the file index…",
  indexing: "Reading files…",
  pausedOnBattery: "Paused while on battery",
  ready: "Up to date",
};

/** The kinds of files the content index can read, as the settings name them. */
const CONTENT_KINDS = [
  { kind: "text", label: "Text and Markdown" },
  { kind: "code", label: "Source code" },
  { kind: "pdf", label: "PDF" },
  { kind: "office", label: "Office documents" },
  { kind: "images", label: "Text in images" },
] as const;

/** How often the index status is asked for while the page is open. */
const STATUS_INTERVAL_MS = 1500;

/** File search: which folders it indexes, what it leaves out, and the state of the index. */
export function FilesPage() {
  const { backend, settings } = useSettings();
  const hidden = useField("files.include-hidden");
  const contents = useField("files.contents-in-root");
  const systemContents = useField("files.system-content-search");
  const contentIndex = useField("files.content-index");
  const kinds = useField("files.content-kinds");
  const maxMb = useField("files.content-max-mb");
  const battery = useField("files.pause-on-battery");
  const excluded = useField("files.content-excluded");
  const [rebuildingContents, setRebuildingContents] = useState(false);
  const [status, setStatus] = useState<FileIndexStatus | null>(null);
  const [rules, setRules] = useState<string | null>(null);
  const [savedRules, setSavedRules] = useState<string | null>(null);
  const [rulesNote, setRulesNote] = useState<string | null>(null);
  const [rebuilding, setRebuilding] = useState(false);

  const loadStatus = useCallback(() => {
    backend
      .fileIndexStatus()
      .then(setStatus)
      .catch(() => setStatus(null));
  }, [backend]);
  useEffect(() => {
    loadStatus();
    const timer = setInterval(loadStatus, STATUS_INTERVAL_MS);
    return () => clearInterval(timer);
  }, [loadStatus]);
  useEffect(() => {
    backend
      .ignoreRules()
      .then((text) => {
        setRules(text);
        setSavedRules(text);
      })
      .catch((error: unknown) => setRulesNote(errorMessage(error)));
  }, [backend]);

  const roots = useIndexedFolders(status?.defaultRoots ?? []);
  const saveRules = async () => {
    if (rules === null) return;
    try {
      await backend.saveIgnoreRules(rules);
      setSavedRules(rules);
      setRulesNote("Saved. The index updates in the background.");
    } catch (error) {
      setRulesNote(errorMessage(error));
    }
  };

  const rebuild = async () => {
    setRebuilding(true);
    try {
      await backend.rebuildFileIndex();
    } finally {
      setRebuilding(false);
      loadStatus();
    }
  };

  const rebuildContents = async () => {
    setRebuildingContents(true);
    try {
      await backend.rebuildContentIndex();
    } finally {
      setRebuildingContents(false);
      loadStatus();
    }
  };

  const files = settings.files;
  const toggleKind = (kind: string, on: boolean) =>
    void kinds.save({
      setting: "contentKinds",
      value: CONTENT_KINDS.map((entry) => entry.kind).filter((other) =>
        other === kind ? on : files.contentKinds.includes(other),
      ),
    });
  const addExcluded = async () => {
    const path = await backend.pickFolder("Leave a Folder Out of the Content Index");
    if (!path || files.contentExcluded.includes(path)) return;
    await excluded.save({ setting: "contentExcluded", value: [...files.contentExcluded, path] });
  };
  const removeExcluded = (folder: string) =>
    void excluded.save({
      setting: "contentExcluded",
      value: files.contentExcluded.filter((other) => other !== folder),
    });

  const own = status?.ownContentIndex ?? null;
  const ownBusy = own?.phase === "indexing" || own?.phase === "waiting";
  const ocr = status?.ocr ?? null;

  const busy = status?.phase === "crawling" || status?.phase === "loading";

  return (
    <>
      <Section title="Index">
        <SettingRow
          id="reindex"
          label={status ? PHASES[status.phase] : "Index"}
          description={
            status && status.phase !== "unavailable"
              ? [
                  status.entries === 1
                    ? "1 file or folder"
                    : `${status.entries.toLocaleString()} files and folders`,
                  status.watching ? "watching for changes" : "not watching for changes",
                  status.limitReached ? "the index is full, so some files are left out" : null,
                ]
                  .filter(Boolean)
                  .join(", ")
              : undefined
          }
        >
          <span role="status" className={styles.visuallyHidden}>
            {status ? PHASES[status.phase] : ""}
          </span>
          <Button
            onClick={() => void rebuild()}
            disabled={rebuilding || busy || status?.phase === "unavailable"}
          >
            <RefreshCw
              size={14}
              aria-hidden="true"
              data-spinning={busy || undefined}
              className={styles.spin}
            />
            Rebuild Index
          </Button>
        </SettingRow>
      </Section>
      <Section title="Folders">
        <SettingRow
          id="roots"
          label="Indexed Folders"
          description={
            roots.configured.length
              ? "File search looks in these folders and everything inside them."
              : "File search looks in your home folder. Add a folder to choose your own."
          }
          problem={roots.problem}
          setting="files.roots"
          stacked
        >
          <IndexedFolders folders={roots} />
        </SettingRow>
        <SettingRow
          id="include-hidden"
          label="Hidden Files"
          description="Also index files and folders whose names start with a dot."
          controlId="files-hidden"
          problem={hidden.problem}
          setting={hidden.key}
        >
          <Switch
            id="files-hidden"
            checked={settings.files.includeHidden}
            describedBy="files-hidden-description"
            onChange={(value) => void hidden.save({ setting: "includeHiddenFiles", value })}
          />
        </SettingRow>
        <SettingRow
          id="ignore-rules"
          label="Excluded Files and Folders"
          description={
            <>
              One pattern per line, written like a <code>.gitignore</code> file. Saved in{" "}
              {status?.ignorePath ? <Path path={status.ignorePath} /> : "file-index.ignore"}.
            </>
          }
          controlId="files-ignore"
          stacked
        >
          <textarea
            id="files-ignore"
            className={styles.textarea}
            value={rules ?? ""}
            disabled={rules === null}
            rows={8}
            wrap="off"
            spellCheck={false}
            aria-describedby="files-ignore-description"
            onChange={(event) => {
              setRules(event.target.value);
              setRulesNote(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                void saveRules();
              }
            }}
          />
          <div className={styles.buttonRow}>
            <Button
              variant="primary"
              disabled={rules === null || rules === savedRules}
              onClick={() => void saveRules()}
            >
              Save Exclusions
            </Button>
            {rules !== savedRules && savedRules !== null && (
              <Button variant="quiet" onClick={() => setRules(savedRules)}>
                Revert
              </Button>
            )}
            {rulesNote && (
              <span className={styles.hint} role="status">
                {rulesNote}
              </span>
            )}
          </div>
        </SettingRow>
      </Section>
      <Section title="File Contents">
        <SettingRow
          id="contents-in-root"
          label="File Contents in Root Search"
          description="Also show files whose text contains what you type. Search File Contents (or content: in a search) always looks inside files."
          controlId="files-contents"
          problem={contents.problem}
          setting={contents.key}
        >
          <Switch
            id="files-contents"
            checked={files.contentsInRoot}
            describedBy="files-contents-description"
            onChange={(value) => void contents.save({ setting: "contentsInRoot", value })}
          />
        </SettingRow>
        <SettingRow
          id="system-content-search"
          label="System Content Index"
          description={systemDescription(status)}
          controlId="files-system-contents"
          problem={systemContents.problem}
          setting={systemContents.key}
        >
          <Switch
            id="files-system-contents"
            checked={files.systemContentSearch}
            describedBy="files-system-contents-description"
            onChange={(value) =>
              void systemContents.save({ setting: "systemContentSearch", value })
            }
          />
        </SettingRow>
      </Section>
      <Section title="Content Index">
        <SettingRow
          id="content-index"
          label="Spellbar's Content Index"
          description="Reads the text of documents, PDFs, code and images in the indexed folders into an index on this computer, so content search finds words inside them. Results show where the words were found."
          controlId="files-content-index"
          problem={contentIndex.problem}
          setting={contentIndex.key}
        >
          <Switch
            id="files-content-index"
            checked={files.contentIndex}
            describedBy="files-content-index-description"
            onChange={(value) => void contentIndex.save({ setting: "contentIndex", value })}
          />
        </SettingRow>
        {files.contentIndex && own && (
          <SettingRow
            id="content-index-status"
            label={CONTENT_PHASES[own.phase]}
            description={ownDescription(own)}
          >
            <span role="status" className={styles.visuallyHidden}>
              {CONTENT_PHASES[own.phase]}
            </span>
            <Button
              onClick={() => void rebuildContents()}
              disabled={rebuildingContents || own.phase === "off"}
            >
              <RefreshCw
                size={14}
                aria-hidden="true"
                data-spinning={ownBusy || undefined}
                className={styles.spin}
              />
              Rebuild Content Index
            </Button>
          </SettingRow>
        )}
        <SettingRow
          id="content-kinds"
          label="Files It Reads"
          description={kindsDescription(ocr)}
          problem={kinds.problem}
          setting={kinds.key}
          stacked
        >
          <fieldset
            className={styles.checkboxGroup}
            disabled={!files.contentIndex}
            aria-label="Files the content index reads"
          >
            {CONTENT_KINDS.map(({ kind, label }) => (
              <label key={kind} className={styles.checkbox}>
                <input
                  type="checkbox"
                  checked={files.contentKinds.includes(kind)}
                  onChange={(event) => toggleKind(kind, event.target.checked)}
                />
                {label}
              </label>
            ))}
          </fieldset>
        </SettingRow>
        <SettingRow
          id="content-max-mb"
          label="Largest File Read"
          description="Larger files are found by name only. Only the first megabyte of text of any file is kept."
          controlId="files-content-max-mb"
          problem={maxMb.problem}
          setting={maxMb.key}
        >
          <NumberField
            id="files-content-max-mb"
            value={files.contentMaxMb}
            min={1}
            max={1024}
            unit="MB"
            invalid={Boolean(maxMb.problem)}
            describedBy={
              describedBy("files-content-max-mb", { description: true, problem: maxMb.problem })[
                "aria-describedby"
              ]
            }
            onProblem={maxMb.setRefused}
            onCommit={(value) => maxMb.save({ setting: "contentMaxMb", value })}
          />
        </SettingRow>
        <SettingRow
          id="pause-on-battery"
          label="Pause on Battery"
          description="Waits for a charger before reading many files. Search keeps working with what is already indexed."
          controlId="files-pause-on-battery"
          problem={battery.problem}
          setting={battery.key}
        >
          <Switch
            id="files-pause-on-battery"
            checked={files.pauseOnBattery}
            describedBy="files-pause-on-battery-description"
            onChange={(value) => void battery.save({ setting: "pauseOnBattery", value })}
          />
        </SettingRow>
        <SettingRow
          id="content-excluded"
          label="Folders Not Read"
          description="Files in these folders are still found by name, but their text is not read."
          problem={excluded.problem}
          setting={excluded.key}
          stacked
        >
          {files.contentExcluded.length > 0 && (
            <ul className={styles.pathList} aria-label="Folders not read">
              {files.contentExcluded.map((folder) => (
                <li key={folder}>
                  <Path path={folder} />
                  <Button
                    variant="quiet"
                    aria-label={`Read ${folder} again`}
                    onClick={() => removeExcluded(folder)}
                  >
                    <X size={14} aria-hidden="true" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <div className={styles.buttonRow}>
            <Button onClick={() => void addExcluded()}>Add Folder…</Button>
          </div>
        </SettingRow>
      </Section>
    </>
  );
}

/** Whether the system's index of file contents can answer, and what it is. */
function systemDescription(status: FileIndexStatus | null): string {
  const what = "Also ask the operating system's index of file contents, besides Spellbar's own.";
  const index = status?.contentIndex;
  if (!index) return what;
  if (index.available) return `${what} Uses ${index.name}.`;
  return `${what} ${index.problem ?? `${index.name} is not available.`}`;
}

/** Counts for the content index's status row. */
function ownDescription(own: OwnContentIndexStatus): string {
  const indexed = own.indexed ?? 0;
  const pending = own.pending ?? 0;
  const failed = own.failed ?? 0;
  return [
    `${indexed.toLocaleString()} ${indexed === 1 ? "file" : "files"} read`,
    pending ? `${pending.toLocaleString()} waiting` : null,
    failed ? `${failed.toLocaleString()} without readable text` : null,
    `${formatBytes(own.diskBytes ?? 0)} on disk`,
  ]
    .filter(Boolean)
    .join(", ");
}

/** The file kinds row's description, with why images may not be read. */
function kindsDescription(ocr: FileIndexStatus["ocr"] | null): string {
  const what =
    "Text, Markdown and code files, PDFs, Word, Excel, PowerPoint and OpenDocument files, and the text in images and screenshots.";
  if (!ocr || ocr.available)
    return `${what} Images are read with ${ocr?.engine ?? "the system's text recognition"}.`;
  return `${what} ${ocr.problem ?? `${ocr.engine} is not available.`}`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024)).toLocaleString()} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}
