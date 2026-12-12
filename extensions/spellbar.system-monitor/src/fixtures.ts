// Test data: a reading of a computer that is a little busy.
import type { SystemStats } from "@spellbar/api";

export const reading: SystemStats = {
  timestamp: Date.parse("2026-12-10T12:00:00Z"),
  cpu: { usage: 12.4 },
  memory: { used: 8 * 1024 ** 3, total: 16 * 1024 ** 3 },
  network: {
    receivedPerSecond: 1.5 * 1024 ** 2,
    transmittedPerSecond: 40 * 1024,
    receivedTotal: 3 * 1024 ** 3,
    transmittedTotal: 512 * 1024 ** 2,
  },
};
