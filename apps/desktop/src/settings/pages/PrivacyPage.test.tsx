import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MOCK_NOW } from "../../ipc/mockPrivacy";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import {
  auditDetail,
  auditOutcome,
  capabilityTitle,
  formatBytes,
  storeSummary,
  timeAgo,
  timeUntil,
} from "../privacy";
import { SettingsApp } from "../SettingsApp";
import type { AuditRow } from "../types";
import { AUDIT_PAGE } from "./PrivacyPage";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});
beforeEach(() => {
  localStorage.clear();
  // Only the clock: the mock's times read the same in every run.
  vi.useFakeTimers({ toFake: ["Date"], now: MOCK_NOW });
});

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="privacy" />);
  return { user, backend };
}

const section = (name: string | RegExp) => screen.findByRole("region", { name });

describe("privacy dashboard", () => {
  it("shows each plugin's declared and granted capabilities and when it used them", async () => {
    setup();
    const issues = await section("Issues 0.1.0");
    expect(within(issues).getByText("spellbar.issues")).toBeTruthy();
    const network = within(issues).getByText("Network").closest("div")?.parentElement;
    expect(network?.textContent).toContain("Declares: Connect to jsonplaceholder.typicode.com");
    expect(network?.textContent).toContain("Last used 2 minutes ago · Allowed");
    expect(within(issues).getByText(/Never used · Asks first/)).toBeTruthy();
    expect(within(issues).getByText("Storage 1.8 KB · Cache 47 KB")).toBeTruthy();

    // A plugin that is gone still shows what it was granted.
    const weather = await section("acme.weather");
    expect(within(weather).getByText(/No longer installed/)).toBeTruthy();
    expect(within(weather).getByText(/Granted: Connect to api.weather.example/)).toBeTruthy();
  });

  it("shows when background and tray commands run and why a run failed", async () => {
    setup();
    const issues = await section("Issues 0.1.0");
    expect(
      within(issues).getByText(
        "Background · Runs every minute · next in 41 seconds · last ran 19 seconds ago, took 312 ms",
      ),
    ).toBeTruthy();
    expect(
      within(issues).getByText(
        "Last run failed: jsonplaceholder.typicode.com did not answer in time",
      ),
    ).toBeTruthy();
  });

  it("revokes a grant, clears a plugin's data and turns a plugin off", async () => {
    const { user, backend } = setup();
    const issues = await section("Issues 0.1.0");

    await user.click(within(issues).getByRole("button", { name: "Revoke Network" }));
    await waitFor(async () => {
      const overview = await backend.privacyOverview();
      expect(overview.plugins[0]?.capabilities[0]?.state).toBe("deny");
    });
    expect(await within(issues).findByRole("button", { name: "Ask Again" })).toBeTruthy();

    await user.click(within(issues).getByRole("button", { name: "Clear Data…" }));
    const dialog = screen.getByRole("alertdialog", { name: "Clear the data of Issues?" });
    await user.click(within(dialog).getByRole("button", { name: "Clear Data" }));
    expect(await within(issues).findByText("Storage 0 bytes · Cache 0 bytes")).toBeTruthy();

    await user.click(within(issues).getByRole("switch", { name: "Issues turned on" }));
    await waitFor(() => expect(backend.current().plugins.disabled).toEqual(["spellbar.issues"]));
    expect(await within(issues).findByText(/Its commands are hidden/)).toBeTruthy();
    expect(within(issues).getAllByText(/turned off/).length).toBeGreaterThan(0);
  });

  it("forgets the approvals of a plugin that is gone", async () => {
    const { user } = setup();
    const weather = await section("acme.weather");
    await user.click(within(weather).getByRole("button", { name: "Forget Approvals" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "acme.weather" })).toBeNull());
  });

  it("lists the audit log newest first, filtered, a page at a time", async () => {
    const { user } = setup();
    const log = await section("Audit Log");
    const table = await within(log).findByRole("table", { name: "Audit log" });
    const rows = () => within(table).getAllByRole("row").slice(1);
    expect(rows()).toHaveLength(AUDIT_PAGE);
    const first = rows()[0];
    expect(first?.textContent).toContain("2 minutes ago");
    expect(first?.textContent).toContain("GET jsonplaceholder.typicode.com · 200");
    // The plugin by name, with its ID on hover.
    expect(within(first as HTMLElement).getByTitle("spellbar.issues").textContent).toBe("Issues");

    await user.click(within(log).getByRole("button", { name: "Show Older Entries" }));
    await waitFor(() => expect(rows()).toHaveLength(121));
    expect(within(log).queryByRole("button", { name: "Show Older Entries" })).toBeNull();

    await user.selectOptions(
      within(log).getByRole("combobox", { name: "Capability" }),
      "clipboard",
    );
    await waitFor(() => expect(rows().length).toBeLessThan(20));
    for (const row of rows()) expect(row.textContent).toContain("The user has not allowed it yet");

    await user.selectOptions(within(log).getByRole("combobox", { name: "Capability" }), "");
    await user.selectOptions(within(log).getByRole("combobox", { name: "Period" }), "hour");
    await waitFor(() => expect(rows()).toHaveLength(20));

    await user.selectOptions(within(log).getByRole("combobox", { name: "Plugin" }), "acme.weather");
    expect(await within(log).findByText("Nothing in the log for this filter.")).toBeTruthy();

    await user.click(within(log).getByRole("button", { name: "Export JSON…" }));
    expect(await within(log).findByText("Exported 0 entries.")).toBeTruthy();
  });

  it("lists the model's tools with when they were last called", async () => {
    const { user, backend } = setup();
    const tools = await section("Model Tools");
    expect(
      within(tools).getByText("Spellbar · Last called 5 minutes ago · Search the file index"),
    ).toBeTruthy();
    expect(within(tools).getByText(/Never called/)).toBeTruthy();
    const setPolicy = vi.spyOn(backend, "setToolPolicy");
    await user.selectOptions(within(tools).getByLabelText("Search Files: approval"), "ask");
    expect(setPolicy).toHaveBeenCalledWith("spellbar:search-files", "ask");
  });

  it("lists external AI providers with the features that use them", async () => {
    setup();
    const providers = await section("AI Providers");
    expect(
      within(providers).getByText(
        "On this computer · http://localhost:11434/v1 · Last asked 5 minutes ago · Used by Chat",
      ),
    ).toBeTruthy();
  });

  it("shows the app's own data and clears it after asking", async () => {
    const { user } = setup();
    const data = await section("Spellbar's Data");
    expect(within(data).getByText("42 clips · 1.3 MB")).toBeTruthy();
    expect(within(data).getByText("184,220 files · 9.0 MB")).toBeTruthy();
    await user.click(within(data).getByRole("button", { name: "Clear Search History" }));
    const dialog = screen.getByRole("alertdialog", { name: "Clear History?" });
    await user.click(within(dialog).getByRole("button", { name: "Clear History" }));
    expect(await within(data).findByText("0 searches · 0 bytes")).toBeTruthy();
  });
});

