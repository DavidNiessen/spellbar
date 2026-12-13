// Turning a Markdown file of the repository into a page of the site: title and description
// from its text, and links rewritten for where the page is served.

import { posix } from "node:path";

/** Whether a link target leaves the site or stays on the page. */
const isExternal = (target) => /^(?:[a-z][a-z0-9+.-]*:|\/\/|#)/i.test(target);

/**
 * Calls `rewrite(target)` for each link and image target outside code, and replaces the
 * target with what it returns. Inline links (`[text](target "title")`, `![alt](target)`),
 * reference definitions (`[name]: target`) and HTML `href`/`src` attributes are rewritten;
 * fenced code blocks and inline code are left alone.
 *
 * @param {string} markdown
 * @param {(target: string) => string} rewrite
 */
export function rewriteLinks(markdown, rewrite) {
  const out = [];
  let fence = null;
  for (const line of markdown.split("\n")) {
    const opening = /^\s*(`{3,}|~{3,})/.exec(line);
    if (fence) {
      if (opening && opening[1][0] === fence[0] && opening[1].length >= fence.length) fence = null;
      out.push(line);
      continue;
    }
    if (opening) {
      fence = opening[1];
      out.push(line);
      continue;
    }
    out.push(rewriteLine(line, rewrite));
  }
  return out.join("\n");
}

function rewriteLine(line, rewrite) {
  const definition = /^(\s{0,3}\[[^\]]+\]:\s*)(<[^>]*>|\S+)(.*)$/.exec(line);
  if (definition) {
    const [, head, target, tail] = definition;
    const bare = target.startsWith("<") ? target.slice(1, -1) : target;
    return `${head}${rewrite(bare)}${tail}`;
  }
  // Split on inline code so `[a](b)` inside backticks stays as written.
  return line
    .split(/(`+[^`]*`+)/)
    .map((part, index) =>
      index % 2 === 1
        ? part
        : part
            .replace(/(\]\()(<[^>]*>|[^\s)]+)((?:\s+"[^"]*")?\))/g, (_, open, target, close) => {
              const bare = target.startsWith("<") ? target.slice(1, -1) : target;
              return `${open}${rewrite(bare)}${close}`;
            })
            .replace(/(\s(?:href|src)=")([^"]+)(")/g, (_, open, target, close) => {
              return `${open}${rewrite(target)}${close}`;
            }),
    )
    .join("");
}

/**
 * Resolves a relative link of the file at `source` (both relative to the repository's
 * root) to `{ path, hash }` in the repository, or `null` for links that leave it or stay on
 * the page.
 *
 * @param {string} source
 * @param {string} target
 */
export function resolveRepoLink(source, target) {
  if (isExternal(target)) return null;
  const [pathPart = "", ...hashParts] = target.split("#");
  const hash = hashParts.length > 0 ? `#${hashParts.join("#")}` : "";
  const decoded = decodeURI(pathPart);
  const path = decoded.startsWith("/")
    ? posix.normalize(decoded.slice(1))
    : posix.normalize(posix.join(posix.dirname(source), decoded));
  if (path.startsWith("..")) return null;
  return { path: path.replace(/\/$/, ""), hash };
}

/** Markdown inline syntax removed, for a plain-text description. */
export function plainText(markdown) {
  return markdown
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/[`*_]/g, "")
    .replace(/<[^>]+>/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Splits a page into its title (the first `# ` heading), a description (its first
 * paragraph, shortened to about 160 characters) and the body without the title.
 *
 * @param {string} markdown
 */
export function splitPage(markdown) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const titleIndex = lines.findIndex((line) => /^#\s+\S/.test(line));
  if (titleIndex === -1) throw new Error("the page has no `# Title` heading");
  const title = plainText(lines[titleIndex].replace(/^#\s+/, ""));
  const body = [...lines.slice(0, titleIndex), ...lines.slice(titleIndex + 1)]
    .join("\n")
    .replace(/^\s+/, "");
  const paragraph = [];
  for (const line of body.split("\n")) {
    if (paragraph.length === 0 && line.trim() === "") continue;
    if (line.trim() === "" || /^(#|```|\||>|- |\* |\d+\. |<)/.test(line.trim())) break;
    paragraph.push(line);
  }
  return { title, description: shorten(plainText(paragraph.join(" ")), 160), body };
}

/** Shortens text at a word boundary, ending with an ellipsis when cut. */
export function shorten(text, max) {
  if (text.length <= max) return text;
  const cut = text.slice(0, max - 1);
  return `${cut.slice(0, Math.max(cut.lastIndexOf(" "), max / 2)).replace(/[,;:.]$/, "")}…`;
}

/** YAML front matter for a Starlight page. Values are JSON strings, which YAML reads. */
export function frontMatter(values) {
  const lines = Object.entries(values)
    .filter(([, value]) => value !== undefined && value !== "")
    .map(([key, value]) =>
      typeof value === "object"
        ? `${key}:\n${Object.entries(value)
            .map(([inner, innerValue]) => `  ${inner}: ${JSON.stringify(innerValue)}`)
            .join("\n")}`
        : `${key}: ${JSON.stringify(value)}`,
    );
  return `---\n${lines.join("\n")}\n---\n\n`;
}

/** README sections that the store page already renders from the manifest. */
const GENERATED_SECTIONS =
  /^(commands|permissions|capabilities|development|installation|install|license|licence)$/i;

/**
 * Drops README sections that duplicate the generated parts of a store page and
 * demotes the remaining headings one level, so they nest under "About".
 */
export function withoutGeneratedSections(markdown) {
  /** @type {string[]} */
  const out = [];
  /** @type {string | undefined} */
  let fence;
  let skipping = false;
  for (const line of markdown.split("\n")) {
    const marker = /^\s*(```|~~~)/.exec(line)?.[1];
    if (marker && (!fence || fence === marker)) fence = fence ? undefined : marker;
    else if (!fence) {
      const heading = /^(#{2,5})\s+(.*?)\s*#*\s*$/.exec(line);
      if (heading?.[1] === "##") skipping = GENERATED_SECTIONS.test(heading[2] ?? "");
      if (heading && !skipping) {
        out.push(`#${line}`);
        continue;
      }
    }
    if (!skipping) out.push(line);
  }
  return out.join("\n");
}
