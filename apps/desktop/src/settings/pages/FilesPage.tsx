import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, Path, Section, SettingRow, Switch } from "../controls";
import { IndexedFolders, useIndexedFolders } from "../IndexedFolders";
import type { FileIndexStatus, IndexPhase } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

const PHASES: Record<IndexPhase, string> = {
  unavailable: "File search is not available",
  loading: "Loading the index…",
  crawling: "Indexing…",
  verifying: "Checking for changes…",
  ready: "Up to date",
};

/** How often the index status is asked for while the page is open. */
const STATUS_INTERVAL_MS = 1500;

/** File search: which folders it indexes, what it leaves out, and the state of the index. */
export function FilesPage() {
  const { backend, settings } = useSettings();
  const hidden = useField("files.include-hidden");
  const contents = useField("files.contents-in-root");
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
                  `${status.entries.toLocaleString()} files and folders`,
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
              {status?.ignorePath ? <Path>{status.ignorePath}</Path> : "file-index.ignore"}.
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
          description={contentsDescription(status)}
          controlId="files-contents"
          problem={contents.problem}
        >
          <Switch
            id="files-contents"
            checked={settings.files.contentsInRoot}
            describedBy="files-contents-description"
            onChange={(value) => void contents.save({ setting: "contentsInRoot", value })}
          />
        </SettingRow>
      </Section>
    </>
  );
}

/** What the contents switch does, and whether the system's index can answer. */
function contentsDescription(status: FileIndexStatus | null): string {
  const what =
    "Also show files whose text contains what you type. Search File Contents (or content: in a search) always looks inside files.";
  const index = status?.contentIndex;
  if (!index) return what;
  if (index.available) return `${what} Uses ${index.name}.`;
  return `${what} ${index.problem ?? `${index.name} is not available.`}`;
}
