import type { Platform } from "@spellbar/ui";
import { createContext, type ReactNode, useCallback, useContext, useMemo } from "react";
import { errorMessage } from "../ipc/backend";
import type { SettingsBackend } from "./backend";
import type { SettingChange, Settings, SettingsState } from "./types";

/** What every page needs: the backend, the platform, and the settings file's state. */
export interface SettingsContextValue {
  backend: SettingsBackend;
  platform: Platform;
  state: SettingsState;
  settings: Settings;
  /** Saves a change; resolves to `null`, or the reason it was refused. */
  update(change: SettingChange): Promise<string | null>;
  /** What is wrong with a key's hand-edited value, such as `bar.hotkey`; `null` when nothing. */
  problem(key: string): string | null;
  /** Shows another page of the window. */
  openPage(page: string): void;
}

const SettingsContext = createContext<SettingsContextValue | null>(null);

export function SettingsProvider({
  backend,
  platform,
  state,
  onState,
  openPage = () => {},
  children,
}: {
  backend: SettingsBackend;
  platform: Platform;
  state: SettingsState;
  onState(state: SettingsState): void;
  openPage?: (page: string) => void;
  children: ReactNode;
}) {
  const update = useCallback(
    async (change: SettingChange) => {
      try {
        onState(await backend.update(change));
        return null;
      } catch (error) {
        return errorMessage(error);
      }
    },
    [backend, onState],
  );
  const value = useMemo<SettingsContextValue>(
    () => ({
      backend,
      platform,
      state,
      settings: state.settings,
      update,
      problem: (key) => state.problems.find((problem) => problem.key === key)?.message ?? null,
      openPage,
    }),
    [backend, platform, state, update, openPage],
  );
  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}

export function useSettings(): SettingsContextValue {
  const value = useContext(SettingsContext);
  if (!value) throw new Error("useSettings needs a SettingsProvider");
  return value;
}
