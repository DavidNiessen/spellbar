import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { manifest, plugin } from "./fixtures.test-utils";
import { checkManifest, rangeIncludes, readManifest, valuePath } from "./manifest";

const examples = join(import.meta.dirname, "..", "..", "..", "examples", "plugins");

const problemsOf = (value: object, files: Record<string, string> = {}) => {
  const root = plugin({ "spellbar.json": value, ...files });
  return readManifest(root).problems.map((problem) => `${problem.path}: ${problem.message}`);
};

describe("manifest", () => {
  it("accepts the example plugins", () => {
    for (const name of ["hello", "issues"]) {
      const root = join(examples, name);
      expect(readManifest(root).problems).toEqual([]);
    }
  });

  it("reports schema errors with the path of the value, in the app's words", () => {
    expect(
      problemsOf(
        manifest({
          commands: [{ name: "todos", title: "Show", mode: "viw" }],
          colour: "red",
        }),
      ),
    ).toEqual([
      '(manifest): unknown field "colour"',
      'commands[0].mode: unknown variant "viw", expected one of "view", "no-view", "background", "tray"',
    ]);
    const { author: _, ...withoutAuthor } = manifest();
    expect(problemsOf(withoutAuthor)).toEqual(['(manifest): missing field "author"']);
    expect(problemsOf(manifest({ id: "Acme Todo" }))).toEqual([
      'id: "Acme Todo" has the wrong form',
    ]);
  });

  it("checks the rules the schema cannot express", () => {
    expect(
      problemsOf(
        manifest({
          engine: "^2.0.0",
          icon: "assets/icon.png",
          preferences: [{ name: "token", type: "password", title: "Token" }],
          commands: [
            { name: "todos", title: "Show", mode: "view", interval: "5m" },
            { name: "todos", title: "Again", mode: "background", interval: "30s" },
            {
              name: "sync",
              title: "Sync",
              mode: "tray",
              arguments: [{ name: "query", type: "text" }],
              preferences: [{ name: "token", type: "text", title: "Token" }],
            },
          ],
        }),
      ),
    ).toEqual([
      'engine: "^2.0.0" does not include the plugin API 1.0.0',
      'icon: "assets/icon.png" does not exist',
      'commands[1].name: another command is already named "todos"',
      "commands[0].interval: view commands have no interval",
      'commands[1].interval: interval "30s" is shorter than one minute',
      "commands[2].arguments: tray commands take no arguments",
      'commands[2].preferences[0].name: "token" is already a preference of the plugin',
    ]);
  });

  it("checks that tools are declared with the capabilities they use", () => {
    const tool = (capabilities: string[]) => ({
      name: "count",
      title: "Count",
      description: "Counts.",
      capabilities,
    });
    expect(problemsOf(manifest({ tools: [tool([])] }))).toEqual([
      'capabilities: tools need the "ai.tools" capability',
    ]);
    expect(
      problemsOf(
        manifest({ capabilities: { "ai.tools": true }, tools: [tool(["network"]), tool([])] }),
      ),
    ).toEqual([
      'tools[1].name: another tool is already named "count"',
      'tools[0].capabilities[0]: "network" is not a capability the plugin declares',
    ]);
  });

  it("reports text that is not JSON", () => {
    const { manifest: parsed, problems } = checkManifest("{ id: ", "/plugin");
    expect(parsed).toBeNull();
    expect(problems[0]?.message).toMatch(/^not valid JSON/);
  });

  it("uses the schema the repository publishes", () => {
    const schema = JSON.parse(
      readFileSync(join(examples, "..", "..", "schemas", "plugin-manifest.v1.json"), "utf8"),
    );
    expect(schema.$id).toMatch(/plugin-manifest\.v1\.json$/);
  });
});

describe("helpers", () => {
  it("turns JSON pointers into value paths", () => {
    expect(valuePath("/commands/1/arguments/0/name")).toBe("commands[1].arguments[0].name");
    expect(valuePath("")).toBe("");
  });

  it("matches semver ranges", () => {
    expect(rangeIncludes("^1.0.0", "1.0.0")).toBe(true);
    expect(rangeIncludes("^1.2.0", "1.0.0")).toBe(false);
    expect(rangeIncludes(">=0.9 <2", "1.0.0")).toBe(true);
    expect(rangeIncludes("~1.0.1", "1.0.0")).toBe(false);
    expect(rangeIncludes("1.x || ^2.0.0", "1.0.0")).toBe(true);
    expect(rangeIncludes("*", "1.0.0")).toBe(true);
    expect(rangeIncludes("^0.9.0", "1.0.0")).toBe(false);
  });
});
