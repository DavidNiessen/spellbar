import { HotkeyRecorder } from "@spellbar/ui";
import { useSettings } from "../context";
import { Button, describedBy, Section, Select, SettingRow, Switch } from "../controls";
import { useField } from "../useField";
import { HotkeySupportNote } from "./HotkeySupportNote";
import { HyperKeySection } from "./HyperKeySection";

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
  const history = useField("bar.search-history");
  const context = useField("bar.context-awareness");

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
          description={
            <>
              Opens and closes the bar from any app.
              <HotkeySupportNote />
            </>
          }
          controlId="general-hotkey"
          problem={hotkey.problem}
          setting={hotkey.key}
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
          setting={login.key}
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
          setting={tray.key}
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
          setting={popToRoot.key}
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
        <SettingRow
          id="search-history"
          label="Search History"
          description="Press ↑ on an empty search to bring back what you searched before. Turning this off forgets the searches kept so far."
          controlId="general-history"
          problem={history.problem}
          setting={history.key}
        >
          <Switch
            id="general-history"
            checked={settings.bar.searchHistory}
            describedBy="general-history-description"
            onChange={(value) => void history.save({ setting: "searchHistory", value })}
          />
        </SettingRow>
        <SettingRow
          id="context-awareness"
          label="Context Awareness"
          description="Rank and suggest by what you are doing: the app in front, the web site or repository it shows, and whether text is selected. Learned on this computer only; turning this off forgets it."
          controlId="general-context"
          problem={context.problem}
          setting={context.key}
        >
          <Switch
            id="general-context"
            checked={settings.bar.contextAwareness}
            describedBy="general-context-description"
            onChange={(value) => void context.save({ setting: "contextAwareness", value })}
          />
        </SettingRow>
      </Section>
      <HyperKeySection />
    </>
  );
}
