import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { keyOf } from "./ProvidersSettings";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="ai" />);
  return { user, backend };
}

describe("Provider settings", () => {
  it("adds a provider with a key and marks it as leaving the computer", async () => {
    const { user, backend } = setup();
    const section = await screen.findByRole("region", { name: "Providers" });
    expect(within(section).getByText("On this computer")).toBeTruthy();
    const save = vi.spyOn(backend, "saveAiProvider");
    await user.click(within(section).getByRole("button", { name: "Add Provider" }));
    await user.selectOptions(within(section).getByLabelText("Kind"), "anthropic");
    expect((within(section).getByLabelText("Base URL") as HTMLInputElement).value).toBe(
      "https://api.anthropic.com",
    );
    await user.type(within(section).getByLabelText("Model"), "claude-test");
    await user.type(within(section).getByLabelText("API Key"), "sk-secret");
    await user.click(within(section).getByRole("button", { name: "Check Connection" }));
    expect(await within(section).findByText("Connected · 2 models")).toBeTruthy();
    await user.click(within(section).getByRole("button", { name: "Add Provider" }));
    expect(save).toHaveBeenCalledWith(
      {
        id: null,
        name: "Anthropic-compatible",
        kind: "anthropic",
        baseUrl: "https://api.anthropic.com",
        model: "claude-test",
      },
      "sk-secret",
    );
    expect(await within(section).findByText("Leaves this computer")).toBeTruthy();
    expect(within(section).getByText("API key in the keychain")).toBeTruthy();
  });

  it("says when API keys are kept in an encrypted file because there is no keyring", async () => {
    const user = userEvent.setup();
    const backend = createMockSettingsBackend();
    const providers = backend.aiProviders.bind(backend);
    vi.spyOn(backend, "aiProviders").mockImplementation(async () => ({
      ...(await providers()),
      keysInFile: true,
    }));
    render(<SettingsApp backend={backend} platform="linux" initialPage="ai" />);
    const section = await screen.findByRole("region", { name: "Providers" });
    expect(
      within(section).getByText(
        /API keys are stored in an encrypted file because no keyring is available\./,
      ),
    ).toBeTruthy();
    await user.click(within(section).getByRole("button", { name: "Add Provider" }));
    expect(within(section).getByLabelText("API Key")).toBeTruthy();
  });

  it("refuses plain HTTP to another computer", async () => {
    const { user } = setup();
    const section = await screen.findByRole("region", { name: "Providers" });
    await user.click(within(section).getByRole("button", { name: "Add Provider" }));
    const url = within(section).getByLabelText("Base URL");
    await user.clear(url);
    await user.type(url, "http://example.com/v1");
    await user.type(within(section).getByLabelText("Model"), "m");
    await user.type(within(section).getByLabelText("Name"), "Remote");
    await user.click(within(section).getByRole("button", { name: "Add Provider" }));
    expect((await within(section).findByRole("alert")).textContent).toContain("https://");
  });

  it("chooses a provider per feature, on the device by default", async () => {
    const { user, backend } = setup();
    const section = await screen.findByRole("region", { name: "Answer With" });
    const chat = within(section).getByRole("combobox", { name: "Chat answers with" });
    expect((chat as HTMLSelectElement).value).toBe("");
    await user.selectOptions(chat, "ollama");
    await waitFor(async () =>
      expect(
        (await backend.aiProviders()).features.find((choice) => choice.feature === "chat")
          ?.provider,
      ).toBe("ollama"),
    );
    // Ollama runs here, so nothing is said about sending text away.
    expect(within(section).queryByRole("note")).toBeNull();
  });

  it("keeps, replaces or forgets the stored key", () => {
    expect(keyOf({ key: "", forgetKey: false })).toBeNull();
    expect(keyOf({ key: " new ", forgetKey: false })).toBe("new");
    expect(keyOf({ key: "", forgetKey: true })).toBe("");
  });
});
