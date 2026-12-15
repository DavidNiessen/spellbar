import { useEffect, useState } from "react";
import { useSettings } from "../context";
import { Section, SettingRow, Switch } from "../controls";
import type { BrowserSource } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

/** "A, B and C". */
export function listOf(names: readonly string[]): string {
  if (names.length < 2) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** Browser bookmarks and history (BROWSE-1): what root search shows, and where it reads. */
export function BrowsersPage() {
  const { backend, settings } = useSettings();
  const bookmarks = useField("browsers.bookmarks-in-root");
  const history = useField("browsers.history-in-root");
  const [sources, setSources] = useState<BrowserSource[] | null>(null);
  const [readable, setReadable] = useState<string[]>([]);

  useEffect(() => {
    backend
      .browserSources()
      .then(setSources)
      .catch(() => setSources([]));
    backend
      .readableBrowsers()
      .then(setReadable)
      .catch(() => setReadable([]));
  }, [backend]);

  return (
    <>
      <Section title="Root Search">
        <SettingRow
          id="bookmarks-in-root"
          label="Bookmarks"
          description="Show the bookmarks of your browsers in root search."
          controlId="browsers-bookmarks"
          problem={bookmarks.problem}
          setting={bookmarks.key}
        >
          <Switch
            id="browsers-bookmarks"
            checked={settings.browsers.bookmarksInRoot}
            onChange={(value) => void bookmarks.save({ setting: "bookmarksInRoot", value })}
          />
        </SettingRow>
        <SettingRow
          id="history-in-root"
          label="Browser History"
          description="Also show pages you visited. Off by default, so your history only shows up when you search it on purpose. It never leaves this computer."
          controlId="browsers-history"
          problem={history.problem}
          setting={history.key}
        >
          <Switch
            id="browsers-history"
            checked={settings.browsers.historyInRoot}
            onChange={(value) => void history.save({ setting: "historyInRoot", value })}
          />
        </SettingRow>
      </Section>
      <Section title="Browsers">
        <SettingRow
          id="browser-sources"
          label="Profiles Found"
          description={
            readable.length
              ? `Spellbar reads ${listOf(readable)} on this computer.`
              : "Spellbar reads the browsers it knows on this computer."
          }
          stacked
        >
          {sources === null && <p className={styles.hint}>Looking for browsers…</p>}
          {sources !== null && sources.length === 0 && (
            <p className={styles.hint}>No browser profiles were found.</p>
          )}
          {sources !== null && sources.length > 0 && (
            <ul className={styles.pathList} aria-label="Browser profiles">
              {sources.map((source) => (
                <li key={`${source.browser}/${source.profile}`}>
                  <span>
                    {source.profile ? `${source.browser} · ${source.profile}` : source.browser}
                  </span>
                  <span className={styles.hint}>
                    {source.problem ??
                      `${source.bookmarks.toLocaleString()} ${source.bookmarks === 1 ? "bookmark" : "bookmarks"}`}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </SettingRow>
      </Section>
    </>
  );
}
