import type { SettingsBackend } from "../settings/backend";
import type { UpdateState } from "../settings/types";

/** The release the mock finds, with notes like the release workflow writes them. */
export const MOCK_UPDATE = {
  version: "0.2.0",
  notes:
    "## Features\n\n* **updates:** check, download and install new versions from Settings › About\n\n## Bug Fixes\n\n* **bar:** keep the selection when results arrive late",
  releasedAt: Date.UTC(2026, 11, 10, 9, 30),
  size: 18_400_000,
} as const;

export interface MockUpdatesOptions {
  /** The state the mock starts in; `idle` by default. */
  initial?: UpdateState;
  /** What a check finds: the update, nothing newer, or an error. */
  finds?: "update" | "nothing" | "error";
}

type UpdateMethods = Pick<
  SettingsBackend,
  "updateState" | "checkForUpdates" | "installUpdate" | "restartToUpdate" | "onUpdateChanged"
>;

/**
 * App updates for the settings window's mock backend: a check finds {@link MOCK_UPDATE}, the
 * download reports progress in a few steps, and the update is then ready for a restart.
 */
export function createMockUpdates(
  wait: () => Promise<void>,
  { initial = { state: "idle" }, finds = "update" }: MockUpdatesOptions = {},
): UpdateMethods & { restarts: () => number } {
  let state: UpdateState = initial;
  let restarts = 0;
  const listeners = new Set<(state: UpdateState) => void>();
  const set = (next: UpdateState) => {
    state = next;
    for (const listener of listeners) listener(next);
  };
  return {
    async updateState() {
      await wait();
      return state;
    },
    async checkForUpdates() {
      if (state.state === "unavailable") throw { kind: "unsupported", message: state.reason };
      set({ state: "checking" });
      await wait();
      if (finds === "error") {
        set({
          state: "failed",
          message: "Couldn't check for updates: the release server didn't answer",
          version: null,
        });
      } else if (finds === "nothing") {
        set({ state: "upToDate", checkedAt: Date.now() });
      } else {
        set({
          state: "available",
          version: MOCK_UPDATE.version,
          notes: MOCK_UPDATE.notes,
          releasedAt: MOCK_UPDATE.releasedAt,
          size: MOCK_UPDATE.size,
        });
      }
      return state;
    },
    async installUpdate() {
      if (state.state !== "available" && !(state.state === "failed" && state.version)) {
        throw {
          kind: "notFound",
          message: "There's no update to install. Check for updates first.",
        };
      }
      const version = MOCK_UPDATE.version;
      const total = MOCK_UPDATE.size;
      set({ state: "downloading", version, downloaded: 0, total });
      for (const share of [0.35, 0.7, 1]) {
        await wait();
        set({ state: "downloading", version, downloaded: total * share, total });
      }
      await wait();
      set({ state: "ready", version });
    },
    async restartToUpdate() {
      if (state.state !== "ready") {
        throw { kind: "failed", message: "No update is waiting for a restart." };
      }
      restarts += 1;
    },
    onUpdateChanged(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    restarts: () => restarts,
  };
}
