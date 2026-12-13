import { defineCollection } from "astro:content";
import { docsLoader } from "@astrojs/starlight/loaders";
import { docsSchema } from "@astrojs/starlight/schema";

// The pages are written to src/content/docs/ by scripts/prepare.mjs from the repository's
// Markdown and the generated API reference.
export const collections = {
  docs: defineCollection({ loader: docsLoader(), schema: docsSchema() }),
};
