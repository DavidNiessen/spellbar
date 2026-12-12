/**
 * The product's names as this tool uses them. `pnpm rename-brand` rewrites them with the
 * rest of the repository, so they are written out here rather than derived.
 */

/** The product's display name. */
export const PRODUCT = "Glinto";
/** The manifest file at a plugin's root. */
export const MANIFEST_FILE = "glinto.json";
/** The extension of plugin packages (zip files). */
export const PACKAGE_EXTENSION = ".glinto";
/** The SDK every plugin imports. */
export const SDK_PACKAGE = "@glinto/api";
/** This tool's npm package. */
export const CLI_PACKAGE = "@glinto/cli";
/** This tool's command. */
export const CLI_COMMAND = "glinto-plugin";
/** Where editors find the manifest's JSON Schema. */
export const SCHEMA_URL =
  "https://davidniessen.github.io/project-spotlight/schemas/plugin-manifest.v1.json";
/** The plugin API version the app provides; manifests name a range that must include it. */
export const API_VERSION = "1.0.0";
/** The modules the plugin host provides; bundles leave them as imports. */
export const PROVIDED_MODULES = [SDK_PACKAGE, "react", "react/jsx-runtime"] as const;
/** The lowercase product name, which names the app's control socket. */
export const SLUG = "glinto";
