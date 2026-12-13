import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend, type MockSettingsOptions } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import type { AiModel } from "../types";
import { aiIntro, formatBytes, modelBanner, statusText } from "./AiPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup(options: MockSettingsOptions = {}) {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend(options);
  render(<SettingsApp backend={backend} platform="linux" initialPage="ai" />);
  return { user, backend };
}

const row = (id: string) => document.getElementById(`model-${id}`) as HTMLElement;

describe("AI page", () => {
  it("lists the models with the recommended one, and downloads one", async () => {
    const { user, backend } = setup();
    const download = vi.spyOn(backend, "downloadModel");
    expect(await screen.findByText("Download a model below to start using AI.")).toBeTruthy();
    const small = row("chat-small");
    expect(within(small).getByText("Recommended")).toBeTruthy();
    expect(within(small).getByText("1.3 GB")).toBeTruthy();
    await user.click(within(small).getByRole("button", { name: "Download" }));
    expect(download).toHaveBeenCalledWith("chat-small");
    expect(await within(row("chat-small")).findByText("Installed · in use")).toBeTruthy();
    expect(screen.getByRole("option", { name: "Chat (Small)" })).toBeTruthy();
  });

  it("asks for a model only for the features that answer on this computer", async () => {
    const { user } = setup();
    expect(await screen.findByText("Download a model below to start using AI.")).toBeTruthy();
    const providers = await screen.findByRole("region", { name: "Answer With" });
    await user.selectOptions(within(providers).getByLabelText("Chat answers with"), "ollama");
    await user.selectOptions(within(providers).getByLabelText("Quick AI answers with"), "ollama");
    expect(
      await screen.findByText(
        "Chat and Quick AI answer with Ollama. Download a model below to use AI Commands, Translate and Extensions on this computer.",
      ),
    ).toBeTruthy();
    await user.selectOptions(
      within(providers).getByLabelText("AI Commands answers with"),
      "ollama",
    );
    await user.selectOptions(within(providers).getByLabelText("Translate answers with"), "ollama");
    await user.selectOptions(
      within(providers).getByLabelText("Extensions answers with"),
      "ollama",
    );
    await waitFor(() => expect(screen.queryByText(/Download a model below/)).toBeNull());
  });

  it("asks before deleting a model", async () => {
    const { user, backend } = setup({ ai: { installed: ["chat-mini"] } });
    const remove = vi.spyOn(backend, "deleteModel");
    await screen.findByText("Chat (Mini)", { selector: "span" });
    const mini = row("chat-mini");
    await user.click(await within(mini).findByRole("button", { name: "Delete" }));
    const dialog = screen.getByRole("alertdialog", { name: "Delete Chat (Mini)?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(remove).toHaveBeenCalledWith("chat-mini");
    expect(await within(row("chat-mini")).findByRole("button", { name: "Download" })).toBeTruthy();
  });

  it("saves the runtime's limits", async () => {
    const { user, backend } = setup();
    const field = await screen.findByLabelText("Context Length");
    await user.clear(field);
    await user.type(field, "4096{Enter}");
    await waitFor(() => expect(backend.current().ai.contextLength).toBe(4096));
    await user.click(screen.getByRole("switch", { name: "Use the GPU" }));
    await waitFor(() => expect(backend.current().ai.gpu).toBe(false));
    const idle = screen.getByLabelText("Unload After");
    await user.clear(idle);
    await user.type(idle, "5000{Enter}");
    expect(await screen.findByText("Enter a whole number from 0 to 1440")).toBeTruthy();
  });

  it("adds and edits AI commands", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Add Command" }));
    await user.type(screen.getByLabelText("Name"), "Reply Politely");
    await user.click(screen.getByRole("button", { name: "Add Command" }));
    expect(await screen.findByText("Enter a prompt")).toBeTruthy();
    await user.type(screen.getByLabelText("Prompt"), "Reply to: {{selection}");
    await user.selectOptions(screen.getByLabelText("Answer"), "replace");
    await user.click(screen.getByRole("button", { name: "Add Command" }));
    expect(await screen.findByText("Reply Politely")).toBeTruthy();
    const [command] = (await backend.aiState()).commands;
    expect(command?.fields).toEqual({
      name: "Reply Politely",
      prompt: "Reply to: {selection}",
      system: "",
      output: "replace",
      icon: "",
    });

    const commands = screen.getByRole("region", { name: "AI Commands" });
    await user.click(within(commands).getByRole("button", { name: "Edit" }));
    await user.type(screen.getByLabelText("Emoji"), "✉️{Escape}");
    expect(screen.queryByLabelText("Emoji")).toBeNull();
  });
});

describe("AI tools", () => {
  it("lists the tools by who offers them and changes how they are approved", async () => {
    const { user, backend } = setup();
    const tools = await screen.findByRole("region", { name: "Tools" });
    expect(within(tools).getByText("Search Files")).toBeTruthy();
    expect(within(tools).getByText("Issues")).toBeTruthy();
    expect(within(tools).getByText("Connect to api.example.com")).toBeTruthy();
    const policy = within(tools).getByLabelText("Read Clipboard History: approval");
    expect((policy as HTMLSelectElement).value).toBe("ask");
    await user.selectOptions(policy, "off");
    await waitFor(async () => {
      const tool = (await backend.aiState()).tools.find(
        (candidate) => candidate.key === "spellbar:clipboard-history",
      );
      expect(tool?.policy).toBe("off");
    });
  });
});

describe("statusText", () => {
  const model = {
    size: 1000,
    status: { state: "notInstalled" },
    inUse: false,
  } as unknown as AiModel;

  it("says how far a download is and where a model stands", () => {
    expect(statusText(model, { downloaded: 250, total: 1000, verifying: false })).toBe(
      "Downloading… 25% of 1000 B",
    );
    expect(statusText(model, { downloaded: 1000, total: 1000, verifying: true })).toBe(
      "Checking the download…",
    );
    expect(statusText({ ...model, status: { state: "partial", downloaded: 400 } }, null)).toBe(
      "Paused at 400 B of 1000 B",
    );
    expect(formatBytes(1.28 * 1024 ** 3)).toBe("1.3 GB");
    expect(formatBytes(532_517_120)).toBe("508 MB");
  });
});

describe("where answers come from", () => {
  const route = (feature: string, provider: string | null = null, leavesDevice = false) => ({
    feature,
    provider,
    leavesDevice,
  });

  it("prompts for a download unless a provider answers everything", () => {
    const device = ["chat", "quick-ai", "commands", "translate"].map((feature) => route(feature));
    expect(modelBanner(device)).toBe("Download a model below to start using AI.");
    expect(modelBanner([route("chat", "OpenAI", true), ...device.slice(1)])).toBe(
      "Chat answers with OpenAI. Download a model below to use Quick AI, AI Commands and Translate on this computer.",
    );
    expect(
      modelBanner([
        route("chat", "OpenAI", true),
        route("quick-ai", "Ollama"),
        route("commands"),
        route("translate"),
      ]),
    ).toBe(
      "Chat and Quick AI use your providers. Download a model below to use AI Commands and Translate on this computer.",
    );
    expect(modelBanner(device.map((entry) => ({ ...entry, provider: "Ollama" })))).toBeNull();
  });

  it("says which features send what is asked off this computer", () => {
    expect(aiIntro(undefined)).toContain("nothing you ask leaves it");
    expect(aiIntro([route("chat", "Ollama")])).toContain("nothing you ask leaves it");
    expect(aiIntro([route("chat", "OpenAI", true), route("translate", "OpenAI", true)])).toContain(
      "Chat and Translate send what you ask to OpenAI.",
    );
  });
});
