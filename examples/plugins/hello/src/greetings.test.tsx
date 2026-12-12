import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import Greetings from "./greetings";

afterEach(cleanup);

test("lists greetings and filters them by region", async () => {
  const { view, host } = await render(Greetings);
  expect(view.findAll("list-item")).toHaveLength(7);
  await view.selectDropdown("asia");
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["こんにちは"]);
  // The region is remembered in the plugin's cache.
  expect(host.cache.get("state/region")).toBe('"asia"');
});

test("shows a greeting in a view of its own", async () => {
  const { view, host } = await render(Greetings);
  await view.action("Show Greeting", { item: "de" });
  expect(host.top?.tree).toMatchObject({
    type: "detail",
    props: { navigationTitle: "German" },
  });
  await host.top?.action("Copy to Clipboard");
  expect(host.clipboard).toBe("Hallo");
});
