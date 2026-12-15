import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";
import { nameFromFolder, resolveSpec, sdkWorkspace, writePlugin } from "./create";
import { tempFolder } from "./fixtures.test-utils";
import { checkProject } from "./lint";
import { pngSize } from "./png";
import { findProject } from "./project";
import { pluginId, slugify, TEMPLATES } from "./templates";

function files(root: string): string[] {
  const out: string[] = [];
  const walk = (folder: string): void => {
    for (const name of readdirSync(folder).sort()) {
      const path = join(folder, name);
      if (statSync(path).isDirectory()) walk(path);
      else out.push(relative(root, path));
    }
  };
  walk(root);
  return out;
}

async function scaffold(template: string) {
  const root = join(tempFolder(), "todo");
  const spec = await resolveSpec(
    {
      name: "Todo",
      author: "Acme",
      description: "To-dos in the bar.",
      template,
      sdk: "^1.0.0",
      cli: "^1.0.0",
      yes: true,
    },
    null,
  );
  writePlugin(root, spec);
  return root;
}

describe("create", () => {
  it("uses the SDK's own workspace when the plugin becomes a member of it", () => {
    const root = tempFolder();
    writeFileSync(
      join(root, "pnpm-workspace.yaml"),
      "packages:\n  - packages/*\n  - examples/plugins/*\n",
    );
    mkdirSync(join(root, "packages", "api"), { recursive: true });
    writeFileSync(join(root, "packages", "api", "package.json"), '{ "name": "@spellbar/api" }');
    expect(sdkWorkspace(join(root, "examples", "plugins", "todo"))).toBe(root);
    expect(sdkWorkspace(join(root, "elsewhere", "todo"))).toBeNull();
    expect(sdkWorkspace(join(tempFolder(), "todo"))).toBeNull();
  });

  it("names things from the answers", async () => {
    expect(slugify("Search To-dos! ")).toBe("search-to-dos");
    expect(slugify("Café Crème")).toBe("cafe-creme");
    expect(pluginId("Acme Inc.", "My Todo")).toBe("acmeinc.my-todo");
    expect(pluginId("42", "x")).toBe("x42.x");
    const spec = await resolveSpec({ yes: true }, null);
    expect(spec).toMatchObject({
      id: "me.my-plugin",
      template: "list",
      commandTitle: "Search Fruit",
    });
    expect(nameFromFolder("plugins/weather-radar")).toBe("Weather Radar");
    expect(nameFromFolder("café_crème")).toBe("Café Crème");
    expect(nameFromFolder("---")).toBe("My Plugin");
    // Acronyms keep their capitals.
    expect(nameFromFolder("zz-ai-tool")).toBe("Zz AI Tool");
    expect(nameFromFolder("github-api-ui")).toBe("Github API UI");
    expect(nameFromFolder(undefined)).toBe("My Plugin");
    const named = await resolveSpec({ yes: true, folder: "weather-radar" }, null);
    expect(named).toMatchObject({ id: "me.weather-radar", name: "Weather Radar" });
  });

  it("asks for what the flags leave out", async () => {
    const asked: string[] = [];
    const spec = await resolveSpec(
      { name: "Weather", yes: false },
      {
        ask: async (question, fallback) => {
          asked.push(question);
          return question.startsWith("Author") ? "Ada" : fallback;
        },
        choose: async (_question, choices) => choices[3] as (typeof choices)[number],
        close: () => {},
      },
    );
    expect(asked).toEqual([
      "What does it do?",
      "Author (your name or organisation):",
      "Title of its first command:",
    ]);
    expect(spec).toMatchObject({
      id: "ada.weather",
      template: "no-view",
      commandTitle: "Say Hello",
    });
  });

  it("refuses unknown templates and folders in use", async () => {
    await expect(resolveSpec({ template: "dashboard", yes: true }, null)).rejects.toThrow(
      /unknown template "dashboard"/,
    );
    const root = await scaffold("list");
    const spec = await resolveSpec({ yes: true }, null);
    expect(() => writePlugin(root, spec)).toThrow(/is not empty/);
  });

  it.each(TEMPLATES)("writes the %s template", async (template) => {
    const root = await scaffold(template);
    const written = files(root);
    const contents = Object.fromEntries(
      written
        .filter((path) => !path.endsWith(".png"))
        .map((path) => [path, readFileSync(join(root, path), "utf8")]),
    );
    expect(written).toMatchSnapshot("files");
    expect(contents).toMatchSnapshot("contents");
    expect(pngSize(readFileSync(join(root, "assets", "icon.png")))).toEqual({
      width: 512,
      height: 512,
    });
    // A new plugin passes every check of `lint` but Biome's.
    expect(checkProject(findProject(root))).toEqual([]);
  });
});
