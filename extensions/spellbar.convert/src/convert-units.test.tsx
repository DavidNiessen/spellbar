import { cleanup, render } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import ConversionHistory from "./conversion-history";
import Convert from "./convert";
import ConvertUnits, { readForm } from "./convert-units";

afterEach(cleanup);

test("checks the form", () => {
  expect(readForm({ value: "abc", from: "km", to: "kg" })).toEqual({
    ok: false,
    errors: { value: "Type a number, such as 12.5", to: "Choose a unit of length, like Kilometre" },
  });
  expect(readForm({ value: "1,500", from: "m", to: "ft" })).toEqual({
    ok: true,
    value: 1500,
    from: "m",
    to: "ft",
  });
});

test("the form offers every unit by quantity and opens the result", async () => {
  const { view, host } = await render(ConvertUnits);
  expect(
    view
      .findAll("dropdown-section")
      .slice(0, 3)
      .map((section) => section.props.title),
  ).toEqual(["Length", "Mass", "Temperature"]);
  await view.submit({ value: "abc", from: "km", to: "mi" });
  expect(view.rejection?.errors).toEqual({ value: "Type a number, such as 12.5" });
  await view.submit({ value: "10", from: "km", to: "mi" });
  const detail = host.top;
  expect(detail?.tree.props.markdown).toMatch(/^# 6\.21371 mi/);
  expect(detail?.tree.props.markdown).toContain("| **Mile** | **6.21371 mi** |");
  expect(detail?.find("metadata-label", { title: "Formula" })?.props.text).toBe(
    "1 km = 0.62137119 mi",
  );
  await detail?.action("Copy Statement");
  expect(host.clipboard).toBe("10 km = 6.21371 mi");
  await detail?.action("Paste Result");
  expect(host.pasted).toEqual(["6.21371"]);
  expect(JSON.parse(String(host.storage.get("history")))[0]).toMatchObject({
    value: 10,
    from: "km",
    to: "mi",
  });
});

test("converts a typed line, or explains what it needs", async () => {
  const { view } = await render(Convert, { arguments: { expression: "100 C to F" } });
  expect(view.tree.props.markdown).toMatch(/^# 212 °F/);
  expect(view.find("metadata-label", { title: "Formula" })?.props.text).toBe("°F = °C × 9/5 + 32");
  cleanup();
  const failed = await render(Convert, { arguments: { expression: "lots of km" } });
  expect(failed.view.tree.props.markdown).toContain("Type a number and a unit");
  expect(failed.view.tree.props.markdown).toContain("`5 km to mi`");
});

test("without a target unit, shows another unit of the same quantity", async () => {
  const { view } = await render(Convert, { arguments: { expression: "2 kg" } });
  expect(view.tree.props.navigationTitle).toBe("2 kg = 4.40925 lb");
});

test("lists earlier conversions and clears them", async () => {
  const history = JSON.stringify([
    { value: 5, from: "km", to: "mi", at: Date.parse("2026-12-01T10:00:00Z") },
    { value: 1, from: "gone", to: "mi", at: 0 },
  ]);
  const { view, host } = await render(ConversionHistory, { storage: { history } });
  expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["5 km = 3.10686 mi"]);
  await view.action("Show Conversion");
  expect(host.top?.tree.props.navigationTitle).toBe("5 km = 3.10686 mi");
  host.top?.close();
  await view.action("Clear History");
  expect(view.findAll("list-item")).toHaveLength(0);
  expect(host.storage.has("history")).toBe(false);
});
