import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  frontMatter,
  plainText,
  resolveRepoLink,
  rewriteLinks,
  shorten,
  splitPage,
  withoutGeneratedSections,
} from "./markdown.mjs";

describe("rewriteLinks", () => {
  const upper = (target) => target.toUpperCase();

  it("rewrites inline links, images, reference definitions and attributes", () => {
    const input = [
      "See [the guide](guide.md) and ![logo](logo.svg).",
      "",
      "[ref]: other.md",
      '<img src="shot.png" alt="">',
    ].join("\n");
    const output = rewriteLinks(input, upper);
    assert.match(output, /\[the guide\]\(GUIDE\.MD\)/);
    assert.match(output, /!\[logo\]\(LOGO\.SVG\)/);
    assert.match(output, /\[ref\]: OTHER\.MD/);
    assert.match(output, /src="SHOT\.PNG"/);
  });

  it("leaves code alone", () => {
    const input = "```md\n[a](a.md)\n```\n\nAnd `[b](b.md)` inline.";
    assert.equal(rewriteLinks(input, upper), input);
  });
});

describe("resolveRepoLink", () => {
  it("resolves relative paths and keeps the fragment", () => {
    assert.deepEqual(resolveRepoLink("docs/guide/README.md", "plugins/cli.md#build"), {
      path: "docs/guide/plugins/cli.md",
      hash: "#build",
    });
  });

  it("resolves root-relative paths and strips a trailing slash", () => {
    assert.deepEqual(resolveRepoLink("docs/guide/a.md", "/extensions/"), {
      path: "extensions",
      hash: "",
    });
  });

  it("ignores external links and paths outside the repository", () => {
    assert.equal(resolveRepoLink("docs/a.md", "https://example.com"), null);
    assert.equal(resolveRepoLink("docs/a.md", "../../outside.md"), null);
  });
});

describe("splitPage", () => {
  it("takes the title and a plain description, and drops the heading", () => {
    const page = splitPage(
      "# Clipboard history\n\nEverything you **copy**, [kept](x.md).\n\n## More\n",
    );
    assert.equal(page.title, "Clipboard history");
    assert.equal(page.description, "Everything you copy, kept.");
    assert.doesNotMatch(page.body, /^# /m);
    assert.match(page.body, /## More/);
  });
});

describe("text helpers", () => {
  it("plainText removes inline syntax", () => {
    assert.equal(plainText("Press `Tab` or [open](a.md) ![x](y.png)").trim(), "Press Tab or open");
  });

  it("shorten keeps short text and cuts long text on a word", () => {
    assert.equal(shorten("short", 10), "short");
    const cut = shorten("one two three four five six", 12);
    assert.ok(cut.length <= 12);
    assert.match(cut, /…$/);
  });

  it("frontMatter quotes values as JSON", () => {
    assert.equal(
      frontMatter({ title: 'A "b"', editUrl: false }),
      '---\ntitle: "A \\"b\\""\neditUrl: false\n---\n\n',
    );
  });
});

describe("withoutGeneratedSections", () => {
  it("drops duplicated sections and demotes the rest", () => {
    const input = [
      "Intro.",
      "",
      "## Commands",
      "| a | b |",
      "## Setup",
      "Token.",
      "### Scopes",
      "## Permissions",
      "network",
      "## Credits",
    ].join("\n");
    assert.equal(
      withoutGeneratedSections(input),
      "Intro.\n\n### Setup\nToken.\n#### Scopes\n### Credits",
    );
  });

  it("ignores headings inside code fences", () => {
    const input = "## Usage\n```sh\n## Commands\nrun\n```";
    assert.equal(withoutGeneratedSections(input), "### Usage\n```sh\n## Commands\nrun\n```");
  });
});
