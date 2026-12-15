import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import IssuesMenu from "./issues-menu";

afterEach(cleanup);

test("lists the open issues in the tray and copies one's title", async () => {
  const { view, host } = await render(IssuesMenu);
  await view.settle();
  expect(view.tree.props.title).toBe("3 open");
  expect(view.actionTitles()).toEqual([
    "#1 Search ignores accents",
    "#2 Dark theme for the settings window",
    "#4 Document the plugin API",
    "Refresh",
  ]);
  await view.action("#2 Dark theme for the settings window");
  expect(host.clipboard).toBe("Dark theme for the settings window");
});
