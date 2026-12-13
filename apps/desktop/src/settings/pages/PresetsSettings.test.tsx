import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { answererOf, fieldsOf, presetSummary } from "./PresetsSettings";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="ai" />);
  return { user, backend };
}

describe("Preset settings", () => {
  it("lists presets and adds one with a provider, temperature and tools", async () => {
    const { user, backend } = setup();
    const section = await screen.findByRole("region", { name: "Presets" });
    expect(within(section).getByText("Code Reviewer")).toBeTruthy();
    expect(within(section).getByText("Default model · Temperature 0.2 · 1 tool")).toBeTruthy();
    const save = vi.spyOn(backend, "saveAiPreset");
    await user.click(within(section).getByRole("button", { name: "Add Preset" }));
    await user.type(within(section).getByLabelText("Name"), "Pirate");
    await user.type(within(section).getByLabelText("Instructions"), "Talk like a pirate.");
    await waitFor(() =>
      expect(
        within(within(section).getByLabelText("Answers With")).queryByText(
          "Ollama (on this computer)",
        ),
      ).toBeTruthy(),
    );
    await user.selectOptions(within(section).getByLabelText("Answers With"), "provider:ollama");
    await user.type(within(section).getByLabelText("Temperature"), "0.8");
    await user.click(within(section).getByRole("checkbox", { name: "Every tool" }));
    await user.click(within(section).getByRole("checkbox", { name: "Current Date and Time" }));
    await user.click(within(section).getByRole("button", { name: "Add Preset" }));
    expect(save).toHaveBeenCalledWith({
      id: null,
      name: "Pirate",
      instructions: "Talk like a pirate.",
      model: null,
      provider: "ollama",
      temperature: 0.8,
      tools: ["spellbar:current-time"],
    });
    expect(await within(section).findByText("Ollama · Temperature 0.8 · 1 tool")).toBeTruthy();
  });

  it("shares a preset and imports it again", async () => {
    const { user } = setup();
    const section = await screen.findByRole("region", { name: "Presets" });
    await user.click(within(section).getByRole("button", { name: "Share" }));
    expect(await within(section).findByText("Copied “Code Reviewer” to share.")).toBeTruthy();
    await user.click(within(section).getByRole("button", { name: "Import from Clipboard" }));
    await waitFor(() => expect(within(section).getAllByText("Code Reviewer")).toHaveLength(2));
  });

  it("refuses a temperature out of range", () => {
    const draft = {
      id: null,
      name: "Hot",
      instructions: "",
      answerer: "model:qwen",
      temperature: "3",
      tools: null,
    };
    expect(fieldsOf(draft)).toBe("The temperature is between 0 and 2.");
    expect(fieldsOf({ ...draft, temperature: "" })).toMatchObject({
      model: "qwen",
      provider: null,
      temperature: null,
    });
  });

  it("names who answers", () => {
    expect(answererOf({ provider: "p", model: "m" })).toBe("provider:p");
    expect(answererOf({})).toBe("");
    expect(
      presetSummary(
        { id: "x", name: "X", instructions: "", model: "m", tools: [] },
        { models: { m: "Small Model" }, providers: {} },
      ),
    ).toBe("Small Model · No tools");
  });
});
