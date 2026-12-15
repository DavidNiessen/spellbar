import { afterEach, describe, expect, it } from "vitest";
import { displayPath, homeDir, setHomeDirForTests } from "./paths";

describe("displayPath", () => {
  afterEach(() => setHomeDirForTests(undefined));

  it("shows paths in the home folder with ~", () => {
    expect(displayPath("/home/ada/Documents/plan.md", "/home/ada")).toBe("~/Documents/plan.md");
    expect(displayPath("/home/ada", "/home/ada")).toBe("~");
    expect(displayPath("/home/ada/", "/home/ada/")).toBe("~/");
    expect(displayPath("/home/ada/notes", "/home/ada/")).toBe("~/notes");
  });

  it("leaves other paths and look-alike folders alone", () => {
    expect(displayPath("/home/adam/notes", "/home/ada")).toBe("/home/adam/notes");
    expect(displayPath("/etc/hosts", "/home/ada")).toBe("/etc/hosts");
    expect(displayPath("relative/path", "/home/ada")).toBe("relative/path");
    expect(displayPath("", "/home/ada")).toBe("");
    expect(displayPath("/home/ada/x", null)).toBe("/home/ada/x");
    expect(displayPath("/anything", "/")).toBe("/anything");
  });

  it("compares Windows paths without case and with either slash", () => {
    expect(displayPath("C:\\Users\\Ada\\Documents", "C:\\Users\\Ada")).toBe("~\\Documents");
    expect(displayPath("c:\\users\\ada\\Notes", "C:\\Users\\Ada")).toBe("~\\Notes");
    expect(displayPath("C:/Users/Ada/Notes", "C:\\Users\\Ada")).toBe("~/Notes");
    expect(displayPath("C:\\Users\\Adam", "C:\\Users\\Ada")).toBe("C:\\Users\\Adam");
  });

  it("uses the home folder set for the window", () => {
    setHomeDirForTests("/home/ada");
    expect(homeDir()).toBe("/home/ada");
    expect(displayPath("/home/ada/Music")).toBe("~/Music");
  });
});
