import type { SettingsBackend } from "../settings/backend";
import type {
  LibrarySave,
  QuicklinkEntry,
  QuicklinkInput,
  SnippetEntry,
  SnippetInput,
} from "../settings/types";

const SNIPPET_HELP =
  'Placeholders: {clipboard}, {selection}, {date}, {time}, {cursor}, {argument name="…"}, {snippet name="…"}, {uuid}, {random}. Add modifiers with |, such as {clipboard | trim}.';
const LINK_HELP =
  'A URL, an app link or a file or folder path. Placeholders: {argument name="…"} asks for a value when it opens, {clipboard}, {selection}, {date}. In URLs their values are encoded; add | raw to insert a value as it is.';

const APPS = [
  { value: "firefox.desktop", name: "Firefox" },
  { value: "org.gnome.Nautilus.desktop", name: "Files" },
  { value: "code.desktop", name: "Visual Studio Code" },
];

function invalid(field: string | null, message: string): LibrarySave {
  return { kind: "invalid", field, message };
}

/** What is wrong with a template's braces, roughly as the real parser says it. */
function placeholderProblem(text: string): string | null {
  let depth = 0;
  for (const char of text) {
    if (char === "{") depth += 1;
    else if (char === "}") depth -= 1;
    if (depth < 0 || depth > 1) return "A placeholder's braces don't match";
  }
  return depth === 0 ? null : "A placeholder is not closed with }";
}

function slug(name: string, taken: (id: string) => boolean): string {
  const stem =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "item";
  let id = stem;
  for (let number = 2; taken(id); number += 1) id = `${stem}-${number}`;
  return id;
}

/** A TOML-ish rendering of entries, for the file view. */
function toSource(kind: string, entries: Record<string, string>[]): string {
  const lines = [`# Spellbar ${kind}. Edit this file by hand or from Spellbar.`, ""];
  for (const entry of entries) {
    lines.push(`[[${kind}]]`);
    for (const [key, value] of Object.entries(entry))
      if (value) lines.push(`${key} = ${JSON.stringify(value)}`);
    lines.push("");
  }
  return lines.join("\n");
}

/** The snippets and quicklinks of the settings preview and tests, in memory. */
export function createMockLibrary(
  wait: () => Promise<void>,
  changed: () => void,
): Pick<
  SettingsBackend,
  | "snippetsDocument"
  | "saveSnippet"
  | "deleteSnippet"
  | "saveSnippetsSource"
  | "quicklinksDocument"
  | "saveQuicklink"
  | "deleteQuicklink"
  | "saveQuicklinksSource"
