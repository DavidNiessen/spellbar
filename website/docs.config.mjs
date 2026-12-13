// The documentation's pages and sidebar.
//
// Pages are written as plain Markdown in the repository (`docs/guide/`, plus a few files that
// live next to what they describe), so they read well on GitHub too. `scripts/prepare.mjs`
// copies each one to the site under its `slug`, takes the title from its first heading,
// and turns links between them into site links; links to other files of the repository
// become links to GitHub. The API reference is generated from `@spellbar/api` with TypeDoc.

/**
 * @typedef {{ source: string, slug: string }} Page  A Markdown file (relative to the
 *   repository's root) and where the site shows it (relative to the site's root).
 * @typedef {{ label: string, pages: Page[] }} Section
 */

/** @type {Section[]} */
export const sections = [
  {
    label: "Start here",
    pages: [
      { source: "docs/guide/README.md", slug: "docs" },
      { source: "docs/guide/install.md", slug: "docs/guide/install" },
      { source: "docs/guide/the-bar.md", slug: "docs/guide/the-bar" },
      { source: "docs/guide/keyboard.md", slug: "docs/guide/keyboard" },
      { source: "docs/guide/accessibility.md", slug: "docs/guide/accessibility" },
    ],
  },
  {
    label: "Built-in commands",
    pages: [
      { source: "docs/guide/applications.md", slug: "docs/guide/applications" },
      { source: "docs/guide/files.md", slug: "docs/guide/files" },
      { source: "docs/guide/calculator.md", slug: "docs/guide/calculator" },
      { source: "docs/guide/clipboard.md", slug: "docs/guide/clipboard" },
      { source: "docs/guide/snippets.md", slug: "docs/guide/snippets" },
      { source: "docs/guide/quicklinks.md", slug: "docs/guide/quicklinks" },
      { source: "docs/guide/window-management.md", slug: "docs/guide/window-management" },
      { source: "docs/guide/emoji.md", slug: "docs/guide/emoji" },
      { source: "docs/guide/system.md", slug: "docs/guide/system" },
      { source: "docs/guide/utilities.md", slug: "docs/guide/utilities" },
      { source: "docs/guide/notes-and-focus.md", slug: "docs/guide/notes-and-focus" },
      { source: "docs/guide/web-and-people.md", slug: "docs/guide/web-and-people" },
      { source: "docs/guide/developer-tools.md", slug: "docs/guide/developer-tools" },
      { source: "docs/guide/ai.md", slug: "docs/guide/ai" },
      { source: "docs/guide/widgets.md", slug: "docs/guide/widgets" },
    ],
  },
  {
    label: "Make it yours",
    pages: [
      { source: "docs/guide/settings.md", slug: "docs/guide/settings" },
      { source: "docs/guide/themes.md", slug: "docs/guide/themes" },
      { source: "docs/guide/store.md", slug: "docs/guide/store" },
      { source: "docs/guide/privacy.md", slug: "docs/guide/privacy" },
      { source: "docs/guide/script-commands.md", slug: "docs/guide/script-commands" },
      { source: "docs/guide/workflows.md", slug: "docs/guide/workflows" },
      { source: "docs/guide/deep-links.md", slug: "docs/guide/deep-links" },
    ],
  },
  {
    label: "Build plugins",
    pages: [
      { source: "docs/guide/plugins/README.md", slug: "docs/plugins" },
      { source: "docs/guide/plugins/getting-started.md", slug: "docs/plugins/getting-started" },
      { source: "docs/guide/plugins/manifest.md", slug: "docs/plugins/manifest" },
      { source: "docs/guide/plugins/cli.md", slug: "docs/plugins/cli" },
      { source: "docs/guide/plugins/components.md", slug: "docs/plugins/components" },
      { source: "docs/guide/plugins/hooks.md", slug: "docs/plugins/hooks" },
      { source: "docs/guide/plugins/apis.md", slug: "docs/plugins/apis" },
      { source: "docs/guide/plugins/capabilities.md", slug: "docs/plugins/capabilities" },
      { source: "docs/guide/plugins/widgets.md", slug: "docs/plugins/widgets" },
      { source: "docs/guide/plugins/ai-tools.md", slug: "docs/plugins/ai-tools" },
      { source: "docs/guide/plugins/themes.md", slug: "docs/plugins/themes" },
    ],
  },
  {
    label: "Publish",
    pages: [
      { source: "docs/guide/plugins/marketplaces.md", slug: "docs/plugins/marketplaces" },
      { source: "extensions/CONTRIBUTING.md", slug: "docs/plugins/official-marketplace" },
    ],
  },
];

/** Where the generated API reference goes, and the label of its sidebar group. */
export const apiReference = { slug: "docs/api", label: "API reference" };

/** Every page, in sidebar order. */
export const pages = sections.flatMap((section) => section.pages);
