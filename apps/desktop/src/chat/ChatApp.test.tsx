import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockChatBackend, type MockChatOptions, SAMPLE_CHATS } from "../ipc/mockChat";
import { ChatApp, composerPlaceholder, emptyNote, updatedText } from "./ChatApp";

afterEach(cleanup);

function setup(options: MockChatOptions = {}) {
  const backend = createMockChatBackend({ chats: SAMPLE_CHATS, ...options });
  const user = userEvent.setup();
  render(<ChatApp backend={backend} platform="linux" />);
  return { user, backend };
}

const composer = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const sidebar = () => screen.getByRole("navigation", { name: "Conversations" });

describe("chat window", () => {
  it("says before anything is typed that no model can answer, with a way to Settings", async () => {
    const { user, backend } = setup({
      chats: [],
      unavailable: "No on-device model is installed yet. Download one in Settings › AI.",
    });
    const open = vi.spyOn(backend, "openSettings");
    expect(await screen.findByText(/No on-device model is installed yet/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Open AI Settings" }));
    expect(open).toHaveBeenCalled();
  });

  it("shows no notice when a model can answer", async () => {
    setup({ chats: [] });
    await waitFor(() => expect(composer()).toBeTruthy());
    expect(screen.queryByRole("button", { name: "Open AI Settings" })).toBeNull();
  });

  it("lists conversations, newest first, and opens one", async () => {
    const { user } = setup();
    const list = sidebar();
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(2));
    const titles = within(list)
      .getAllByRole("button")
      .slice(1)
      .map((button) => button.querySelector("span")?.textContent);
    expect(titles).toEqual(["Regex for ISO dates", "Polish the release notes"]);

    await user.click(within(list).getByText("Polish the release notes"));
    expect(await screen.findByRole("heading", { name: "Polish the release notes" })).toBeTruthy();
    const main = screen.getByRole("main");
    expect(within(main).getByText("We fixed a lot of bugs, and it's faster now.")).toBeTruthy();
    expect(screen.getByText("Selected text")).toBeTruthy();
  });

  it("sends with Enter, keeps Shift+Enter for new lines, and streams the answer", async () => {
    const { user, backend } = setup({ chats: [], answer: () => "Paris is the **capital**." });
    const send = vi.spyOn(backend, "send");
    await user.type(composer(), "Capital of France?{Shift>}{Enter}{/Shift}Short please");
    expect(composer().value).toBe("Capital of France?\nShort please");
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(send).toHaveBeenCalledWith(null, "Capital of France?\nShort please", [], null),
    );
    expect(await screen.findByText("capital", { selector: "strong" })).toBeTruthy();
    expect(composer().value).toBe("");
    await waitFor(() =>
      expect(within(sidebar()).getByText("Capital of France? Short please")).toBeTruthy(),
    );
  });

  it("asks on a card before a tool runs and shows the call it made", async () => {
    const { user, backend } = setup({ chats: [], answer: () => "Found two files." });
    const decide = vi.spyOn(backend, "decideTool");
    await user.type(composer(), "Find my budget files{Enter}");
    const card = await screen.findByRole("region", { name: "Allow Search Files?" });
    expect(within(card).getByText("Search the file index")).toBeTruthy();
    expect(within(card).getByText(/"query": "budget"/)).toBeTruthy();
    // Allow Once has the focus: Enter allows the call.
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(decide).toHaveBeenCalledWith(
        expect.any(Number),
        expect.stringMatching(/^call_/),
        "allow",
      ),
    );
    expect(await within(screen.getByRole("main")).findByText("Found two files.")).toBeTruthy();
    const run = screen.getByText("Search Files").closest("details") as HTMLElement;
    expect(within(run).getByText("Ran")).toBeTruthy();
    expect(within(run).getByText(/Budget 2027.xlsx/)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Allow Search Files?" })).toBeNull();
  });

  it("tells the model when the user denies a tool", async () => {
    const { user } = setup({ chats: [], answer: () => "I could not look." });
    await user.type(composer(), "Find my files{Enter}");
    const card = await screen.findByRole("region", { name: "Allow Search Files?" });
    await user.click(within(card).getByRole("button", { name: "Don’t Allow" }));
    const main = screen.getByRole("main");
    expect(await within(main).findByText("I could not look.")).toBeTruthy();
    expect(within(main).getByText("Not allowed")).toBeTruthy();
  });

  it("attaches the clipboard and the text the app offered", async () => {
    const { user, backend } = setup({
      chats: [],
      clipboard: "from the clipboard",
      target: { conversation: null, attachment: { title: "Selected text", text: "selected" } },
    });
    const send = vi.spyOn(backend, "send");
    expect(await screen.findByText("Selected text")).toBeTruthy();
    await user.click(composer());
    await user.keyboard("{Control>}{Shift>}v{/Shift}{/Control}");
    expect(await screen.findByText("Clipboard")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Remove Selected text" }));
    await user.type(composer(), "Summarise{Enter}");
    await waitFor(() =>
      expect(send).toHaveBeenCalledWith(
        null,
        "Summarise",
        [{ title: "Clipboard", text: "from the clipboard" }],
        null,
      ),
    );
  });

  it("shows an answer that failed before the window knew the chat", async () => {
    const backend = createMockChatBackend({ chats: [] });
    const listeners: Parameters<typeof backend.onStream>[0][] = [];
    const onStream = backend.onStream.bind(backend);
    backend.onStream = (listener) => {
      listeners.push(listener);
      return onStream(listener);
    };
    const send = backend.send.bind(backend);
    backend.send = async (...args) => {
      const sent = await send(...args);
      await backend.stop(sent.id);
      for (const listener of listeners) {
        listener({
          conversation: sent.id,
          text: "",
          done: true,
          error: "No model",
          saved: false,
          card: null,
          running: null,
        });
      }
      return sent;
    };
    const user = userEvent.setup();
    render(<ChatApp backend={backend} platform="linux" />);
    await user.type(composer(), "Hello{Enter}");
    expect(await screen.findByText("No model")).toBeTruthy();
    expect(screen.queryByText("Thinking…")).toBeNull();
  });

  it("stops an answer with Escape and keeps what was written", async () => {
    const { user, backend } = setup({
      chats: [],
      wordMs: 30,
      answer: () => "one two three four five six",
    });
    const stop = vi.spyOn(backend, "stop");
    await user.type(composer(), "Count{Enter}");
    await screen.findByText(/^one/);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(stop).toHaveBeenCalled());
    await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());
    expect(screen.queryByText("one two three four five six")).toBeNull();
  });

  it("regenerates, renames and deletes from the keyboard", async () => {
    const { user, backend } = setup({ target: { conversation: 2, attachment: null } });
    const regenerate = vi.spyOn(backend, "regenerate");
    await screen.findByRole("heading", { name: "Regex for ISO dates" });
    await user.click(composer());

    await user.keyboard("{Control>}r{/Control}");
    await waitFor(() => expect(regenerate).toHaveBeenCalledWith(2));

    await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeTruthy());
    await user.keyboard("{Control>}e{/Control}");
    const title = screen.getByRole("textbox", { name: "Chat title" });
    await user.clear(title);
    await user.type(title, "Date patterns{Enter}");
    expect(await screen.findByRole("heading", { name: "Date patterns" })).toBeTruthy();
    await waitFor(() => expect(within(sidebar()).getByText("Date patterns")).toBeTruthy());

    await user.keyboard("{Control>}{Backspace}{/Control}");
    const dialog = screen.getByRole("alertdialog", { name: "Delete this chat?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(await screen.findByRole("heading", { name: "New Chat" })).toBeTruthy();
    await waitFor(() => expect(within(sidebar()).getAllByRole("listitem")).toHaveLength(1));
  });

  it("searches conversations by their messages", async () => {
    const { user } = setup();
    await user.keyboard("{Control>}f{/Control}");
    await user.keyboard("faster");
    await waitFor(() => expect(within(sidebar()).getAllByRole("listitem")).toHaveLength(1));
    expect(within(sidebar()).getByText("Polish the release notes")).toBeTruthy();
    await user.keyboard("zzz");
    expect(await within(sidebar()).findByText("No chats match")).toBeTruthy();
  });

  it("saves instructions for one chat", async () => {
    const { user, backend } = setup({ target: { conversation: 2, attachment: null } });
    const setPrompt = vi.spyOn(backend, "setSystemPrompt");
    await screen.findByRole("heading", { name: "Regex for ISO dates" });
    await user.click(screen.getByRole("button", { name: "Instructions" }));
    await user.type(screen.getByLabelText("Instructions for this chat"), "Answer briefly.");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(setPrompt).toHaveBeenCalledWith(2, "Answer briefly."));
  });
});

