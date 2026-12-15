import { X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../context";
import { Button, Path, Section, SettingRow, Switch } from "../controls";
import type { PimKind, PimSource, PimStatus } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

/** How long after asking for access the sources are read again. */
const REREAD_MS = 1500;

/**
 * Contacts (CONTACT-1) and calendars (CAL-1): whether they are on, the folders of vCard and
 * iCalendar files, which calendars the schedule shows, and the system's stores.
 */
export function ContactsCalendarPage() {
  const { backend, settings } = useSettings();
  const contactsEnabled = useField("contacts.enabled");
  const contactFolders = useField("contacts.folders");
  const calendarEnabled = useField("calendar.enabled");
  const calendarFolders = useField("calendar.folders");
  const hidden = useField("calendar.hidden");
  const [status, setStatus] = useState<PimStatus | null>(null);

  const load = useCallback(() => {
    backend
      .pimStatus()
      .then(setStatus)
      .catch(() => setStatus(null));
  }, [backend]);
  // The sources follow the settings, which name the folders read.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reload when the settings change.
  useEffect(load, [load, settings.contacts, settings.calendar]);
  // Reading takes a moment after a change; look again shortly.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reload when the settings change.
  useEffect(() => {
    const timer = setTimeout(load, REREAD_MS);
    return () => clearTimeout(timer);
  }, [load, settings.contacts, settings.calendar]);

  const requestAccess = async (kind: PimKind) => {
    setStatus(await backend.requestPimAccess(kind));
    setTimeout(load, REREAD_MS);
  };

  const toggleCalendar = (id: string, shown: boolean) => {
    const others = settings.calendar.hidden.filter((other) => other !== id);
    void hidden.save({ setting: "hiddenCalendars", value: shown ? others : [...others, id] });
  };

  return (
    <>
      <Section title="Contacts">
        <SettingRow
          id="contacts-enabled"
          label="Contacts"
          description="Show people from your address book in root search, and offer Search Contacts."
          controlId="contacts-enabled-switch"
          problem={contactsEnabled.problem}
          setting={contactsEnabled.key}
        >
          <Switch
            id="contacts-enabled-switch"
            checked={settings.contacts.enabled}
            describedBy="contacts-enabled-switch-description"
            onChange={(value) => void contactsEnabled.save({ setting: "contactsEnabled", value })}
          />
        </SettingRow>
        <FolderRow
          id="contact-folders"
          label="vCard Folders"
          kind="vCard (.vcf)"
          configured={settings.contacts.folders}
          defaults={status?.defaultContactFolders ?? []}
          problem={contactFolders.problem}
          setting={contactFolders.key}
          onSave={(value) => void contactFolders.save({ setting: "contactFolders", value })}
        />
        <SourcesRow
          id="contact-sources"
          label="Address Books"
          unit={["contact", "contacts"]}
          sources={status?.contactSources ?? null}
          onRequest={() => void requestAccess("contacts")}
        />
      </Section>
      <Section title="Calendar">
        <SettingRow
          id="calendar-enabled"
          label="Calendar"
          description="Offer My Schedule and Join Next Meeting."
          controlId="calendar-enabled-switch"
          problem={calendarEnabled.problem}
          setting={calendarEnabled.key}
        >
          <Switch
            id="calendar-enabled-switch"
            checked={settings.calendar.enabled}
            describedBy="calendar-enabled-switch-description"
            onChange={(value) => void calendarEnabled.save({ setting: "calendarEnabled", value })}
          />
        </SettingRow>
        <SettingRow
          id="calendars"
          label="Calendars Shown"
          description="My Schedule and Join Next Meeting use the calendars that are on."
          problem={hidden.problem}
          setting={hidden.key}
          stacked
        >
          {status === null && <p className={styles.hint}>Reading calendars…</p>}
          {status !== null && status.calendars.length === 0 && (
            <p className={styles.hint}>No calendars were found.</p>
          )}
          {status !== null && status.calendars.length > 0 && (
            <ul className={styles.calendarList} aria-label="Calendars">
              {status.calendars.map((calendar) => (
                <li key={calendar.id}>
                  <span
                    className={styles.swatch}
                    style={calendar.color ? { background: calendar.color } : undefined}
                    aria-hidden="true"
                  />
                  <span>{calendar.title}</span>
                  <span className={styles.hint}>{calendar.account}</span>
                  <Switch
                    id={`calendar-${calendar.id}`}
                    label={`Show ${calendar.title}`}
                    checked={!calendar.hidden}
                    onChange={(shown) => toggleCalendar(calendar.id, shown)}
                  />
                </li>
              ))}
            </ul>
          )}
        </SettingRow>
        <FolderRow
          id="calendar-folders"
          label="iCalendar Folders"
          kind="iCalendar (.ics)"
          configured={settings.calendar.folders}
          defaults={status?.defaultCalendarFolders ?? []}
          problem={calendarFolders.problem}
          setting={calendarFolders.key}
          onSave={(value) => void calendarFolders.save({ setting: "calendarFolders", value })}
        />
        <SourcesRow
          id="calendar-sources"
          label="Calendar Sources"
          unit={["calendar", "calendars"]}
          sources={status?.calendarSources ?? null}
          onRequest={() => void requestAccess("calendars")}
        />
      </Section>
    </>
  );
}

function FolderRow({
  id,
  label,
  kind,
  configured,
  defaults,
  problem,
  setting,
  onSave,
}: {
  id: string;
  label: string;
  kind: string;
  configured: string[];
  defaults: string[];
  problem: string | null;
  /** The key in `settings.toml`. */
  setting: string;
  onSave(value: string[]): void;
}) {
  const { backend } = useSettings();
  const shown = configured.length ? configured : defaults;
  const add = async () => {
    const path = await backend.pickFolder(`Add a Folder of ${kind} Files`);
    if (!path || shown.includes(path)) return;
    onSave([...new Set([...shown, path])]);
  };
  return (
    <SettingRow
      id={id}
      label={label}
      description={
        configured.length
          ? `${PRODUCT_NAME} reads the ${kind} files in these folders, such as the ones a sync tool keeps.`
          : `${PRODUCT_NAME} reads ${kind} files in the usual sync folders. Add a folder to choose your own.`
      }
      problem={problem}
      setting={setting}
      stacked
    >
      <ul className={styles.pathList} aria-label={label}>
        {shown.map((folder) => (
          <li key={folder}>
            <Path path={folder} />
            {configured.length > 0 && (
              <Button
                variant="quiet"
                aria-label={`Stop reading ${folder}`}
                onClick={() => onSave(shown.filter((other) => other !== folder))}
              >
                <X size={14} aria-hidden="true" />
              </Button>
            )}
          </li>
        ))}
      </ul>
      <div className={styles.buttonRow}>
        <Button onClick={() => void add()}>Add Folder…</Button>
        {configured.length > 0 && (
          <Button variant="quiet" onClick={() => onSave([])}>
            Use the Usual Folders
          </Button>
        )}
      </div>
    </SettingRow>
  );
}

function SourcesRow({
  id,
  label,
  unit,
  sources,
  onRequest,
}: {
  id: string;
  label: string;
  unit: [string, string];
  sources: PimSource[] | null;
  onRequest(): void;
}) {
  const describe = (source: PimSource) => {
    switch (source.access) {
      case "granted":
        return (
          source.problem ??
          `${source.count.toLocaleString()} ${source.count === 1 ? unit[0] : unit[1]}`
        );
      case "notDetermined":
        return `${PRODUCT_NAME} has not asked for access yet.`;
      case "denied":
        return "Access was denied. Allow it in the system settings.";
      case "unavailable":
        return source.problem ?? "Not available on this system.";
    }
  };
  return (
    <SettingRow
      id={id}
      label={label}
      description="Everything is read on this computer and never sent anywhere."
      stacked
    >
      {sources === null && <p className={styles.hint}>Reading…</p>}
      {sources !== null && (
        <ul className={styles.calendarList} aria-label={label}>
          {sources.map((source) => (
            <li key={source.name}>
              <span>{source.name}</span>
              <span className={styles.hint}>{describe(source)}</span>
              {(source.access === "notDetermined" || source.access === "denied") && (
                <Button onClick={onRequest}>
                  {source.access === "denied" ? "Open System Settings" : "Allow Access"}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
    </SettingRow>
  );
}
