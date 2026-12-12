/**
 * `spellbar-plugin`: the plugin developer tool.
 *
 *   create [folder]   a new plugin from a template
 *   dev               build on save and hot reload the plugin in the running app
 *   build             the production build in dist/
 *   lint              manifest, Biome and the marketplace's checks
 *   test              the plugin's tests with Vitest
 *   pack              the .spellbar package for release assets and direct installs
 */

import { type ParseArgsOptionsConfig, parseArgs } from "node:util";
import { CLI_COMMAND, PRODUCT } from "./brand";
import { buildCommand } from "./build";
import { createCommand } from "./create";
import { devCommand } from "./dev";
import { lintCommand } from "./lint";
import { bold, dim, red, say, UsageError, warn } from "./output";
import { packCommand } from "./pack";
import { TEMPLATES } from "./templates";
import { testCommand } from "./test";
import { VERSION } from "./version";

const HELP = `${bold(CLI_COMMAND)} ${dim(VERSION)}: build ${PRODUCT} plugins

Usage: ${CLI_COMMAND} <command> [options]

Commands:
  create [folder]   Create a plugin from a template
      --template <name>   ${TEMPLATES.join(", ")}
      --name <name>       display name          --id <id>         reverse-DNS ID
      --title <title>     first command's title --author <name>   author
      --description <text>                      --yes             ask nothing
  dev [folder]      Build on save and reload the plugin in the running app; stream its logs
      --socket <path>     the app's control socket (default: the current user's)
  build [folder]    Check the manifest and bundle each command into dist/<command>.js
  lint [folder]     Check the manifest, code (Biome) and assets
      --fix               let Biome fix what it can   --no-biome   skip Biome
  test [folder]     Run the plugin's tests (src/**/*.test.ts[x]) with Vitest
      --watch             run again on changes        --update     update snapshots
  pack [folder]     Build and write <id>-<version>.spellbar with its SHA-256
      --out <file>        where to write it           --no-build   pack dist/ as it is

Options: --help, --version
`;

type Values = Record<string, string | boolean | undefined>;

function parse(args: string[], options: ParseArgsOptionsConfig) {
  return parseArgs({ args, options, allowPositionals: true, allowNegative: true, strict: true });
}

/** Runs the command line; returns the exit code. */
export async function main(argv: string[]): Promise<number> {
  const [command, ...rest] = argv;
  // `spellbar-plugin <command> --help` shows the same overview as `--help`.
  if (rest.includes("--help") || rest.includes("-h")) {
    say(HELP);
    return 0;
  }
  try {
    switch (command) {
      case undefined:
      case "help":
      case "--help":
      case "-h":
        say(HELP);
        return command === undefined ? 1 : 0;
      case "--version":
      case "-v":
        say(VERSION);
        return 0;
      case "create": {
        const { values, positionals } = parse(rest, {
          template: { type: "string", short: "t" },
          name: { type: "string" },
          id: { type: "string" },
          title: { type: "string" },
          author: { type: "string" },
          description: { type: "string" },
          sdk: { type: "string" },
          cli: { type: "string" },
          yes: { type: "boolean", short: "y" },
        });
        const v = values as Values;
        return await createCommand({
          folder: positionals[0],
          template: v.template as string | undefined,
          name: v.name as string | undefined,
          id: v.id as string | undefined,
          title: v.title as string | undefined,
          author: v.author as string | undefined,
          description: v.description as string | undefined,
          sdk: v.sdk as string | undefined,
          cli: v.cli as string | undefined,
          yes: v.yes === true,
        });
      }
      case "dev": {
        const { values, positionals } = parse(rest, { socket: { type: "string" } });
        return await devCommand(positionals[0] ?? ".", {
          socket: (values as Values).socket as string | undefined,
        });
      }
      case "build": {
        const { positionals } = parse(rest, {});
        return await buildCommand(positionals[0] ?? ".");
      }
      case "lint": {
        const { values, positionals } = parse(rest, {
          fix: { type: "boolean" },
          biome: { type: "boolean", default: true },
        });
        const v = values as Values;
        return lintCommand(positionals[0] ?? ".", {
          fix: v.fix === true,
          biome: v.biome !== false,
        });
      }
      case "test": {
        const { values, positionals } = parse(rest, {
          watch: { type: "boolean", short: "w" },
          update: { type: "boolean", short: "u" },
          root: { type: "string" },
        });
        const v = values as Values;
        return await testCommand((v.root as string | undefined) ?? ".", {
          watch: v.watch === true,
          update: v.update === true,
          filters: positionals,
        });
      }
      case "pack":
      case "package": {
        const { values, positionals } = parse(rest, {
          out: { type: "string", short: "o" },
          build: { type: "boolean", default: true },
        });
        const v = values as Values;
        return await packCommand(positionals[0] ?? ".", {
          out: v.out as string | undefined,
          build: v.build !== false,
        });
      }
      default:
        warn(`${red("error")} unknown command "${command}"; see ${CLI_COMMAND} --help`);
        return 2;
    }
  } catch (error) {
    if (
      error instanceof UsageError ||
      (error as { code?: string }).code?.startsWith("ERR_PARSE_ARGS")
    ) {
      warn(`${red("error")} ${(error as Error).message}`);
      return 2;
    }
    throw error;
  }
}
