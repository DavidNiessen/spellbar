<!--
Plugin submission or update for the official marketplace.
The rules are in extensions/CONTRIBUTING.md. Title the pull request
"feat(extensions): add <Plugin Name>" or "feat(extensions): <plugin-id> <version>".
-->

## Plugin

- **ID**: `publisher.plugin`
- **Name**:
- **Version**:
- **Source**: in this repository (`extensions/<id>/`) / external (`owner/repo`, tag, commit)
- **Licence** (SPDX):

## What it does

<!-- One or two sentences, then the commands and widgets it adds. -->

## Capabilities

<!-- Every capability in spellbar.json and why the plugin needs it. For an update, what changed. -->

| Capability | Why |
| --- | --- |
| | |

## Screenshots

<!-- The same images as metadata/, so reviewers see them here. -->

## Checklist

- [ ] `pnpm marketplace:check --plugin <id>` passes
- [ ] Tested in Spellbar on: macOS / Windows / Linux (every platform the manifest lists)
- [ ] The README explains every command, the setup and each capability under `## Permissions`
- [ ] The CHANGELOG has a section for this version
- [ ] The icon (512 × 512) and screenshots in `metadata/` are the plugin's own
- [ ] `dist/` is built from this source and committed (in-repository plugins)
- [ ] The entry in `extensions/spellbar-marketplace.json` is sorted by ID; external entries
      are pinned to a tag and its full commit SHA
- [ ] `.github/CODEOWNERS` is regenerated (`pnpm marketplace:check --write-codeowners`)
- [ ] I may publish this code, icon and screenshots under the licence above
