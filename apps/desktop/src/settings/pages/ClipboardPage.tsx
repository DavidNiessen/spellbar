import { X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { AppPicker } from "../AppPicker";
import { useSettings } from "../context";
import {
  Button,
  ConfirmDialog,
  describedBy,
  NumberField,
  Section,
  SettingRow,
  Switch,
} from "../controls";
import type { ClipboardStatus, OcrStatus } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

/** Clipboard history (CLIP-2): whether it records, how long it keeps clips, and what it skips. */
export function ClipboardPage() {
  const { backend, settings } = useSettings();
  const history = useField("clipboard.history");
  const keepDays = useField("clipboard.keep-days");
  const maxItems = useField("clipboard.max-items");
  const passwords = useField("clipboard.ignore-passwords");
  const exclude = useField("clipboard.exclude-apps");
  const recognize = useField("clipboard.recognize-text");
  const [ocr, setOcr] = useState<OcrStatus | null>(null);
  const [status, setStatus] = useState<ClipboardStatus | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [keepPinned, setKeepPinned] = useState(true);
  const [picking, setPicking] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const clipboard = settings.clipboard;

  const loadStatus = useCallback(() => {
    backend
      .clipboardStatus()
      .then(setStatus)
      .catch(() => setStatus(null));
  }, [backend]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: reload when the settings change.
  useEffect(loadStatus, [loadStatus, clipboard]);
  useEffect(() => {
    backend
      .fileIndexStatus()
      .then((files) => setOcr(files.ocr))
      .catch(() => setOcr(null));
  }, [backend]);

  const clear = async () => {
    setConfirming(false);
    try {
      const deleted = await backend.clearClipboard(keepPinned);
      setNotice(deleted === 1 ? "Deleted 1 clip." : `Deleted ${deleted} clips.`);
    } catch (error) {
      setNotice(errorMessage(error));
    }
    loadStatus();
  };

  const excluded = clipboard.excludeApps;
  const removeApp = (app: string) =>
    void exclude.save({ setting: "excludeApps", value: excluded.filter((other) => other !== app) });

  return (
    <>
      <Section title="History">
        <SettingRow
          id="clipboard-history"
          label="Clipboard History"
          description={
            status && !status.available
              ? "This system gives Spellbar no access to the clipboard, so nothing is recorded."
              : "Keeps what you copy so you can find and paste it again. Clips stay on this computer."
          }
          controlId="clipboard-history-switch"
          problem={history.problem}
          setting={history.key}
        >
          <Switch
            id="clipboard-history-switch"
            checked={clipboard.history}
            describedBy="clipboard-history-switch-description"
            onChange={(value) => void history.save({ setting: "clipboardHistory", value })}
          />
        </SettingRow>
        <SettingRow
          id="keep-days"
          label="Keep Clips For"
          description="Older clips are deleted; pinned clips stay. 0 keeps them until the limit below."
          controlId="clipboard-keep-days"
          problem={keepDays.problem}
          setting={keepDays.key}
        >
          <NumberField
            id="clipboard-keep-days"
            value={clipboard.keepDays}
            min={0}
            max={3650}
            unit="days"
            invalid={Boolean(keepDays.problem)}
            {...ariaDescribed("clipboard-keep-days", keepDays.problem)}
            onProblem={keepDays.setRefused}
            onCommit={(value) => keepDays.save({ setting: "keepDays", value })}
          />
        </SettingRow>
        <SettingRow
          id="max-items"
          label="Most Clips Kept"
          description="When there are more, the oldest unpinned clips go first."
          controlId="clipboard-max-items"
          problem={maxItems.problem}
          setting={maxItems.key}
        >
          <NumberField
            id="clipboard-max-items"
            value={clipboard.maxItems}
            min={1}
            max={100000}
            unit="clips"
            invalid={Boolean(maxItems.problem)}
            {...ariaDescribed("clipboard-max-items", maxItems.problem)}
            onProblem={maxItems.setRefused}
            onCommit={(value) => maxItems.save({ setting: "maxItems", value })}
          />
        </SettingRow>
        <SettingRow
          id="recognize-text"
          label="Text in Images"
          description={recognizeDescription(ocr)}
          controlId="clipboard-recognize"
          problem={recognize.problem}
          setting={recognize.key}
        >
          <Switch
            id="clipboard-recognize"
            checked={clipboard.recognizeText}
            describedBy="clipboard-recognize-description"
            onChange={(value) => void recognize.save({ setting: "recognizeClipText", value })}
          />
        </SettingRow>
        <SettingRow
          id="clear-history"
          label="Clear Clipboard History"
          description={
            status
              ? `${status.clips} ${status.clips === 1 ? "clip" : "clips"}, ${status.pinned} pinned.`
              : undefined
          }
        >
          <Button variant="danger" onClick={() => setConfirming(true)} disabled={!status?.clips}>
            Clear History…
          </Button>
        </SettingRow>
      </Section>
      {notice && (
        <p className={styles.notice} role="status">
          {notice}
        </p>
      )}
      <Section title="Privacy">
        <SettingRow
          id="ignore-passwords"
          label="Ignore Passwords"
          description="Skips what apps mark as concealed or temporary, such as passwords copied from a password manager, and common password managers."
          controlId="clipboard-passwords"
          problem={passwords.problem}
          setting={passwords.key}
        >
          <Switch
            id="clipboard-passwords"
            checked={clipboard.ignorePasswords}
            describedBy="clipboard-passwords-description"
            onChange={(value) => void passwords.save({ setting: "ignorePasswords", value })}
          />
        </SettingRow>
        <SettingRow
          id="exclude-apps"
          label="Ignored Applications"
          description="Nothing copied in these apps is recorded."
          problem={exclude.problem}
          setting={exclude.key}
          stacked
        >
          {excluded.length > 0 ? (
            <ul className={styles.chips} aria-label="Ignored applications">
              {excluded.map((app) => (
                <li key={app} className={styles.chip}>
                  {app}
                  <button
                    type="button"
                    className={styles.chipRemove}
                    aria-label={`Stop ignoring ${app}`}
                    onClick={() => removeApp(app)}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            <p className={styles.hint}>No applications are ignored.</p>
          )}
          <div>
            <Button onClick={() => setPicking(true)}>Add Application…</Button>
          </div>
        </SettingRow>
      </Section>
      {confirming && (
        <ConfirmDialog
          title="Clear clipboard history?"
          message="The clips are deleted from this computer. This can't be undone."
          confirmLabel="Clear History"
          destructive
          onConfirm={() => void clear()}
          onCancel={() => setConfirming(false)}
        >
          <label className={styles.checkbox}>
            <input
              type="checkbox"
              checked={keepPinned}
              onChange={(event) => setKeepPinned(event.target.checked)}
            />
            Keep pinned clips
          </label>
        </ConfirmDialog>
      )}
      {picking && (
        <AppPicker
          title="Ignore an Application"
          confirmLabel="Ignore"
          excluded={excluded}
          onPick={(app) => {
            setPicking(false);
            void exclude.save({ setting: "excludeApps", value: [...excluded, app] });
          }}
          onCancel={() => setPicking(false)}
        />
      )}
    </>
  );
}

function ariaDescribed(id: string, problem: string | null) {
  const attributes = describedBy(id, { description: true, problem });
  return { describedBy: attributes["aria-describedby"] };
}

/** What reading copied images does, and why text recognition may be missing. */
function recognizeDescription(ocr: OcrStatus | null): string {
  const what =
    "Reads the text and QR codes in copied images, so image clips can be searched and their text copied. It all happens on this computer.";
  if (!ocr || ocr.available) return what;
  return `${what} ${ocr.problem ?? `${ocr.engine} is not available.`} QR codes are still read.`;
}
