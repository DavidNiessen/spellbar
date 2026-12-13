import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockTranslatorBackend, type MockTranslatorOptions } from "../ipc/mockTranslator";
import { languageLabel, TranslatorApp, whoTranslates } from "./TranslatorApp";

afterEach(cleanup);

const ENGLISH = "Good morning! The meeting moves to Thursday at ten.";
const GERMAN = "Guten Morgen! Das Meeting wird auf Donnerstag um zehn verschoben.";
const FRENCH = "Bonjour ! La réunion est déplacée à jeudi à dix heures.";

function setup(options: MockTranslatorOptions = {}) {
  const backend = createMockTranslatorBackend(options);
  const user = userEvent.setup();
  render(<TranslatorApp backend={backend} platform="linux" />);
  return { user, backend };
}

const source = () =>
  screen.getByRole("textbox", { name: "Text to translate" }) as HTMLTextAreaElement;
const from = () => screen.getByRole("combobox", { name: "Translate from" }) as HTMLSelectElement;
const to = () => screen.getByRole("combobox", { name: "Translate to" }) as HTMLSelectElement;
const result = () => screen.getByRole("region", { name: "Translation" });

describe("translator window", () => {
  it("translates the selected text it opens with, shows the language, copies and pastes", async () => {
    const { user, backend } = setup({ open: { text: ENGLISH, from: "selection", target: null } });
    expect(await within(result()).findByText(GERMAN)).toBeTruthy();
    expect(source().value).toBe(ENGLISH);
    expect(screen.getByText("From the selected text")).toBeTruthy();
    expect(within(from()).getByRole("option", { name: "Detected: English" })).toBeTruthy();
    expect(to().value).toBe("German");
    expect(backend.last()).toMatchObject({ text: ENGLISH, source: null, target: "German" });

    await user.click(screen.getByRole("button", { name: /^Copy/ }));
    expect(await screen.findByText("Copied the translation")).toBeTruthy();
    await user.keyboard("{Control>}{Enter}{/Control}");
    await waitFor(() => expect(backend.output()).toEqual([`copy ${GERMAN}`, `paste ${GERMAN}`]));
  });

  it("translates what is typed once typing pauses, into the language remembered", async () => {
    const { user, backend } = setup({ target: "French" });
    await waitFor(() => expect(to().value).toBe("French"));
    await user.type(source(), "Hello there");
    expect(await within(result()).findByText("Hello there (French)")).toBeTruthy();
    expect(screen.getByText("11 characters")).toBeTruthy();

    await user.selectOptions(to(), "Spanish");
    expect(await within(result()).findByText("Hello there (Spanish)")).toBeTruthy();
    expect(backend.remembered()).toBe("Spanish");

    await user.selectOptions(from(), "German");
    await waitFor(() => expect(backend.last()?.source).toBe("German"));
  });

  it("swaps the languages and the texts", async () => {
    const { user, backend } = setup({ open: { text: ENGLISH, from: "bar", target: "French" } });
    expect(await within(result()).findByText(FRENCH)).toBeTruthy();
    // A language handed over is not remembered.
    expect(backend.remembered()).toBe("German");
    await user.click(screen.getByRole("button", { name: "Swap Languages" }));
    await waitFor(() => expect(source().value).toBe(FRENCH));
    expect(from().value).toBe("French");
    expect(to().value).toBe("English");
    expect(await within(result()).findByText(ENGLISH)).toBeTruthy();
    expect(backend.remembered()).toBe("English");
  });

  it("takes the text of the next opening", async () => {
    const { backend } = setup();
    await waitFor(() => expect(to().value).toBe("German"));
    backend.show({ text: FRENCH, from: "selection", target: null });
    expect(await within(result()).findByText(GERMAN)).toBeTruthy();
    expect(within(from()).getByRole("option", { name: "Detected: French" })).toBeTruthy();
  });

  it("points to the settings when no model can translate", async () => {
    const { user, backend } = setup({
      failure: "No on-device model is installed yet. Download one in Settings › AI.",
    });
    await user.type(source(), "Hi");
    expect(await within(result()).findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open AI Settings" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Paste/ })).toHaveProperty("disabled", true);
    expect(within(result()).queryByText("Translating…")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Stop/ })).toBeNull();

    // A model set up in the settings meanwhile translates the text without retyping it.
    act(() => backend.changeAi(null));
    expect(await within(result()).findByText("Hi (German)")).toBeTruthy();
    expect(within(result()).queryByRole("alert")).toBeNull();
  });

  it("says who translates and names languages in both tongues", () => {
    expect(languageLabel({ name: "German", native: "Deutsch", code: "de" })).toBe(
      "German (Deutsch)",
    );
    expect(languageLabel({ name: "English", native: "English", code: "en" })).toBe("English");
    const base = { languages: [], target: "German", model: "Qwen3.5 2B (Q4_K_M)" };
    expect(whoTranslates({ ...base, provider: null })).toBe(
      "Translated on this computer by Qwen3.5 2B (Q4_K_M)",
    );
    expect(whoTranslates({ ...base, provider: { name: "Cloud", leavesDevice: true } })).toBe(
      "Cloud translates, so the text is sent to it",
    );
  });
});
