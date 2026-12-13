// @ts-check
import { existsSync, readFileSync } from "node:fs";
import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import { apiReference, sections } from "./docs.config.mjs";
import { base, brand, github, site } from "./site.config.mjs";

/** The API reference's sidebar group, written by `scripts/prepare.mjs`. */
const apiSidebarFile = new URL("./.generated/api-sidebar.json", import.meta.url);
const apiSidebar = existsSync(apiSidebarFile)
  ? JSON.parse(readFileSync(apiSidebarFile, "utf8"))
  : { label: apiReference.label, items: [] };

export default defineConfig({
  site,
  base: base || "/",
  trailingSlash: "always",
  build: { format: "directory" },
  // Images are committed in the sizes the pages show; nothing needs resizing at build time.
  image: { service: { entrypoint: "astro/assets/services/noop" } },
  vite: {
    // The site reads the repository's catalogue, logo and design tokens.
    server: { fs: { allow: [".."] } },
  },
  integrations: [
    starlight({
      title: brand.name,
      description: `${brand.name} is a fast, local-first keyboard launcher for macOS, Windows and Linux.`,
      logo: { src: "../assets/brand/logo.svg", alt: "" },
      favicon: "/favicon.svg",
      social: [{ icon: "github", label: "GitHub", href: github.repo }],
      customCss: ["@spellbar/ui/tokens.css", "./src/styles/starlight.css"],
      components: {
        SocialIcons: "./src/components/starlight/SocialIcons.astro",
      },
      lastUpdated: false,
      pagination: true,
      tableOfContents: { minHeadingLevel: 2, maxHeadingLevel: 3 },
      sidebar: [
        ...sections.map((section) => ({
          label: section.label,
          items: section.pages.map((page) => ({ slug: page.slug })),
        })),
        apiSidebar,
      ],
    }),
  ],
});
