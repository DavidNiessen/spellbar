import { useCallback, useEffect, useState } from "react";
import { Markdown } from "../../bar/views/Markdown";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, describedBy, Section, SettingRow, Switch } from "../controls";
import type { UpdateState } from "../types";
import { useField } from "../useField";
import { formatBytes } from "./AiPage";
import styles from "./Updates.module.css";

/** Where new versions are published, for copies that cannot update themselves. */
export const RELEASES_URL = "https://github.com/DavidNiessen/spellbar/releases";

const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
const timeFormat = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });

/** What the Software Update row says about `state`, with `version` the running one. */
export function updateText(state: UpdateState, version: string | null): string {
  const current = version ? `Spellbar ${version}` : "Spellbar";
  switch (state.state) {
    case "unavailable":
      return state.reason;
    case "idle":
      return `${current}. New versions are signed and checked before they are installed.`;
    case "checking":
      return "Checking for updates…";
    case "upToDate":
      return `${current} is the newest version. Checked at ${timeFormat.format(state.checkedAt ?? Date.now())}.`;
    case "available": {
      const details = [
        state.releasedAt === null ? null : `released ${dateFormat.format(state.releasedAt)}`,
        state.size ? `${formatBytes(state.size)} to download` : null,
      ].filter(Boolean);
      return `Spellbar ${state.version} is available${details.length ? `, ${details.join(", ")}` : ""}.`;
    }
    case "downloading": {
      const downloaded = state.downloaded ?? 0;
      if (!state.total) return `Downloading Spellbar ${state.version}… ${formatBytes(downloaded)}`;
      const percent = Math.floor((downloaded / state.total) * 100);
      return `Downloading Spellbar ${state.version}… ${percent}% of ${formatBytes(state.total)}`;
    }
    case "ready":
      return `Spellbar ${state.version} is installed. Restart Spellbar to start using it.`;
    case "failed":
      return state.version
        ? `Spellbar ${state.version} is available.`
        : `${current}. The last check didn't finish.`;
  }
}

/** Where updates stand, kept current by the main process's events; `null` until known. */
export function useUpdateState() {
  const { backend } = useSettings();
  const [state, setState] = useState<UpdateState | null>(null);
  useEffect(() => {
    let active = true;
    const stop = backend.onUpdateChanged((next) => {
      if (active) setState(next);
    });
    backend
      .updateState()
      .then((next) => {
        if (active) setState((current) => current ?? next);
      })
      .catch(() => {
        if (active) setState({ state: "unavailable", reason: "Updates aren't available." });
      });
    return () => {
      active = false;
      stop();
    };
  }, [backend]);
  return [state, setState] as const;
}

/**
 * Settings › About: the Software Update row with its one button for the next step (check,
 * download and install, restart) and the setting for the daily background check.
 */
export function UpdateRows({
  state,
  setState,
  version,
}: {
  state: UpdateState;
  setState(state: UpdateState): void;
  version: string | null;
}) {
  const { backend, settings } = useSettings();
  const [failure, setFailure] = useState<string | null>(null);
  const automatic = useField("general.check-for-updates");

  const run = useCallback((step: () => Promise<unknown>) => {
    setFailure(null);
    step().catch((error: unknown) => setFailure(errorMessage(error)));
  }, []);
  const check = () =>
    run(async () => {
      setState({ state: "checking" });
      setState(await backend.checkForUpdates());
    });
  const install = () => run(() => backend.installUpdate());
  const restart = () => run(() => backend.restartToUpdate());

  const problem = failure ?? (state.state === "failed" ? state.message : null);
  const description = (
    <>
      <span aria-live="polite">{updateText(state, version)}</span>
      {state.state === "downloading" && (
        <progress
          className={styles.progress}
          max={state.total ?? undefined}
          value={state.total ? (state.downloaded ?? 0) : undefined}
          aria-label={`Downloading Spellbar ${state.version}`}
        />
      )}
    </>
  );

  return (
    <>
      <SettingRow id="updates" label="Software Update" description={description} problem={problem}>
        <UpdateButton
          state={state}
          onCheck={check}
          onInstall={install}
          onRestart={restart}
          onOpenReleases={() => void backend.openUrl(RELEASES_URL)}
        />
      </SettingRow>
      {state.state !== "unavailable" && (
        <SettingRow
          id="check-for-updates"
          label="Check Automatically"
          description="Looks for a new version once a day and tells you when there is one. Nothing is installed without asking."
          controlId="about-auto-update"
          problem={automatic.problem}
          setting={automatic.key}
        >
          <Switch
            id="about-auto-update"
            checked={settings.general.checkForUpdates}
            describedBy={
              describedBy("about-auto-update", {
                description: true,
                problem: automatic.problem,
              })["aria-describedby"]
            }
            onChange={(value) => void automatic.save({ setting: "checkForUpdates", value })}
          />
        </SettingRow>
      )}
    </>
  );
}

/** The release notes of the version a check found, as GitHub shows them on the release. */
export function ReleaseNotes({ state }: { state: UpdateState }) {
  const { backend } = useSettings();
  if (state.state !== "available" || !state.notes) return null;
  return (
    <Section title={`What's New in ${state.version}`}>
      <div className={styles.notes}>
        <Markdown
          markdown={state.notes}
          onOpenUrl={(url) => void backend.openUrl(url)}
          mediaUrl={() => null}
        />
      </div>
    </Section>
  );
}

function UpdateButton({
  state,
  onCheck,
  onInstall,
  onRestart,
  onOpenReleases,
}: {
  state: UpdateState;
  onCheck(): void;
  onInstall(): void;
  onRestart(): void;
  onOpenReleases(): void;
}) {
  switch (state.state) {
    case "unavailable":
      return <Button onClick={onOpenReleases}>Open Releases</Button>;
    case "checking":
      return <Button disabled>Checking…</Button>;
    case "available":
      return (
        <Button variant="primary" onClick={onInstall}>
          Download and Install
        </Button>
      );
    case "downloading":
      return <Button disabled>Installing…</Button>;
    case "ready":
      return (
        <Button variant="primary" onClick={onRestart}>
          Restart Spellbar
        </Button>
      );
    case "failed":
      return <Button onClick={state.version ? onInstall : onCheck}>Try Again</Button>;
    default:
      return <Button onClick={onCheck}>Check for Updates</Button>;
  }
}
