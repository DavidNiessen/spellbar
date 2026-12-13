import { describe, expect, it } from "vitest";
import { errorMessage, sentenceCase } from "./backend";

describe("error messages", () => {
  it("start with a capital letter", () => {
    expect(errorMessage({ message: "failed to launch xdg-open: not found" })).toBe(
      "Failed to launch xdg-open: not found",
    );
    expect(errorMessage("not supported: eject")).toBe("Not supported: eject");
    expect(sentenceCase("denied")).toBe("Denied");
  });

  it("leave names, paths and messages that are already capitalised alone", () => {
    expect(sentenceCase("xdg-open is missing")).toBe("xdg-open is missing");
    expect(sentenceCase("/home/me/notes: permission denied")).toBe(
      "/home/me/notes: permission denied",
    );
    expect(sentenceCase("iCloud is off")).toBe("iCloud is off");
    expect(sentenceCase("Could not open")).toBe("Could not open");
    expect(errorMessage(null)).toBe("Something went wrong");
  });
});