describe("composerPlaceholder", () => {
  it("names a provider and says when messages leave the computer", () => {
    expect(composerPlaceholder(false, null)).toBe("Ask the on-device model…");
    expect(composerPlaceholder(false, { name: "Ollama", leavesDevice: false })).toBe("Ask Ollama…");
    expect(composerPlaceholder(false, { name: "Cloud", leavesDevice: true })).toBe(
      "Ask Cloud (leaves this computer)…",
    );
    expect(composerPlaceholder(true, { name: "Cloud", leavesDevice: true })).toBe(
      "Reply (sent to Cloud)…",
    );
  });

  it("says in an empty chat where messages go", () => {
    expect(emptyNote(null)).toMatch(/runs on this computer/);
    expect(emptyNote({ name: "Ollama", leavesDevice: false })).toMatch(
      /nothing you write leaves it/,
    );
    expect(emptyNote({ name: "Work", leavesDevice: true })).toBe(
      "Ask anything. Work answers, so what you write is sent to it.",
    );
  });

  it("starts a chat with a preset and changes it later", async () => {
    const { user, backend } = setup({
      chats: [],
      presets: [{ id: "pirate", name: "Pirate" }],
    });
    const send = vi.spyOn(backend, "send");
    const setPreset = vi.spyOn(backend, "setPreset");
    const picker = (await screen.findByRole("combobox", { name: "Preset" })) as HTMLSelectElement;
    await user.selectOptions(picker, "pirate");
    await user.type(screen.getByRole("textbox", { name: "Message" }), "Ahoy{Enter}");
    await waitFor(() => expect(send).toHaveBeenCalledWith(null, "Ahoy", [], "pirate"));
    await waitFor(() => expect(picker.value).toBe("pirate"));
    await user.selectOptions(picker, "");
    await waitFor(() => expect(setPreset).toHaveBeenCalledWith(expect.any(Number), null));
  });

  it("shows the preset of a chat continued from the bar, and follows preset changes", async () => {
    const [first] = SAMPLE_CHATS;
    if (!first) throw new Error("no sample chat");
    const { backend } = setup({
      chats: [{ ...first, preset: "pirate" }],
      target: { conversation: first.id, attachment: null },
      presets: [{ id: "pirate", name: "Pirate" }],
    });
    const picker = (await screen.findByRole("combobox", { name: "Preset" })) as HTMLSelectElement;
    await waitFor(() => expect(picker.value).toBe("pirate"));
    backend.changePresets([
      { id: "pirate", name: "Captain" },
      { id: "reviewer", name: "Code Reviewer" },
    ]);
    expect(await screen.findByRole("option", { name: "Captain" })).toBeTruthy();
    expect(screen.getByRole("option", { name: "Code Reviewer" })).toBeTruthy();
  });

  it("shows the chat's provider in the composer", async () => {
    setup({ provider: { name: "Cloud", leavesDevice: true }, chats: [] });
    expect(await screen.findByPlaceholderText("Ask Cloud (leaves this computer)…")).toBeTruthy();
  });
});

describe("updatedText", () => {
  it("says the time today, Yesterday, then the date", () => {
    const now = new Date(2026, 11, 13, 15, 0).getTime();
    expect(updatedText(new Date(2026, 11, 13, 9, 30).getTime(), now)).toMatch(/09.30|9.30/);
    expect(updatedText(new Date(2026, 11, 12, 9, 30).getTime(), now)).toBe("Yesterday");
    expect(updatedText(new Date(2026, 11, 1).getTime(), now)).toMatch(/1/);
  });
});
