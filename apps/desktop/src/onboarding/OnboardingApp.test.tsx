import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { PRODUCT_NAME } from "../brand";
import { createMockOnboardingBackend, type MockOnboardingOptions } from "../ipc/mockOnboarding";
import { OnboardingApp } from "./OnboardingApp";
import { PERMISSION_POLL_MS } from "./steps/PermissionsStep";

afterEach(cleanup);

function setup(options: MockOnboardingOptions = {}) {
  const backend = createMockOnboardingBackend(options);
  const user = userEvent.setup();
  render(<OnboardingApp backend={backend} platform="linux" />);
  return { backend, user };
}

const heading = (name: RegExp | string) => screen.findByRole("heading", { level: 1, name });
const button = (name: RegExp | string) => screen.getByRole("button", { name });
const currentStep = () =>
  document.querySelector("[aria-current='step']")?.textContent?.trim() ?? "";

async function continueTo(user: ReturnType<typeof userEvent.setup>, title: RegExp) {
  await user.click(button(/^(Get Started|Continue|Skip for Now)$/));
  return heading(title);
}

describe("onboarding", () => {
  it("welcomes with the product name and walks through every step and back", async () => {
    const { user } = setup({ session: "macos" });
    expect(await heading(`Welcome to ${PRODUCT_NAME}`)).toBeTruthy();
    expect(currentStep()).toBe("Welcome");
    await waitFor(() => expect(screen.getByText("Step 1 of 7")).toBeTruthy());
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();

    await continueTo(user, /Pick Your Hotkey/);
    expect(currentStep()).toBe("Hotkey");
    await continueTo(user, /Allow Access/);
    await continueTo(user, /Search Your Files/);
    await continueTo(user, /Clipboard History/);
    await continueTo(user, /On-Device AI/);

    await user.click(button("Back"));
    expect(await heading(/Clipboard History/)).toBeTruthy();
    expect(currentStep()).toBe("Clipboard");

    await continueTo(user, /On-Device AI/);
    await continueTo(user, /You're All Set/);
    expect(screen.queryByRole("button", { name: "Skip Setup" })).toBeNull();
    // The tip for the actions shows once, and Done can still go back.
    expect(screen.getAllByText("See Every Action")).toHaveLength(1);
    await user.click(button("Back"));
    expect(await heading(/On-Device AI/)).toBeTruthy();
  });

  it("moves focus to each step's title", async () => {
    const { user } = setup({ session: "windows" });
    await heading(/Welcome/);
    await continueTo(user, /Pick Your Hotkey/);
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Pick Your Hotkey"));
  });

  it("leaves the permissions step out where nothing needs granting", async () => {
    const { user } = setup({ session: "windows" });
    await heading(/Welcome/);
    await waitFor(() => expect(screen.getByText("Step 1 of 6")).toBeTruthy());
    await continueTo(user, /Pick Your Hotkey/);
    await continueTo(user, /Search Your Files/);
  });

  it("skips to the end without changing any setting, then opens the bar", async () => {
    const { backend, user } = setup({ session: "macos" });
    await heading(/Welcome/);
    await continueTo(user, /Pick Your Hotkey/);
    const before = structuredClone(backend.current());
    await user.click(button("Skip Setup"));
    expect(await heading(/You're All Set/)).toBeTruthy();
    expect(backend.current()).toEqual(before);
    // Leaving the hotkey step stops listening for the hotkey.
    expect(backend.inspect().listening).toBe(false);

    await user.click(button(`Open ${PRODUCT_NAME}`));
    expect(backend.inspect().finishedWith).toBe("openBar");
  });

  it("continues with Enter outside a control", async () => {
    const { user } = setup({ session: "x11" });
    const title = await heading(/Welcome/);
    title.focus();
    await user.keyboard("{Enter}");
    expect(await heading(/Pick Your Hotkey/)).toBeTruthy();
  });
});

describe("the hotkey step", () => {
  async function openHotkeyStep(options: MockOnboardingOptions = {}) {
    const context = setup({ session: "x11", ...options });
    await heading(/Welcome/);
    await continueTo(context.user, /Pick Your Hotkey/);
    return context;
  }

  it("detects a press of the hotkey while it is open", async () => {
    const { backend } = await openHotkeyStep();
    await waitFor(() => expect(backend.inspect().listening).toBe(true));
    expect(screen.getByText(/Try it now/)).toBeTruthy();
    act(() => backend.pressHotkey());
    expect(await screen.findByText(/It works/)).toBeTruthy();
  });

  it("records a new hotkey and asks to try that one", async () => {
    const { backend } = await openHotkeyStep();
    act(() => backend.pressHotkey());
    await screen.findByText(/It works/);
    const recorder = screen.getByRole("textbox", { name: `${PRODUCT_NAME} Hotkey` });
    fireEvent.keyDown(recorder, { key: "k", code: "KeyK", ctrlKey: true, altKey: true });
    await waitFor(() => expect(backend.current().bar.hotkey).toBe("Ctrl+Alt+K"));
    expect(await screen.findByText(/Try it now/)).toBeTruthy();
  });

  it("offers suggestions, and disables one another application holds", async () => {
    const { backend, user } = await openHotkeyStep({
      takenHotkeys: { "Ctrl+Alt+Space": "Ctrl+Alt+Space is taken by another application" },
    });
    const taken = await screen.findByRole("button", {
      name: "Ctrl+Alt+Space: Ctrl+Alt+Space is taken by another application",
    });
    expect((taken as HTMLButtonElement).disabled).toBe(true);
    const current = button("Alt+Space");
    expect(current.getAttribute("aria-pressed")).toBe("true");
    await user.click(button("Shift+Super+Space"));
    await waitFor(() => expect(backend.current().bar.hotkey).toBe("Shift+Super+Space"));
  });

  it("shows why a hotkey is refused", async () => {
    await openHotkeyStep();
    const recorder = screen.getByRole("textbox", { name: `${PRODUCT_NAME} Hotkey` });
    fireEvent.keyDown(recorder, { key: "k", code: "KeyK", shiftKey: true });
    expect((await screen.findByRole("alert")).textContent).toMatch(/Add Ctrl, Alt or Super/);
  });
});

describe("the permissions step", () => {
  async function openPermissions(options: MockOnboardingOptions = {}) {
    const context = setup({ session: "macos", ...options });
    await heading(/Welcome/);
    await continueTo(context.user, /Pick Your Hotkey/);
    await continueTo(context.user, /Allow Access/);
    return context;
  }

  it("can be skipped until the needed permissions are granted, and follows grants live", async () => {
    const { backend, user } = await openPermissions();
    expect(button("Skip for Now")).toBeTruthy();
    expect(screen.getAllByText("Optional")).toHaveLength(3);
    expect(screen.getAllByRole("button", { name: "Allow Access" })).toHaveLength(2);

    const open = screen.getAllByRole("button", { name: "Open System Settings" });
    expect(open).toHaveLength(3);
    await user.click(open[0] as HTMLElement);
    expect(backend.inspect().requested).toEqual(["accessibility"]);

    backend.grant("accessibility");
    backend.grant("inputMonitoring");
    await waitFor(() => expect(screen.getAllByText("Allowed")).toHaveLength(2), {
      timeout: PERMISSION_POLL_MS * 2,
    });
    // Full Disk Access, Contacts and Calendars are optional, so the step can be left as done.
    expect(button("Continue")).toBeTruthy();
  });

  it("explains Wayland's limits instead", async () => {
    const context = setup({ session: "wayland" });
    await heading(/Welcome/);
    await continueTo(context.user, /Pick Your Hotkey/);
    expect(screen.getAllByText("spellbar toggle").length).toBeGreaterThan(0);
    await continueTo(context.user, /Wayland/);
    expect(screen.queryByRole("button", { name: "Open System Settings" })).toBeNull();
    expect(button("Continue")).toBeTruthy();
  });
});

describe("the setting steps", () => {
  it("save file roots, clipboard history and the model choice as they change", async () => {
    const { backend, user } = setup({ session: "x11" });
    await heading(/Welcome/);
    await continueTo(user, /Pick Your Hotkey/);
    await continueTo(user, /Search Your Files/);
    await screen.findByText("/home/ada");
    await user.click(button("Add Folder…"));
    await waitFor(() =>
      expect(backend.current().files.roots).toEqual(["/home/ada", "/home/ada/Projects"]),
    );
    await user.click(button("Stop indexing /home/ada"));
    await waitFor(() => expect(backend.current().files.roots).toEqual(["/home/ada/Projects"]));

    await continueTo(user, /Clipboard History/);
    expect(screen.getByText(/never recorded/)).toBeTruthy();
    await user.click(screen.getByRole("switch", { name: "Keep Clipboard History" }));
    await waitFor(() => expect(backend.current().clipboard.history).toBe(false));

    await continueTo(user, /On-Device AI/);
    const model = screen.getByRole("switch", { name: "Download the Model Now" });
    expect(model.getAttribute("aria-checked")).toBe("false");
    expect(
      await screen.findByText(/downloads the Chat \(Small\) model \(1\.3 GB\), which suits/),
    ).toBeTruthy();
    await user.click(model);
    await waitFor(() => expect(backend.current().ai.downloadModel).toBe(true));
    expect(await screen.findByText("Chat (Small): Installed · in use")).toBeTruthy();
  });

  it("says why the model could not be downloaded", async () => {
    const { user } = setup({
      session: "x11",
      ai: { downloadError: "The model is not published yet (the release has no such file)" },
    });
    await heading(/Welcome/);
    for (const title of [/Pick Your Hotkey/, /Search Your Files/, /Clipboard History/]) {
      await continueTo(user, title);
    }
    await continueTo(user, /On-Device AI/);
    await user.click(screen.getByRole("switch", { name: "Download the Model Now" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Could not download the Chat (Small) model: The model is not published yet (the release has no such file). You can try again in Settings › AI.",
    );
  });
});
