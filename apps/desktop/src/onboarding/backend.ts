import type { Platform } from "@spellbar/ui";
import { deferUnlisten, type Unlisten } from "../ipc/backend";
import { commands, events } from "../ipc/bindings.gen";
import { createTauriSettingsBackend, type SettingsBackend } from "../settings/backend";
import type { FinishWith, PermissionKind, PermissionStatus, SystemAccess } from "./types";

/**
 * Everything the onboarding window asks of the main process. Settings change through the
 * settings window's backend, so a choice made here is the same edit as in the settings;
 * the rest reports what the system allows and ends the run.
 */
export interface OnboardingBackend extends SettingsBackend {
  /** The session and the permissions with whether each is granted. */
  systemAccess(): Promise<SystemAccess>;
  /** Shows the system's prompt where there is one, then the system settings page. */
  requestPermission(permission: PermissionKind): Promise<PermissionStatus>;
  /** Why the hotkey cannot open the bar; `null` when it can. */
  checkBarHotkey(hotkey: string): Promise<string | null>;
  /** While on, a press of the bar's hotkey reaches `onBarHotkeyPressed` instead of the bar. */
  listenForBarHotkey(listening: boolean): Promise<void>;
  onBarHotkeyPressed(listener: (hotkey: string) => void): Unlisten;
  /** Records onboarding as finished, closes the window and does `then`. */
  finish(then: FinishWith): Promise<void>;
}

export function createTauriOnboardingBackend(platform: Platform): OnboardingBackend {
  return {
    ...createTauriSettingsBackend(platform),
    systemAccess: () => commands.systemAccess(),
    requestPermission: (permission) => commands.requestPermission(permission),
    checkBarHotkey: (hotkey) => commands.checkBarHotkey(hotkey),
    listenForBarHotkey: async (listening) => {
      await commands.listenForBarHotkey(listening);
    },
    onBarHotkeyPressed: (listener) =>
      deferUnlisten(events.barHotkeyPressed.listen((event) => listener(event.payload.hotkey))),
    finish: async (then) => {
      await commands.finishOnboarding(then);
    },
  };
}
