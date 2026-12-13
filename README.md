<div align="center">

<img src="assets/brand/logo.svg" alt="" width="96" height="96">

# Spellbar

**A fast, local-first keyboard launcher and command bar for macOS, Windows and Linux.**

[![CI](https://github.com/DavidNiessen/spellbar/actions/workflows/ci.yml/badge.svg)](https://github.com/DavidNiessen/spellbar/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/DavidNiessen/spellbar?filter=v*&label=release)](https://github.com/DavidNiessen/spellbar/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Docs](https://img.shields.io/badge/docs-website-8b5cf6.svg)](https://davidniessen.github.io/spellbar/docs/)

[Website](https://davidniessen.github.io/spellbar/) ·
[Try it in your browser](https://davidniessen.github.io/spellbar/demo/) ·
[Documentation](https://davidniessen.github.io/spellbar/docs/) ·
[Marketplace](https://davidniessen.github.io/spellbar/marketplace/) ·
[Download](https://github.com/DavidNiessen/spellbar/releases/latest)

</div>

Press one hotkey and a small bar opens. Type a few letters to open an app, a file or a
setting, get an answer from the calculator, paste from your clipboard history, expand a
snippet, move a window or ask an on-device AI model. Plugins written in TypeScript and React
add their own commands and widgets, each in a sandbox that can only do what its manifest
declares.

Everything runs on your computer: no account, no server, no telemetry. The AI model runs
locally through llama.cpp; external providers are optional, chosen per feature and marked
whenever something leaves the machine.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="website/public/screens/root-dark.webp">
    <img src="website/public/screens/root-light.webp" alt="The bar with a clock, upcoming meetings and CPU use above the user's favorites" width="720">
  </picture>
</p>

## Why Spellbar

- **One bar for the small tools you install one by one.** Applications, files, calculator and
  unit conversion, clipboard history, snippets, quicklinks, emoji, window management, system
  commands, timers, colors, a dictionary, bookmarks, contacts and calendars, projects and SSH
  hosts, script commands and widgets are built in and behave the same way.
- **Local first.** The file index, clipboard history (encrypted at rest), ranking and AI all
  stay on your computer. The [privacy guide](docs/guide/privacy.md) lists every network
  request the app can make.
- **Plugins with real permissions.** Plugins run in a QuickJS sandbox behind a capability
  broker. You see each permission before installing and decide the first time it is used;
  the privacy dashboard shows what each plugin did. Official plugins are built from reviewed
  source in CI and signed.
- **The same on every system.** macOS 13+, Windows 10 22H2 and 11 (x64 and ARM64), Linux on
  X11 and Wayland.
- **Open source.** MIT licensed. The app, the plugin SDK, the official plugins and the website
  live in this repository.

## Screenshots

| | |
| --- | --- |
| ![Clipboard history with a preview of the selected clip](website/public/screens/clipboard-light.webp) | ![The AI chat window with a conversation about a regular expression](website/public/screens/chat-light.webp) |
| Clipboard history | On-device AI chat |
| ![The store in settings with plugins and install buttons](website/public/screens/store-dark.webp) | ![The calculator answering a unit conversion in the bar](website/public/screens/calc-dark.webp) |
| The store | Calculator and conversions |

More, in light and dark, are on [the website](https://davidniessen.github.io/spellbar/) and in
[`website/public/screens/`](website/public/screens/).

## Install

Builds for every platform are published on
[GitHub Releases](https://github.com/DavidNiessen/spellbar/releases/latest) with a
`SHA256SUMS` file. Release builds are signed where the platform supports it and update
themselves from the same releases (Settings › About; you can turn the daily check off).

| System | Download | Package managers |
| --- | --- | --- |
| macOS 13+ (Apple silicon, Intel) | `Spellbar_<version>_aarch64.dmg` or `_x64.dmg`: open it and drag Spellbar to Applications | `brew install --cask spellbar` |
| Windows 10 22H2 and 11 (x64, ARM64) | `Spellbar_<version>_x64-setup.exe` or `_x64_en-US.msi`; `_arm64-setup.exe` on ARM | `winget install DavidNiessen.Spellbar` · Scoop: [`packaging/scoop`](packaging/scoop) |
| Linux (X11, Wayland; x64, ARM64) | `Spellbar_<version>_amd64.AppImage`, `.deb` for Debian and Ubuntu, `.rpm` for Fedora and openSUSE | AUR: `spellbar-bin` |

Package manager listings are submitted after each release from the manifests in
[`packaging/`](packaging/); until a listing is accepted, use the downloads. The
[install guide](docs/guide/install.md) covers the first start and the permissions each system
asks for. On Wayland, bind a desktop shortcut to `spellbar toggle`, since applications cannot
register global shortcuts there.

## Using Spellbar

- Press **⌥ Space** (Alt+Space) to open the bar; the first start lets you pick another hotkey.
- Type to search apps, files, commands and settings. **↵** runs the selected item, **⌘K**
  (Ctrl+K) opens its actions, **Esc** goes back.
- Press **Tab** on any search to ask the local model about it.
- `spellbar toggle`, `spellbar search <query>` and `spellbar://` links drive the bar from
  scripts and other apps ([deep links and the command line](docs/guide/deep-links.md)).
- Settings live in plain TOML files (`settings.toml`, `commands.toml`, `snippets.toml`…) that
  you can edit by hand; changes apply right away ([settings](docs/guide/settings.md)).

The [user guide](docs/guide/README.md) has a page for every built-in feature and
[every key](docs/guide/keyboard.md).

## Write a plugin

A plugin is a folder with a `spellbar.json` manifest and one module per command, written in
TypeScript with React and [`@spellbar/api`](packages/api). The bar renders what a command
returns with its own components, so plugins look like built-in commands.

```sh
git clone https://github.com/DavidNiessen/spellbar.git && cd spellbar
pnpm install
node packages/cli/bin/spellbar-plugin.js create examples/plugins/todo --template list
pnpm install                                  # links the new plugin into the workspace
pnpm --filter <package-name> dev              # rebuilds on save and reloads it in the running app
```

```tsx
import { Action, ActionPanel, List } from "@spellbar/api";

export default function Hello() {
  return (
    <List>
      <List.Item
        title="Hello from a plugin"
        actions={
          <ActionPanel>
            <Action.Copy content="Hello" />
          </ActionPanel>
        }
      />
    </List>
  );
}
```

Read [getting started](docs/guide/plugins/getting-started.md), the
[components](docs/guide/plugins/components.md), [APIs](docs/guide/plugins/apis.md) and
[capabilities](docs/guide/plugins/capabilities.md), and the
[API reference](https://davidniessen.github.io/spellbar/docs/api/). To publish in the
official store, follow [extensions/CONTRIBUTING.md](extensions/CONTRIBUTING.md). Themes are
a single `theme.json` ([themes for developers](docs/guide/plugins/themes.md)).

## Build from source

You need [Rust](https://rustup.rs) (the toolchain in `rust-toolchain.toml` installs itself),
Node.js 22.12 or later, [pnpm](https://pnpm.io) 10 (`corepack enable`), CMake and a C++
compiler (for llama.cpp in the AI sidecar), and on Linux the WebKitGTK development packages:

```sh
# Debian and Ubuntu; see CONTRIBUTING.md for Fedora and Arch
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev cmake build-essential
```

```sh
pnpm install
pnpm dev                                      # the app with hot reload (Tauri dev)
pnpm --filter @spellbar/desktop tauri:build   # release bundles with both sidecars
```

`tauri:build` builds the plugin host and AI sidecars with
[`scripts/build-sidecars.mjs`](scripts/build-sidecars.mjs) and writes the installers for your
system to `target/release/bundle/`. Add `--ai-gpu vulkan` to that script for a Vulkan build
of the AI sidecar on Windows and Linux. [CONTRIBUTING.md](CONTRIBUTING.md) has the full
setup, the checks CI runs and how to work on each part.

## Project layout

| Path | What it is |
| --- | --- |
| [`apps/desktop/`](apps/desktop) | The Tauri app: React UI in `src/`, Rust main process in `src-tauri/` |
| [`crates/`](crates) | Rust crates: search core, built-in commands, calculator, file index, platform layer, plugin host and broker, marketplace, AI sidecar and supervisor, MCP |
| [`packages/api/`](packages/api) | `@spellbar/api`, the plugin SDK |
| [`packages/cli/`](packages/cli) | `@spellbar/cli`, the `spellbar-plugin` tool: create, dev, build, lint, test, pack |
| [`packages/ui/`](packages/ui) | `@spellbar/ui`, design tokens and shared components |
| [`extensions/`](extensions), [`themes/`](themes) | The official marketplace's plugins and themes; the catalogue is [`spellbar-marketplace.json`](spellbar-marketplace.json) |
| [`examples/plugins/`](examples/plugins) | Example plugins, loadable as development folders |
| [`website/`](website) | The landing page, docs, API reference and marketplace pages (Astro, GitHub Pages) |
| [`docs/guide/`](docs/guide), [`docs/spec/`](docs/spec) | The user and plugin guide, and the product, architecture, extension, AI and design specs |
| [`packaging/`](packaging) | Homebrew, winget, Scoop and AUR manifests, generated after each release |
| [`schemas/`](schemas), [`models/`](models) | JSON Schemas for manifests and catalogues; the on-device model manifest |

The [architecture spec](docs/spec/architecture.md) explains how the pieces fit together, and
[ROADMAP.md](ROADMAP.md) shows what is done and what comes next.

## Contributing

Bug reports, ideas, plugins and pull requests are welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md); everyone taking part follows the
[code of conduct](CODE_OF_CONDUCT.md). Questions go to [SUPPORT.md](SUPPORT.md).

## Security

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md), and not
in public issues.

## License

Spellbar is released under the [MIT License](LICENSE). Bundled data keeps its own licence:
the Unicode emoji data in [`crates/spellbar-emoji/LICENSE-UNICODE`](crates/spellbar-emoji/LICENSE-UNICODE),
and each on-device model's licence is listed in [`models/manifest.json`](models/manifest.json)
and shown before it is downloaded. Plugins in the marketplace carry their own licences.
