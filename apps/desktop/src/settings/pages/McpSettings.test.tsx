import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { formatPairs, parsePairs } from "./McpSettings";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="ai" />);
  return { user, backend };
}

describe("MCP settings", () => {
  it("lists servers with where they stand and adds one", async () => {
    const { user, backend } = setup();
    const section = await screen.findByRole("region", { name: "MCP Servers" });
    expect(within(section).getByText("Connected · 2 tools")).toBeTruthy();
    expect(within(section).getByText("Tools: search_notes, create_note")).toBeTruthy();
    expect(within(section).getByText("The server refused the request (401)")).toBeTruthy();
    const save = vi.spyOn(backend, "saveMcpServer");
    await user.click(within(section).getByRole("button", { name: "Add Server" }));
    await user.type(within(section).getByLabelText("Name"), "files");
    await user.type(within(section).getByLabelText("Command"), "mcp-files");
    await user.type(within(section).getByLabelText("Arguments, one per line"), "--root{Enter}/tmp");
    await user.type(
      within(section).getByLabelText("Environment, one NAME=value per line"),
      "TOKEN=abc",
    );
    await user.click(within(section).getByRole("button", { name: "Add Server" }));
    expect(save).toHaveBeenCalledWith(null, {
      name: "files",
      enabled: true,
      transport: {
        kind: "stdio",
        command: "mcp-files",
        args: ["--root", "/tmp"],
        env: { TOKEN: "abc" },
      },
    });
    expect(await within(section).findByText("mcp-files --root /tmp")).toBeTruthy();
  });

  it("turns on Spellbar's server and approves a client", async () => {
    const { user, backend } = setup();
    const section = await screen.findByRole("region", { name: "Spellbar as an MCP Server" });
    await user.click(within(section).getByRole("switch", { name: "Run MCP Server" }));
    expect(await within(section).findByText("http://127.0.0.1:47731/mcp")).toBeTruthy();
    await user.click(within(section).getByRole("checkbox", { name: "Start Timer" }));
    await waitFor(async () =>
      expect((await backend.mcpState()).local.exposed).toContain("spellbar:start-timer"),
    );
    expect(within(section).getByText("Waiting for your approval")).toBeTruthy();
    await user.click(within(section).getByRole("button", { name: "Approve" }));
    expect(await within(section).findByText("Approved")).toBeTruthy();
  });
});

describe("MCP helpers", () => {
  it("reads and writes name-value lines", () => {
    expect(parsePairs("A=1\n\nB = two=2\n=x", "=")).toEqual({ A: "1", B: "two=2" });
    expect(parsePairs("Authorization: Bearer x", ":")).toEqual({ Authorization: "Bearer x" });
    expect(formatPairs({ Authorization: "Bearer x" }, ":")).toBe("Authorization: Bearer x");
  });
});
