// Accessibility checks of every window with its in-memory backend (SET-9): axe-core over what
// each window renders once its data has loaded. Color contrast and target sizes need layout,
// which jsdom lacks; `scripts/a11y-audit.mjs` checks those in a real browser.

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { forwardRef, useImperativeHandle, useRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AlertApp } from "./alert/AlertApp";
import { BarApp } from "./bar/BarApp";
import { ChatApp } from "./chat/ChatApp";
import { FocusBarApp } from "./focus/FocusBarApp";
import { HudApp } from "./hud/HudApp";
import { createMockBackend } from "./ipc/mock";
import { createMockChatBackend, SAMPLE_CHATS } from "./ipc/mockChat";
import { createMockFocusBackend, mockFocusState } from "./ipc/mockFocus";
import { createMockNotesBackend, SAMPLE_NOTES } from "./ipc/mockNotes";
import { createMockOnboardingBackend } from "./ipc/mockOnboarding";
import { createMockSettingsBackend } from "./ipc/mockSettings";
import { createMockTranslatorBackend } from "./ipc/mockTranslator";
import type { NoteEditorHandle, NoteEditorProps } from "./notes/NoteEditor";
import { NotesApp } from "./notes/NotesApp";
import { OnboardingApp } from "./onboarding/OnboardingApp";
import { PickerApp } from "./picker/PickerApp";
import { PAGES } from "./settings/catalog";
import { SettingsApp } from "./settings/SettingsApp";
import { axeViolations } from "./test/axe";
import { TranslatorApp } from "./translator/TranslatorApp";
import { DesktopWidgetApp } from "./widgets/DesktopWidgetApp";
import { DockApp } from "./widgets/DockApp";

// CodeMirror measures layout that jsdom does not have; a labelled text area stands in for it.
vi.mock("./notes/NoteEditor", () => ({
  NoteEditor: forwardRef<NoteEditorHandle, NoteEditorProps>(function FakeEditor(
    { initialText },
    ref,
  ) {
    const [value, setValue] = useState(initialText);
    const area = useRef<HTMLTextAreaElement>(null);
    useImperativeHandle(ref, () => ({
      load: setValue,
      setText: setValue,
      focus: () => area.current?.focus(),
      toggleTask: () => {},
    }));
    return <textarea ref={area} aria-label="Note text" value={value} readOnly />;
  }),
}));

afterEach(() => {
  cleanup();
  localStorage.clear();
});

/** Lets the mock backends answer (they resolve after a few timers). */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 80)));

async function expectNoViolations() {
  await settle();
  expect(await axeViolations()).toEqual([]);
}

describe("accessibility (axe-core)", () => {
  it("the bar, empty and with results", async () => {
    const backend = createMockBackend();
    render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
    await screen.findAllByRole("option");
    await expectNoViolations();
  });

  it("the HUD, alerts and the color picker", async () => {
    const backend = createMockBackend();
    backend.alert("Tea", "5 min is up.", "Restart");
    render(
      <>
        <HudApp backend={backend} />
        <AlertApp backend={backend} />
        <PickerApp backend={backend} />
      </>,
    );
    act(() => backend.hud("Copied to Clipboard"));
    await screen.findByRole("alert");
    await expectNoViolations();
  });

  it("the dock and a desktop widget", async () => {
    const backend = createMockBackend({
      widgetLayout: {
        desktop: [
          {
            placement: { instance: "w4", widget: "builtin:calendar", size: "medium" },
            level: "desktop",
            locked: false,
          },
        ],
        dock: { items: [{ instance: "w5", widget: "builtin:timers", size: "small" }] },
      },
    });
    const dock = render(<DockApp backend={backend} />);
    await screen.findByRole("main", { name: "Widget dock" });
    await expectNoViolations();
    dock.unmount();
    render(<DesktopWidgetApp backend={backend} instance="w4" />);
    await screen.findByRole("main", { name: "Up Next widget" });
    await expectNoViolations();
  });

  it("the focus bar", async () => {
    const now = () => 1_800_000_000_000;
    const backend = createMockFocusBackend({ now, state: mockFocusState(now(), 25) });
    render(<FocusBarApp backend={backend} now={now} />);
    await screen.findByRole("main", { name: "Focus session" });
    await expectNoViolations();
  });

  it("onboarding", async () => {
    render(<OnboardingApp backend={createMockOnboardingBackend()} platform="linux" />);
    await screen.findByRole("heading", { level: 1 });
    await expectNoViolations();
  });

  it("the chat, translator and note windows", async () => {
    const chat = render(
      <ChatApp backend={createMockChatBackend({ chats: SAMPLE_CHATS })} platform="linux" />,
    );
    await screen.findByRole("navigation", { name: "Conversations" });
    await expectNoViolations();
    chat.unmount();

    const translator = render(
      <TranslatorApp
        backend={createMockTranslatorBackend({
          open: { text: "Good morning", from: "selection", target: null },
        })}
        platform="linux"
      />,
    );
    await screen.findByRole("main");
    await expectNoViolations();
    translator.unmount();

    render(<NotesApp backend={createMockNotesBackend({ notes: SAMPLE_NOTES })} platform="linux" />);
    await screen.findByRole("listbox", { name: "Notes" });
    await expectNoViolations();
  });

  it.each(PAGES.map((page) => page.id))("settings page %s", async (page) => {
    render(
      <SettingsApp backend={createMockSettingsBackend()} platform="linux" initialPage={page} />,
    );
    await waitFor(() => expect(screen.queryByText("Loading…")).toBeNull());
    await expectNoViolations();
  });
});
