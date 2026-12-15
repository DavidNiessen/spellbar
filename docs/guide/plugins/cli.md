# The command line tool

`@spellbar/cli` installs `spellbar-plugin`, which creates, runs, checks, tests and packs
plugins, and runs marketplaces. (`spellbar` without `-plugin` is the app's own
[command line](../deep-links.md#the-command-line).)

Every command takes the plugin folder as its argument, by default the folder with
`spellbar.json` at or above the current one. Problems print as `<file>: <path>: <reason>` and
make the command exit with 1. The scripts that `create` writes into `package.json` call these
commands, so `pnpm dev`, `pnpm build` and so on work in a new plugin.

## Plugins

| Command | Does |
| --- | --- |
| `spellbar-plugin create [folder]` | Scaffolds a plugin from a template: `list`, `detail`, `form`, `no-view`, `background`, `tray`, `widget`, `canvas-widget` or `ai-tool`. Asks for what `--name`, `--id`, `--author`, `--description`, `--template` and `--title` leave out, or nothing with `--yes`. The name defaults to the folder's (`weather-radar` → "Weather Radar"). |
| `spellbar-plugin dev` | Builds on save, loads the plugin into the running app, reloads it after each build and streams its logs with stack traces mapped back to `src/`. `--socket` names the app's control socket. |
| `spellbar-plugin build` | Validates the manifest and bundles each command into `dist/<name>.js`, each template widget into `dist/widgets/` and each AI tool into `dist/tools/`. Canvas widgets need no bundle: they are served from `assets/`. |
| `spellbar-plugin lint` | The build's checks, plus Biome, the icon, the README, hosts used by `fetch` but missing from `capabilities.network`, capabilities used but not declared or declared but unused, Node built-ins and `eval`. `--fix` lets Biome fix what it can. |
| `spellbar-plugin test` | Runs `src/**/*.test.ts[x]` with Vitest. `--watch`, `--update`. |
| `spellbar-plugin pack` | Builds, then writes `<id>-<version>.spellbar` and prints its SHA-256. `--out`, `--no-build`. |
| `spellbar-plugin theme check [path]` | Checks a `theme.json`: schema, bounds and contrast. |

## Marketplaces

| Command | Does |
| --- | --- |
| `marketplace init` | Writes a `spellbar-marketplace.json` (`--name`, `--title`, `--owner`). |
| `marketplace check` | Checks it and every plugin and theme it lists, with the app's rules. |
| `marketplace build` | Builds and packs every plugin and writes the catalogue: `index.json`, `packages/`, `assets/`. With `--key` (or `SPELLBAR_MARKETPLACE_KEY`) it signs the catalogue and attests each package. Options: `--out`, `--package-url`, `--repository`, `--commit`, `--builder`, `--generated`, `--no-build`. |
| `marketplace keygen <prefix>` | Writes a minisign key pair. |
| `marketplace sign <file>` / `verify <file>` | Signs a file or checks a signature, in minisign's format. |
| `marketplace diff <old> <new>` | Compares two catalogues: plugins added, removed and updated, and capabilities that widened (`--json` for CI). |

See [Running a marketplace](marketplaces.md) for how they fit together.

## Building

Commands are bundled with esbuild into one ES module each. `@spellbar/api`, `react` and
`react/jsx-runtime` stay imports: Spellbar provides them. Pure JavaScript packages from npm
are bundled in; packages that need Node.js do not work, use the SDK's equivalents instead
(`fetch`, `LocalStorage`, `clipboard`).

Commit `dist/` with your source: users install what you built, and Spellbar never runs a build
itself.
