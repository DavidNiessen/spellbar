import type { Platform } from "@spellbar/ui";
import { useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Banner, Button, describedBy, Section, Select, SettingRow, Switch } from "../controls";
import type { HyperKeyStatus, HyperQuickPress, HyperTriggerKey } from "../types";
import { useField } from "../useField";

/** How often the status is asked again while the hyper key waits for a permission. */
const STATUS_POLL_MS = 2_000;

/** The four modifiers the hyper key holds, as the platform writes them. */
export function hyperModifiers(platform: Platform): string {
  if (platform === "macos") return "⌃⌥⇧⌘";
  return platform === "windows" ? "Ctrl+Alt+Shift+Win" : "Ctrl+Alt+Shift+Super";
}

function triggerOptions(platform: Platform): { value: HyperTriggerKey; label: string }[] {
  const mac = platform === "macos";
  return [
    { value: "capsLock", label: "Caps Lock" },
    { value: "rightControl", label: "Right Control" },
    { value: "rightAlt", label: mac ? "Right Option" : "Right Alt" },
    {
      value: "rightMeta",
      label: mac ? "Right Command" : platform === "windows" ? "Right Windows" : "Right Super",
    },
  ];
}

const QUICK_PRESS: readonly { value: HyperQuickPress; label: string }[] = [
  { value: "escape", label: "Escape" },
  { value: "none", label: "Nothing" },
];

/**
 * Settings › General › Hyper Key (BAR-14): a key held as all four modifiers, the key, what a
 * quick press alone does, and whether it works here, with the permission it waits for.
 */
export function HyperKeySection() {
  const { backend, settings, platform } = useSettings();
  const enabled = useField("hyper-key.enabled");
  const key = useField("hyper-key.key");
  const quick = useField("hyper-key.quick-press");
  const hyper = settings.hyperKey;
  const [status, setStatus] = useState<HyperKeyStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  // Asked after every change, and again while a permission is missing, which also starts
  // the hyper key once it is granted.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the settings are triggers.
  useEffect(() => {
    if (!hyper.enabled) {
      setStatus(null);
      return;
    }
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = () => {
      backend
        .hyperKeyStatus()
        .then((next) => {
          if (!active) return;
          setStatus(next);
          setFailure(null);
          if (next.permission) timer = setTimeout(ask, STATUS_POLL_MS);
        })
        .catch((error: unknown) => active && setFailure(errorMessage(error)));
    };
    ask();
    return () => {
      active = false;
      if (timer) clearTimeout(timer);
    };
  }, [backend, hyper.enabled, hyper.key, hyper.quickPress]);

  const problem = failure ?? status?.problem ?? null;
  return (
    <Section title="Hyper Key">
      <SettingRow
        id="hyper-key"
        label="Use a Hyper Key"
        description={`Turns a key into ${hyperModifiers(platform)} held together, for shortcuts no app uses. Give it to commands as their hotkey.`}
        controlId="general-hyper"
        problem={enabled.problem}
        setting={enabled.key}
      >
        <Switch
          id="general-hyper"
          checked={hyper.enabled}
          describedBy={
            describedBy("general-hyper", { description: true, problem: enabled.problem })[
              "aria-describedby"
            ]
          }
          onChange={(value) => void enabled.save({ setting: "hyperKey", value })}
        />
      </SettingRow>
      {hyper.enabled && problem ? (
        <Banner tone="warning">
          <p>{problem}</p>
          {status?.permission ? (
            <Button
              onClick={() => {
                const permission = status.permission;
                if (permission) void backend.requestPermission(permission);
              }}
            >
              Open System Settings
            </Button>
          ) : null}
        </Banner>
      ) : null}
      <SettingRow
        id="hyper-key-key"
        label="Key"
        description="The key that becomes the hyper key. It stops doing what it did before while the hyper key is on."
        controlId="general-hyper-key"
        problem={key.problem}
        setting={key.key}
      >
        <Select
          id="general-hyper-key"
          value={hyper.key}
          options={triggerOptions(platform)}
          invalid={Boolean(key.problem)}
          describedBy="general-hyper-key-description"
          onChange={(value) => void key.save({ setting: "hyperTrigger", value })}
        />
      </SettingRow>
      <SettingRow
        id="hyper-key-quick-press"
        label="Quick Press"
        description="What pressing the key alone, briefly, does."
        controlId="general-hyper-quick"
        problem={quick.problem}
        setting={quick.key}
      >
        <Select
          id="general-hyper-quick"
          value={hyper.quickPress}
          options={QUICK_PRESS}
          invalid={Boolean(quick.problem)}
          describedBy="general-hyper-quick-description"
          onChange={(value) => void quick.save({ setting: "hyperQuickPress", value })}
        />
      </SettingRow>
    </Section>
  );
}
