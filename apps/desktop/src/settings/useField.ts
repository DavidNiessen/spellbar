import { useCallback, useState } from "react";
import { useSettings } from "./context";
import type { SettingChange } from "./types";

/**
 * One setting's saving and problem: the reason the last change was refused, else what is
 * wrong with the value in the file (`key`, such as `bar.hotkey`).
 */
export function useField(key: string) {
  const { update, problem } = useSettings();
  const [refused, setRefused] = useState<string | null>(null);
  const save = useCallback(
    async (change: SettingChange) => {
      const reason = await update(change);
      setRefused(reason);
      return reason;
    },
    [update],
  );
  return { save, problem: refused ?? problem(key), setRefused, key };
}
