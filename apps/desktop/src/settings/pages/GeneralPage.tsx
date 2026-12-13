import { HotkeyRecorder } from "@spellbar/ui";
import { useSettings } from "../context";
import { Button, describedBy, Section, Select, SettingRow, Switch } from "../controls";
import { useField } from "../useField";

const POP_TO_ROOT: readonly { seconds: number; label: string }[] = [
  { seconds: 0, label: "Immediately" },
  { seconds: 10, label: "After 10 seconds" },
  { seconds: 30, label: "After 30 seconds" },
  { seconds: 90, label: "After 90 seconds" },
  { seconds: 180, label: "After 3 minutes" },
  { seconds: 600, label: "After 10 minutes" },
  { seconds: 3600, label: "After 1 hour" },
];

/** A label for any number of seconds, for values set by hand. */
function secondsLabel(seconds: number): string {
  if (seconds % 3600 === 0) return `After ${seconds / 3600} hours`;
  if (seconds % 60 === 0) return `After ${seconds / 60} minutes`;
  return `After ${seconds} seconds`;
}

export function GeneralPage() {
  const { settings, platform } = useSettings();
  const hotkey = useField("bar.hotkey");
  const login = useField("general.launch-at-login");
  const tray = useField("general.show-in-tray");
  const popToRoot = useField("bar.pop-to-root-after");
  const model = useField("ai.download-model");

  const seconds = settings.bar.popToRootAfter ?? 90;
  const popOptions = POP_TO_ROOT.some((option) => option.seconds === seconds)
    ? POP_TO_ROOT
    : [...POP_TO_ROOT, { seconds, label: secondsLabel(seconds) }].sort(
        (a, b) => a.seconds - b.seconds,
      );

  return (
    <>
      <Section title="Spellbar">
        <SettingRow
          id="hotkey"
          label="Spellbar Hotkey"
          description="Opens and closes the bar from any app."
          controlId="general-hotkey"
          problem={hotkey.problem}
        >
          <HotkeyRecorder
            control={{
              id: "general-hotkey",
              ...describedBy("general-hotkey", { description: true, problem: hotkey.problem }),
            }}
            label="Spellbar Hotkey"
            value={settings.bar.hotkey}
            placeholder="None"
            required={false}
            platform={platform}
            onChange={(value) => void hotkey.save({ setting: "hotkey", value })}
          />
          {settings.bar.hotkey && (
            <Button
              variant="quiet"
              aria-label="Remove Spellbar Hotkey"
              onClick={() => void hotkey.save({ setting: "hotkey", value: "" })}
            >
              Remove
            </Button>
          )}
        </SettingRow>
        <SettingRow
          id="launch-at-login"
          label="Launch at Login"
          description="Starts Spellbar in the background when you log in."
          controlId="general-login"
          problem={login.problem}
        >
          <Switch
            id="general-login"
            checked={settings.general.launchAtLogin}
            describedBy={
              describedBy("general-login", { description: true, problem: login.problem })[
                "aria-describedby"
              ]
            }
            onChange={(value) => void login.save({ setting: "launchAtLogin", value })}
          />
        </SettingRow>
        <SettingRow
          id="show-in-tray"
          label={platform === "macos" ? "Show in Menu Bar" : "Show in Tray"}
          description="An icon to open Spellbar and its settings, and to quit."
          controlId="general-tray"
          problem={tray.problem}
        >
          <Switch
            id="general-tray"
            checked={settings.general.showInTray}
            describedBy="general-tray-description"
            onChange={(value) => void tray.save({ setting: "showInTray", value })}
          />
        </SettingRow>
        <SettingRow
          id="pop-to-root"
          label="Return to Root Search"
          description="When the bar opens again after this long, it starts over at root search instead of where you left it."
          controlId="general-pop"
          problem={popToRoot.problem}
        >
          <Select
            id="general-pop"
            value={String(seconds)}
            options={popOptions.map((option) => ({
              value: String(option.seconds),
              label: option.label,
            }))}
            invalid={Boolean(popToRoot.problem)}
            describedBy={
              describedBy("general-pop", { description: true, problem: popToRoot.problem })[
                "aria-describedby"
              ]
            }
            onChange={(value) =>
              void popToRoot.save({ setting: "popToRootAfter", value: Number(value) })
            }
          />
        </SettingRow>
      </Section>
      <Section title="On-Device AI">
        <SettingRow
          id="download-model"
          label="Download the On-Device Model"
          description="When Spellbar offers its on-device AI model, download it so AI works offline and nothing you ask leaves this computer. The model takes a few gigabytes."
          controlId="general-model"
          problem={model.problem}
        >
          <Switch
            id="general-model"
            checked={settings.ai.downloadModel}
            describedBy="general-model-description"
            onChange={(value) => void model.save({ setting: "downloadModel", value })}
          />
        </SettingRow>
      </Section>
    </>
  );
}
