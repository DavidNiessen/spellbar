import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import {
  applyTestUpdate,
  moved,
  scheduleKind,
  type TestState,
  triggerSummary,
} from "./WorkflowsPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const backend = createMockSettingsBackend();
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage="workflows" />);
  return { user, backend };
}

async function openEditor(user: ReturnType<typeof userEvent.setup>, name: string) {
  await user.click(await screen.findByRole("button", { name: `Edit ${name}` }));
  return screen.findByRole("heading", { level: 2, name: name });
}

describe("workflow editor helpers", () => {
  it("sums up triggers and tells schedules apart", () => {
    expect(triggerSummary({ type: "keyword", keyword: "tr" })).toBe("Keyword “tr”");
    expect(triggerSummary({ type: "keyword" })).toBe("Keyword in the Bar");
    expect(triggerSummary({ type: "hotkey", hotkey: "Ctrl+Shift+T" })).toBe("Hotkey Ctrl+Shift+T");
    expect(triggerSummary({ type: "schedule", at: "09:00", days: ["mon"] })).toBe(
      "At 09:00 on mon",
    );
    expect(triggerSummary({ type: "schedule", every: "30m" })).toBe("Every 30m");
    expect(triggerSummary({ type: "clipboard" })).toBe("Copied text");
    expect(scheduleKind({ type: "schedule", cron: "0 9 * * *" })).toBe("cron");
    expect(scheduleKind({ type: "schedule", at: "09:00" })).toBe("at");
    expect(scheduleKind({ type: "schedule" })).toBe("every");
  });

  it("moves steps and follows test events", () => {
    expect(moved(["a", "b", "c"], 0, 2)).toEqual(["b", "c", "a"]);
    expect(moved(["a", "b"], 0, -1)).toEqual(["a", "b"]);
    let state: TestState = { run: 1, steps: {}, finished: null };
    state = applyTestUpdate(state, { kind: "stepStarted", index: 0 });
    expect(state.steps).toMatchObject({ 0: { status: "running" } });
    state = applyTestUpdate(state, {
      kind: "effect",
      index: 0,
      effect: "copy",
      title: "",
      text: "hi",
      performed: false,
    });
    state = applyTestUpdate(state, {
      kind: "stepFinished",
      index: 0,
      record: {
        id: "step1",
        label: "step1",
        kind: "copy",
        status: "succeeded",
        error: null,
        millis: 2,
        outputChars: 2,
        target: null,
      },
      output: "hi",
      truncated: false,
    });
    expect(state.steps).toMatchObject({ 0: { status: "succeeded", output: "hi" } });
    expect(Object.values(state.steps)[0]).toMatchObject({ effects: [{ text: "hi" }] });
  });
});

describe("workflows settings", () => {
  it("lists workflows with their problems and runs, and turns them off", async () => {
    const { user, backend } = setup();
    const list = await screen.findByRole("list", { name: "Workflows" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("Clean Copied Links"),
      expect.stringContaining("Clean Up and Translate"),
      expect.stringContaining("File Invoices"),
      expect.stringContaining("Standup Notes"),
    ]);
    expect(rows[2]?.textContent).toContain("1 Error");
    expect(rows[1]?.textContent).toContain("Succeeded");
    await user.click(screen.getByRole("switch", { name: "Clean Up and Translate On" }));
    await waitFor(async () => {
      const document = await backend.workflow("translate-selection");
      expect(document.spec?.enabled).toBe(false);
    });
  });

  it("creates a workflow and opens it", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: /New Workflow/ }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Shout{Enter}");
    await screen.findByRole("heading", { level: 2, name: "Shout" });
    screen.getByRole("listitem", { name: "Step 1: Template" });
  });

  it("edits triggers and steps, checks them and saves the file", async () => {
    const { user, backend } = setup();
    await openEditor(user, "Clean Up and Translate");
    const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    // A step without its command is a problem, shown on the step.
    await user.selectOptions(screen.getByRole("combobox", { name: "Step to add" }), "command");
    await user.click(screen.getByRole("button", { name: /Add Step/ }));
    const added = await screen.findByRole("listitem", { name: "Step 4: Run Command" });
    await within(added).findByText(/needs a command ID/);
    expect((screen.getByRole("button", { name: "Run Test" }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    await user.type(within(added).getByRole("combobox", { name: "Command" }), "clipboard:history");
    await waitFor(() => expect(within(added).queryByText(/needs a command ID/)).toBeNull());

    // Reorder: the new step goes first.
    for (const label of ["Move step 4 up", "Move step 3 up", "Move step 2 up"]) {
      await user.click(screen.getByRole("button", { name: label }));
    }
    screen.getByRole("listitem", { name: "Step 1: Run Command" });

    // A schedule trigger, by time of day.
    await user.selectOptions(screen.getByRole("combobox", { name: "Trigger to add" }), "schedule");
    await user.click(screen.getByRole("button", { name: /Add Trigger/ }));
    const schedule = screen.getByRole("group", { name: "Trigger 3" });
    await user.click(within(schedule).getByRole("radio", { name: "Time of day" }));
    await user.click(within(schedule).getByRole("checkbox", { name: "Fri" }));

    await user.click(save);
    await waitFor(async () => {
      const document = await backend.workflow("translate-selection");
      expect(document.spec?.steps?.[0]).toMatchObject({
        type: "command",
        command: "clipboard:history",
      });
      expect(document.spec?.triggers?.[2]).toMatchObject({
        type: "schedule",
        at: "09:00",
        days: ["fri"],
      });
    });
    await waitFor(() => expect(save.disabled).toBe(true));
  });

  it("test-runs the workflow step by step", async () => {
    const { user } = setup();
    await openEditor(user, "Clean Up and Translate");
    await user.type(screen.getByRole("textbox", { name: "Argument “text”" }), "  good morning ");
    await user.click(screen.getByRole("button", { name: "Run Test" }));
    const results = await screen.findByRole("list", { name: "Test results" });
    await waitFor(() =>
      expect(within(results).getAllByRole("listitem")[2]?.textContent).toContain("Would show"),
    );
    const steps = within(results).getAllByRole("listitem");
    expect(steps).toHaveLength(3);
    expect(steps[0]?.textContent).toContain("1. Tidy the text");
    expect(steps[0]?.textContent).toContain("good morning");
    expect(steps[1]?.textContent).toContain("Übersetzung: good morning");
    expect(steps[2]?.textContent).toContain("Would show in the bar “German”");
    // The test run is in the history.
    const runs = await screen.findByRole("list", { name: "Recent runs" });
    await within(runs).findByText(/Test run/);
  });

  it("shows the file and opens a workflow the bar asked for", async () => {
    const { user, backend } = setup();
    await openEditor(user, "Standup Notes");
    await user.click(screen.getByRole("radio", { name: "File" }));
    const file = screen.getByRole("textbox", { name: "Workflow file" }) as HTMLTextAreaElement;
    expect(file.value).toContain('name = "Standup Notes"');
    await user.click(screen.getByRole("button", { name: "All Workflows" }));
    backend.showWorkflow("link-cleaner");
    await screen.findByRole("heading", { level: 2, name: "Clean Copied Links" });
  });
});
