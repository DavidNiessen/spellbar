/**
 * `spellbar-plugin`: the plugin developer tool.
 *
 *   create [folder]   a new plugin from a template
 *   dev               build on save and hot reload the plugin in the running app
 *   build             the production build in dist/
 *   lint              manifest, Biome and the marketplace's checks
 *   test              the plugin's tests with Vitest
 *   pack              the .spellbar package for release assets and direct installs
 *   marketplace       run a marketplace: check it, build and sign its catalogue
 *   theme check       check a theme file with the app's rules
 */

import { type ParseArgsOptionsConfig, parseArgs } from "node:util";
import { CLI_COMMAND, PRODUCT } from "./brand";
import { buildCommand } from "./build";
import { createCommand } from "./create";
import { devCommand } from "./dev";
import { lintCommand } from "./lint";
import {
  buildMarketplaceCommand,
  checkCommand,
  diffCommand,
  initCommand,
  keygenCommand,
  loadKey,
  signCommand,
  verifyCommand,
} from "./marketplace";
import { bold, dim, red, say, UsageError, warn } from "./output";
import { packCommand } from "./pack";
import { TEMPLATES } from "./templates";
import { testCommand } from "./test";
import { themeCheckCommand } from "./theme";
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
  marketplace <command> [folder]   Run a marketplace (spellbar-marketplace.json)
    init                  write spellbar-marketplace.json (--name, --title, --owner)
    check                 check it and the plugins it lists
    build                 build and pack every plugin, write index.json with SHA-256s
      --out <dir>         output folder (default: marketplace-dist)
      --package-url <url> URL prefix of the packages (default: packages/ beside index.json)
      --key <file>        sign the catalogue and attest each package (or ${"$"}SPELLBAR_MARKETPLACE_KEY)
      --repository <url>  --commit <sha>  --builder <url>  --generated <time>  --no-build
    keygen <prefix>       write <prefix>.key and <prefix>.pub (minisign)
    sign <file>           write <file>.minisig      --key <file>  --comment <text>
    verify <file>         check <file>.minisig      --pub <file>  --signature <file>
    diff <old> <new>      versions and widened capabilities between two catalogues  --json
  theme check [path]  Check a theme (theme.json, or its folder): schema, bounds and contrast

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
      case "marketplace":
        return await marketplace(rest);
      case "theme": {
        const [sub, ...args] = rest;
        if (sub !== "check") {
          warn(`${red("error")} unknown theme command "${sub ?? ""}"; try theme check`);
          return 2;
        }
        const { positionals } = parse(args, {});
        return themeCheckCommand(positionals[0] ?? ".");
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

/** `marketplace <command>`. */
async function marketplace(args: string[]): Promise<number> {
  const [sub, ...rest] = args;
  switch (sub) {
    case "init": {
      const { values, positionals } = parse(rest, {
        name: { type: "string" },
        title: { type: "string" },
        owner: { type: "string" },
      });
      const v = values as Values;
      return initCommand(positionals[0] ?? ".", {
        name: v.name as string | undefined,
        title: v.title as string | undefined,
        owner: v.owner as string | undefined,
      });
    }
    case "check": {
      const { positionals } = parse(rest, {});
      return checkCommand(positionals[0] ?? ".");
    }
    case "build": {
      const { values, positionals } = parse(rest, {
        out: { type: "string", short: "o" },
        "package-url": { type: "string" },
        key: { type: "string" },
        repository: { type: "string" },
        commit: { type: "string" },
        builder: { type: "string" },
        generated: { type: "string" },
        build: { type: "boolean", default: true },
      });
      const v = values as Values;
      return await buildMarketplaceCommand(positionals[0] ?? ".", {
        out: (v.out as string | undefined) ?? "marketplace-dist",
        build: v.build !== false,
        packageUrl: v["package-url"] as string | undefined,
        key: loadKey(v.key as string | undefined),
        repository: v.repository as string | undefined,
        commit: v.commit as string | undefined,
        builder: v.builder as string | undefined,
        generated: v.generated as string | undefined,
      });
    }
    case "keygen": {
      const { positionals } = parse(rest, {});
      if (!positionals[0]) throw new UsageError("keygen needs a file prefix");
      return keygenCommand(positionals[0]);
    }
    case "sign": {
      const { values, positionals } = parse(rest, {
        key: { type: "string" },
        comment: { type: "string" },
      });
      const v = values as Values;
      if (!positionals[0]) throw new UsageError("sign needs a file");
      return signCommand(positionals[0], {
        key: v.key as string | undefined,
        ...(v.comment ? { comment: v.comment as string } : {}),
      });
    }
    case "verify": {
      const { values, positionals } = parse(rest, {
        pub: { type: "string" },
        signature: { type: "string" },
      });
      const v = values as Values;
      if (!positionals[0] || !v.pub) throw new UsageError("verify needs a file and --pub");
      return verifyCommand(positionals[0], {
        pub: v.pub as string,
        signature: v.signature as string | undefined,
      });
    }
    case "diff": {
      const { values, positionals } = parse(rest, { json: { type: "boolean" } });
      if (positionals.length !== 2) throw new UsageError("diff needs two catalogues");
      return diffCommand(positionals[0] as string, positionals[1] as string, {
        json: (values as Values).json === true,
      });
    }
    default:
      throw new UsageError(
        `unknown marketplace command "${sub ?? ""}": init, check, build, keygen, sign, verify or diff`,
      );
  }
}