> & { snippetCount(): number; quicklinkCount(): number } {
  const snippets: SnippetEntry[] = [
    {
      id: "signature",
      name: "Signature",
      keyword: ";sig",
      text: 'Best regards,\n{argument name="Name"}',
      problem: null,
    },
    {
      id: "address",
      name: "Home Address",
      keyword: ";addr",
      text: "12 Example Street\n10115 Berlin",
      problem: null,
    },
    { id: "shrug", name: "Shrug", keyword: ";shrug", text: "¯\\_(ツ)_/¯", problem: null },
    {
      id: "meeting-notes",
      name: "Meeting Notes",
      keyword: "",
      text: "# Meeting {date}\n\n## Attendees\n\n## Notes\n{cursor}",
      problem: null,
    },
  ];
  const quicklinks: QuicklinkEntry[] = [
    {
      id: "search-crates",
      name: "Search Crates",
      link: 'https://crates.io/search?q={argument name="Crate"}',
      openWith: "",
      icon: "📦",
    },
    {
      id: "github-issues",
      name: "GitHub Issues",
      link: "https://github.com/issues",
      openWith: "firefox.desktop",
      icon: "",
    },
    { id: "downloads", name: "Downloads", link: "~/Downloads", openWith: "", icon: "" },
  ];
  let snippetsSource: string | null = null;
  let quicklinksSource: string | null = null;
  const snippetsText = () =>
    snippetsSource ??
    toSource(
      "snippets",
      snippets.map(({ id, name, keyword, text }) => ({ id, name, keyword, text })),
    );
  const quicklinksText = () =>
    quicklinksSource ??
    toSource(
      "quicklinks",
      quicklinks.map(({ id, name, link, openWith, icon }) => ({
        id,
        name,
        link,
        "open-with": openWith,
        icon,
      })),
    );
  const done = () => {
    snippetsSource = null;
    quicklinksSource = null;
    queueMicrotask(changed);
  };

  const checkSnippet = (id: string | null, input: SnippetInput): LibrarySave | null => {
    if (!input.name.trim()) return invalid("name", "Give the snippet a name");
    if (!input.text) return invalid("text", "The snippet has no text");
    const keyword = input.keyword.trim();
    if (keyword) {
      if (/\s/.test(keyword)) return invalid("keyword", "A keyword can't contain spaces");
      const other = snippets.find((snippet) => snippet.id !== id && snippet.keyword === keyword);
      if (other) return invalid("keyword", `“${other.name}” already uses this keyword`);
    }
    const problem = placeholderProblem(input.text);
    return problem ? invalid("text", problem) : null;
  };
  const checkQuicklink = (input: QuicklinkInput): LibrarySave | null => {
    if (!input.name.trim()) return invalid("name", "Give the quicklink a name");
    if (!input.link.trim()) return invalid("link", "Enter a URL or a file or folder path");
    if (/[\r\n]/.test(input.link)) return invalid("link", "A link must fit on one line");
    const problem = placeholderProblem(input.link);
    if (problem) return invalid("link", problem);
    if ([...input.icon.trim()].length > 4) return invalid("icon", "Use a single emoji");
    return null;
  };
  const sourceProblem = (source: string): string | null => {
    const bad = source.split("\n").findIndex((line) => /^\s*\[\[?[^\]]*$/.test(line));
    return bad >= 0 ? `Line ${bad + 1}, column 1: the table header is not closed with ]` : null;
  };

  return {
    async snippetsDocument() {
      await wait();
      return {
        path: "/home/ada/.config/spellbar/snippets.toml",
        source: snippetsText(),
        snippets: structuredClone(snippets),
        problems: [],
        help: SNIPPET_HELP,
      };
    },
    async saveSnippet(id, input) {
      await wait();
      const refused = checkSnippet(id, input);
      if (refused) return refused;
      const fields = { name: input.name.trim(), keyword: input.keyword.trim(), text: input.text };
      if (id === null) {
        const newId = slug(fields.name, (taken) => snippets.some((s) => s.id === taken));
        snippets.push({ id: newId, ...fields, problem: null });
        done();
        return { kind: "saved", id: newId };
      }
      const index = snippets.findIndex((snippet) => snippet.id === id);
      if (index < 0) return invalid(null, `No snippet ${id}`);
      snippets[index] = { id, ...fields, problem: null };
      done();
      return { kind: "saved", id };
    },
    async deleteSnippet(id) {
      await wait();
      const index = snippets.findIndex((snippet) => snippet.id === id);
      if (index >= 0) snippets.splice(index, 1);
      done();
    },
    async saveSnippetsSource(source) {
      await wait();
      const problem = sourceProblem(source);
      if (problem) return invalid(null, problem);
      snippetsSource = source;
      queueMicrotask(changed);
      return { kind: "saved", id: "" };
    },
    async quicklinksDocument() {
      await wait();
      return {
        path: "/home/ada/.config/spellbar/quicklinks.toml",
        source: quicklinksText(),
        quicklinks: structuredClone(quicklinks),
        problems: [],
        help: LINK_HELP,
        apps: structuredClone(APPS),
      };
    },
    async saveQuicklink(id, input) {
      await wait();
      const refused = checkQuicklink(input);
      if (refused) return refused;
      const fields = {
        name: input.name.trim(),
        link: input.link.trim(),
        openWith: input.openWith,
        icon: input.icon.trim(),
      };
      if (id === null) {
        const newId = slug(fields.name, (taken) => quicklinks.some((q) => q.id === taken));
        quicklinks.push({ id: newId, ...fields });
        done();
        return { kind: "saved", id: newId };
      }
      const index = quicklinks.findIndex((quicklink) => quicklink.id === id);
      if (index < 0) return invalid(null, `No quicklink ${id}`);
      quicklinks[index] = { id, ...fields };
      done();
      return { kind: "saved", id };
    },
    async deleteQuicklink(id) {
      await wait();
      const index = quicklinks.findIndex((quicklink) => quicklink.id === id);
      if (index >= 0) quicklinks.splice(index, 1);
      done();
    },
    async saveQuicklinksSource(source) {
      await wait();
      const problem = sourceProblem(source);
      if (problem) return invalid(null, problem);
      quicklinksSource = source;
      queueMicrotask(changed);
      return { kind: "saved", id: "" };
    },
    snippetCount: () => snippets.length,
    quicklinkCount: () => quicklinks.length,
  };
}
