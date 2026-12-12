import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
    // The integration test builds a plugin and runs it in the real plugin host.
    testTimeout: 60_000,
  },
});
