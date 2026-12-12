import type { OnboardingBackend } from "../onboarding/backend";
import type {
  FinishWith,
  PermissionKind,
  PermissionStatus,
  SessionKind,
  SystemAccess,
} from "../onboarding/types";
import { createMockSettingsBackend, type MockSettingsOptions } from "./mockSettings";

export interface MockOnboardingOptions extends MockSettingsOptions {
  /** The session to pretend; macOS by default, which has every step. */
  session?: SessionKind | string | undefined;
  /** Permissions granted from the start. */
  granted?: PermissionKind[];
  /** Hotkeys another application holds, with the reason. */
  takenHotkeys?: Record<string, string>;
}

const SESSIONS: readonly SessionKind[] = ["macos", "windows", "x11", "wayland"];
const PERMISSIONS: readonly PermissionKind[] = [
  "accessibility",
  "inputMonitoring",
  "fullDiskAccess",
  "contacts",
  "calendars",
];

/** The in-memory onboarding backend for the browser preview and tests. */
export function createMockOnboardingBackend({
  session = "macos",
  granted = [],
  takenHotkeys = { "Ctrl+Space": "Ctrl+Space is taken by another application" },
  ...settings
}: MockOnboardingOptions = {}): OnboardingBackend &
  ReturnType<typeof createMockSettingsBackend> & {
    /** Grants a permission, as if the user did so in the system settings. */
    grant(permission: PermissionKind): void;
    /** Presses the bar's hotkey. */
    pressHotkey(): void;
    /** Whether the hotkey step listens, and how onboarding ended. */
    inspect(): { listening: boolean; finishedWith: FinishWith | null; requested: PermissionKind[] };
  } {
  const base = createMockSettingsBackend(settings);
  const kind: SessionKind = SESSIONS.includes(session as SessionKind)
    ? (session as SessionKind)
    : "macos";
  const allowed = new Set<PermissionKind>(kind === "macos" ? granted : PERMISSIONS);
  const hotkeyListeners = new Set<(hotkey: string) => void>();
  const requested: PermissionKind[] = [];
  let listening = false;
  let finishedWith: FinishWith | null = null;

  const status = (permission: PermissionKind): PermissionStatus => ({
    permission,
    granted: allowed.has(permission),
    restartNeeded: false,
  });
  const access = (): SystemAccess => ({
    session: kind,
    permissions: kind === "macos" ? PERMISSIONS.map(status) : [],
  });

  return {
    ...base,
    async systemAccess() {
      return access();
    },
    async requestPermission(permission) {
      requested.push(permission);
      return status(permission);
    },
    async checkBarHotkey(hotkey) {
      if (hotkey === base.current().bar.hotkey) return null;
      return takenHotkeys[hotkey] ?? null;
    },
    async listenForBarHotkey(on) {
      listening = on;
    },
    onBarHotkeyPressed(listener) {
      hotkeyListeners.add(listener);
      return () => {
        hotkeyListeners.delete(listener);
      };
    },
    async finish(then) {
      finishedWith = then;
    },
    grant(permission) {
      allowed.add(permission);
    },
    pressHotkey() {
      const hotkey = base.current().bar.hotkey;
      if (!listening || !hotkey) return;
      for (const listener of hotkeyListeners) listener(hotkey);
    },
    inspect: () => ({ listening, finishedWith, requested }),
  };
}
