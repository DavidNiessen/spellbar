import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { intervalText } from "./ExtensionsPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="extensions" />);
  return { user, backend };
}

describe("extensions page", () => {
  it("lists plugins with their commands and what they may do", async () => {
    const { user, backend } = setup();
    const tree = await screen.findByRole("navigation", { name: "Extensions" });
    const entries = within(tree)
      .getAllByRole("button")
      .map((button) => button.textContent);
    expect(entries).toEqual(["Issues", "Search Issues", "Count Open Issues", "Issues Menu"]);
    const network = screen.getByRole("radiogroup", {
      name: "Connect to jsonplaceholder.typicode.com",
    });
    expect(within(network).getByRole("radio", { name: "Ask" }).getAttribute("aria-checked")).toBe(
      "true",
    );
    await user.click(within(network).getByRole("radio", { name: "Allow" }));
    await waitFor(async () => {
      const [issues] = await backend.extensionList();
      expect(issues?.capabilities[0]?.state).toBe("allow");
    });
  });

  it("saves preferences and shows what was not accepted", async () => {
    const { user, backend } = setup();
    const author = (await screen.findByRole("textbox", { name: "Author" })) as HTMLInputElement;
    expect(author.value).toBe("Ada");
    await user.clear(author);
    await user.type(author, "Grace");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved");
    const [issues] = await backend.extensionList();
    const field = issues?.preferences.fields.find(
      (candidate) => "id" in candidate && candidate.id === "author",
    );
    expect(field && "defaultValue" in field ? field.defaultValue : null).toBe("Grace");
  });

  it("shows a command's own preferences and how often it runs", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "Count Open Issues" }));
    expect(await screen.findByText("Runs in the background, every minute")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Search Issues" }));
    expect(await screen.findByRole("checkbox", { name: /Show closed issues/ })).toBeTruthy();
  });

  it("words intervals", () => {
    expect(intervalText(60)).toBe("every minute");
    expect(intervalText(900)).toBe("every 15 minutes");
    expect(intervalText(7200)).toBe("every 2 hours");
    expect(intervalText(86_400)).toBe("every day");
    expect(intervalText(90)).toBe("every 90 seconds");
  });
});