describe("privacy wording", () => {
  const row: AuditRow = {
    time: 0,
    plugin: "a.b",
    capability: "network",
    detail: "api.example.com",
    allowed: true,
    reason: null,
    method: "POST",
    status: 201,
    bytes: 2_048,
    error: null,
  };

  it("describes web requests without their bodies", () => {
    expect(auditDetail(row)).toBe("POST api.example.com · 201 · 2.0 KB");
    expect(auditDetail({ ...row, method: null, detail: "write" })).toBe("write");
    expect(auditOutcome(row)).toEqual({ tone: "ok", text: "Allowed" });
    expect(auditOutcome({ ...row, allowed: false, reason: "Not declared" }).tone).toBe("denied");
    expect(auditOutcome({ ...row, error: "No answer" })).toEqual({
      tone: "failed",
      text: "No answer",
    });
  });

  it("formats sizes and times", () => {
    expect(formatBytes(1)).toBe("1 byte");
    expect(formatBytes(1_536)).toBe("1.5 KB");
    expect(formatBytes(50 * 1024 * 1024)).toBe("50 MB");
    expect(timeAgo(null, 0)).toBe("never");
    expect(timeAgo(0, 5_000)).toBe("just now");
    expect(timeAgo(0, 61_000)).toBe("1 minute ago");
    expect(timeAgo(0, 3 * 86_400_000)).toBe("3 days ago");
    expect(timeUntil(1)).toBe("in 1 second");
    expect(timeUntil(600)).toBe("in 10 minutes");
    expect(capabilityTitle("fs.read")).toBe("Read Files");
    expect(capabilityTitle("custom")).toBe("Custom");
    expect(storeSummary("ranking", 1, 16)).toBe("1 learned pick · 16 bytes");
  });
});
