import { Search, X } from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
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
import type { AppChoice, ClipboardStatus } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

/** Clipboard history (CLIP-2): whether it records, how long it keeps clips, and what it skips. */
export function ClipboardPage() {
  const { backend, settings, platform } = useSettings();
  const history = useField("clipboard.history");
  const keepDays = useField("clipboard.keep-days");
  const maxItems = useField("clipboard.max-items");
  const passwords = useField("clipboard.ignore-passwords");
  const exclude = useField("clipboard.exclude-apps");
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
              ? "This system gives Glinto no access to the clipboard, so nothing is recorded."
              : "Keeps what you copy so you can find and paste it again. Clips stay on this computer."
          }
          controlId="clipboard-history-switch"
          problem={history.problem}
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
          platform={platform}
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

/** Picks an installed application: a filter field over the list, arrows and Enter. */
function AppPicker({
  excluded,
  onPick,
  onCancel,
}: {
  platform: string;
  excluded: readonly string[];
  onPick(app: string): void;
  onCancel(): void;
}) {
  const { backend } = useSettings();
  const [apps, setApps] = useState<AppChoice[] | null>(null);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const titleId = useId();
  const listId = useId();
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    backend
      .installedApps()
      .then(setApps)
      .catch(() => setApps([]));
    input.current?.focus();
  }, [backend]);

  const shown = useMemo(() => {
    const folded = query.trim().toLowerCase();
    return (apps ?? []).filter(
      (app) => !excluded.includes(app.value) && app.name.toLowerCase().includes(folded),
    );
  }, [apps, excluded, query]);

  const pickSelected = () => {
    const app = shown[selected];
    if (app) onPick(app.value);
  };

  return (
    <div className={styles.scrim}>
      {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: Escape closes the dialog. */}
      <div
        className={styles.picker}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onCancel();
          }
        }}
      >
        <h2 id={titleId} className={styles.pickerTitle}>
          Ignore an Application
        </h2>
        <label className={styles.filter}>
          <Search size={15} aria-hidden="true" />
          <input
            ref={input}
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={shown[selected] ? `${listId}-${selected}` : undefined}
            aria-label="Filter applications"
            placeholder="Filter applications"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setSelected(0);
            }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                const step = event.key === "ArrowDown" ? 1 : -1;
                setSelected((index) => Math.max(0, Math.min(shown.length - 1, index + step)));
              } else if (event.key === "Enter") {
                event.preventDefault();
                pickSelected();
              }
            }}
          />
        </label>
        <div id={listId} role="listbox" aria-label="Applications" className={styles.pickerList}>
          {apps === null && <p className={styles.hint}>Loading applications…</p>}
          {shown.map((app, index) => (
            // biome-ignore lint/a11y/useFocusableInteractive: the filter field moves through the options (aria-activedescendant).
            // biome-ignore lint/a11y/useKeyWithClickEvents: arrows and Enter in the filter field pick an option.
            <div
              key={app.value}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === selected}
              className={styles.pickerOption}
              onMouseMove={() => setSelected(index)}
              onClick={() => onPick(app.value)}
            >
              <ItemIcon icon={app.icon} kind="application" iconUrl={backend.iconUrl} size={20} />
              {app.name}
            </div>
          ))}
          {apps !== null && !shown.length && <p className={styles.hint}>No applications match.</p>}
        </div>
        <div className={styles.pickerButtons}>
          <Button onClick={onCancel}>Cancel</Button>
          <Button variant="primary" onClick={pickSelected} disabled={!shown[selected]}>
            Ignore
          </Button>
        </div>
      </div>
    </div>
  );
}
