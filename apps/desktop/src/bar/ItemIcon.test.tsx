import { fireEvent, render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Icon } from "../ipc/types";
import { ItemIcon } from "./ItemIcon";

const iconUrl = (icon: Icon, size: number) =>
  icon.type === "file" || icon.type === "image"
    ? `icon://localhost/${icon.type}/${encodeURIComponent(icon.path)}?size=${size}`
    : null;

describe("ItemIcon", () => {
  it("loads file icons and falls back to a glyph", () => {
    const { container } = render(
      <ItemIcon icon={{ type: "file", path: "/home/me/a b.pdf" }} kind="file" iconUrl={iconUrl} />,
    );
    const image = container.querySelector("img");
    expect(image?.getAttribute("src")).toBe(
      "icon://localhost/file/%2Fhome%2Fme%2Fa%20b.pdf?size=24",
    );
    fireEvent.error(image as HTMLImageElement);
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("svg")).not.toBeNull();
  });

  it("draws image icons and falls back to the kind's glyph", () => {
    const { container } = render(
      <ItemIcon icon={{ type: "image", path: "/s/icon.png" }} kind="command" iconUrl={iconUrl} />,
    );
    const image = container.querySelector("img");
    expect(image?.getAttribute("src")).toBe("icon://localhost/image/%2Fs%2Ficon.png?size=24");
    fireEvent.error(image as HTMLImageElement);
    expect(container.querySelector("svg")).not.toBeNull();
  });

  it("draws a glyph when there is no icon URL", () => {
    const { container } = render(
      <ItemIcon icon={{ type: "file", path: "/a" }} kind="folder" iconUrl={() => null} />,
    );
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("svg")).not.toBeNull();
  });
});
