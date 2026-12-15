# Releasing Spellbar

How versions, changelogs, builds, signing, updates and package manager listings work, and
the steps only the repository owner can take. Contributors need none of this: merge
conventional commits and the release pull request appears by itself.

## Versions and components

[release-please](https://github.com/googleapis/release-please) reads the conventional commits
on `master` and keeps one release pull request open per component
(`release-please-config.json`, current versions in `.release-please-manifest.json`):

| Component | Path | Tag | Version lives in | Changelog |
| --- | --- | --- | --- | --- |
| The app | `.` (everything except the paths below) | `v0.4.0` | `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/package.json`, `[workspace.package]` in `Cargo.toml` (every crate inherits it) and the workspace crates in `Cargo.lock` | `CHANGELOG.md` |
| The plugin SDK | `packages/api`, `packages/cli` | `api-v0.2.0`, `cli-v0.2.0` | each `package.json` | each package's `CHANGELOG.md` |

Why this split:

- **One version for the app.** The desktop app, its Rust crates and its sidecars ship
  together, so they share a version. Commits under `website/`, `extensions/`, `themes/`,
  `examples/`, `models/` and `packaging/` are left out: they do not change the app.
- **The SDK separately, its two packages together** (release-please's `linked-versions`).
  Plugin authors follow `@spellbar/api` and `@spellbar/cli`, not the app, and
  `spellbar-plugin create` writes `^<its own version>` for both into new plugins, so they
  must always have the same version.
- **`@spellbar/ui` and the website are private** and never released.
- **Marketplace plugins and themes** have their own versions in their manifests and
  changelogs, checked by `pnpm marketplace:check`; models are published with
  `scripts/publish-models.mjs`. Neither goes through release-please.

Before 1.0, `feat` bumps the minor version and a breaking change (`feat!:` or a
`BREAKING CHANGE:` footer) does too; `fix` and `perf` bump the patch version. `feat`, `fix`,
`perf` and `revert` appear in the changelog; the other types are hidden. Pull request titles
are checked by `pr-title.yml` with the same types.

## What happens on a release

1. **Merging the app's release pull request** (`chore(master): release spellbar 0.4.0`)
   makes `release-please.yml` tag `v0.4.0` and create the GitHub release as a **draft**
   with the changelog as its notes.
2. The same workflow calls **`release.yml`** for the tag. It builds on six runners:

   | Runner | Target | Files |
   | --- | --- | --- |
   | `macos-15` | `aarch64-apple-darwin` | `Spellbar_0.4.0_aarch64.dmg`, `Spellbar_0.4.0_aarch64.app.tar.gz` (+ `.sig`) |
   | `macos-15-intel` | `x86_64-apple-darwin` | `Spellbar_0.4.0_x64.dmg`, `Spellbar_0.4.0_x64.app.tar.gz` (+ `.sig`) |
   | `windows-2025` | `x86_64-pc-windows-msvc`, AI on Vulkan | `Spellbar_0.4.0_x64-setup.exe`, `Spellbar_0.4.0_x64_en-US.msi` (+ `.sig`) |
   | `windows-11-arm` | `aarch64-pc-windows-msvc` | `Spellbar_0.4.0_arm64-setup.exe` (+ `.sig`) |
   | `ubuntu-22.04` | `x86_64-unknown-linux-gnu`, AI on Vulkan | `Spellbar_0.4.0_amd64.AppImage`, `Spellbar_0.4.0_amd64.deb`, `Spellbar-0.4.0-1.x86_64.rpm` (+ `.sig`) |
   | `ubuntu-22.04-arm` | `aarch64-unknown-linux-gnu` | `Spellbar_0.4.0_aarch64.AppImage`, `Spellbar_0.4.0_arm64.deb`, `Spellbar-0.4.0-1.aarch64.rpm` (+ `.sig`) |

   Each job builds both sidecars for its target with `scripts/build-sidecars.mjs` (the plugin
   host and the AI sidecar, bundled as Tauri `externalBin`), writes the release configuration
   with `scripts/release-assets.mjs config` and runs `tauri build`. macOS is built per
   architecture rather than as a universal app: llama.cpp is compiled natively on each
   runner, and each download is half the size.
3. The **publish** job writes `latest.json` (the updater's manifest, from the `.sig` files,
   with each package's `size`, which Settings › About shows next to "available")
   and `SHA256SUMS`, attests the provenance of every installer
   (`gh attestation verify <file> --repo DavidNiessen/spellbar`), uploads both files and
   publishes the release as the latest one.
4. The **packaging** job fills in `packaging/` from the release's `SHA256SUMS` with
   `scripts/update-packaging.mjs` and opens a pull request; see
   [Package managers](#package-managers).

Merging the **SDK's** release pull request tags `api-v…` and `cli-v…`; those releases are never
marked "latest", so `releases/latest` (which the website and the updater use) always points
at the app. The `npm` job publishes both packages when they can be published (see below).

To rebuild a tag, for example after adding a signing secret, run **Release** from the Actions
tab with the tag; it replaces the files on the release.

GPU: the Windows x64 and Linux x64 builds compile the AI sidecar with llama.cpp's Vulkan
backend (the Vulkan SDK is installed on the runner). The sidecar then needs the Vulkan loader
at run time: GPU drivers install `vulkan-1.dll` on Windows, and the Linux packages depend on
`libvulkan1` (deb) or `vulkan-loader` (rpm). macOS uses Metal. ARM64 builds run on the CPU.
Remove `gpu: vulkan` from a matrix entry in `release.yml` to ship a CPU-only build there.

## Secrets and settings

Everything is optional: without a secret the matching step is skipped with a warning and the
release still builds. Set secrets in **Settings › Secrets and variables › Actions**.

| Name | Kind | What it does |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | secret | The updater's private key. Without it no update packages or `latest.json` are made, and installed copies do not update to the release. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | secret | Its password, if it has one. |
| `APPLE_CERTIFICATE` | secret | A Developer ID Application certificate with its private key, exported as `.p12` and base64-encoded. Without it the app is signed ad hoc and not notarised. |
| `APPLE_CERTIFICATE_PASSWORD` | secret | The `.p12` password. |
| `APPLE_SIGNING_IDENTITY` | secret | The certificate's name, such as `Developer ID Application: Name (TEAMID)`. |
| `APPLE_API_ISSUER`, `APPLE_API_KEY`, `APPLE_API_KEY_CONTENT` | secrets | Notarisation with an App Store Connect API key (preferred): the issuer ID, the key ID and the contents of the `.p8` file. |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | secrets | Or notarisation with an Apple ID and an app-specific password. |
| `AZURE_TRUSTED_SIGNING_ENDPOINT`, `AZURE_TRUSTED_SIGNING_ACCOUNT`, `AZURE_TRUSTED_SIGNING_PROFILE` | variables | Windows signing with Azure Trusted Signing: the region's endpoint (such as `https://weu.codesigning.azure.net`), the account and the certificate profile. |
| `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TENANT_ID` | secrets | The app registration that may sign with that account (role "Trusted Signing Certificate Profile Signer"). |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | secrets | Or a code signing certificate as a base64-encoded `.pfx` and its password, used when Trusted Signing is not configured. |
| `RELEASE_PLEASE_TOKEN` | secret | A fine-grained token (contents and pull requests: write) or a GitHub App token. Optional: with `GITHUB_TOKEN`, CI does not run on release pull requests, since GitHub starts no workflows for its own pushes. |
| `NPM_TOKEN` | secret | An npm automation token for the `@spellbar` scope, for the SDK packages. |
| `SPELLBAR_MARKETPLACE_KEY` | secret | Signs the official marketplace catalogue in `pages.yml` (see below). |

## Owner checklist

These steps need the owner's accounts or the repository's settings.

### Before the first public release (blockers)

1. **Updater key pair.** On your own computer:

   ```sh
   pnpm --filter @spellbar/desktop tauri signer generate -w ~/.tauri/spellbar-updater.key
   ```

   Store the private key file's contents as `TAURI_SIGNING_PRIVATE_KEY` (and the password as
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), and keep an offline backup: losing it means
   installed copies can never update again. Put the public key (the `.pub` file's contents)
   into `plugins.updater.pubkey` in `apps/desktop/src-tauri/tauri.conf.json` and commit it.
   Until then release builds say "This build was made without the key that checks updates"
   in Settings › About, and the release workflow refuses to make update packages, since the
   app could not check them.
2. **Marketplace signing key.** Generate it on your own computer with
   `node packages/cli/bin/spellbar-plugin.js marketplace keygen ~/spellbar-marketplace`
   (it writes `.key` and `.pub`), store the `.key` file's contents as
   `SPELLBAR_MARKETPLACE_KEY`, add the public key to `OFFICIAL_KEYS` in
   `crates/spellbar-market/src/signature.rs` and list it in `extensions/KEYS.md` (the
   extensions spec, section 7.7, has the rotation rules). Without it the store says the
   official marketplace has not published a signed catalogue yet.
3. **Models release.** Upload the on-device models before the first app release, since the
   app downloads them from this repository's releases:

   ```sh
   node scripts/publish-models.mjs --release models-2026.12 \
     --model chat-small=/models/<file>.gguf --model chat-mini=/models/<file>.gguf \
     --license LICENSE-Qwen3.5.txt=/models/LICENSE --upload
   ```

   then commit `models/manifest.json`. Model releases are never marked "latest".
4. **Code signing** (strongly recommended): an Apple Developer ID certificate and
   notarisation credentials, and Azure Trusted Signing or a code signing certificate for
   Windows (see the table above). Unsigned builds work, but macOS asks users to open the app
   with right-click › Open and Windows SmartScreen warns.
5. **Make the repository public** (Settings › General › Danger Zone). Updates, model
   downloads, the website and the store all read public release assets.

### Repository settings

- **Pages:** Settings › Pages › Source: **GitHub Actions** (`pages.yml` deploys the website).
  A custom domain set there needs no code change.
- **Branch protection** for `master` (Settings › Rules): require pull requests, the CI checks
  (`TypeScript (lint, types, tests)`, `Rust (ubuntu-24.04)`, `Rust (macos-15)`,
  `Rust (windows-2025)`, `Conventional commit title`), and linear or merge-commit history as
  you prefer. Allow GitHub Actions (or the app behind `RELEASE_PLEASE_TOKEN`) to create pull
  requests: Settings › Actions › General › "Allow GitHub Actions to create and approve pull
  requests".
- **Security:** enable private vulnerability reporting (SECURITY.md and the code of conduct
  rely on it), Dependabot alerts and security updates, and secret scanning.
- **Discussions:** enable them; SUPPORT.md and the issue forms link there.
- **Labels** used by the issue forms and Dependabot: `bug`, `enhancement`, `plugin request`,
  `dependencies`, plus `good first issue` and `help wanted`.
- **About:** the description, the website (`https://davidniessen.github.io/spellbar/`) and
  topics such as `launcher`, `productivity`, `tauri`, `rust`, `typescript`, `local-first`,
  `clipboard-manager`, `snippets`, `llama-cpp`.
- **npm:** to publish the SDK, create the `@spellbar` organisation on npm and set `NPM_TOKEN`.
  `@spellbar/api` is still `private`: it is consumed as TypeScript source inside this
  workspace, and needs a build step that emits JavaScript and declarations before it can be
  published. Until both packages are publishable, the `npm` job skips publishing and says why,
  and the plugin guide keeps telling authors to work inside this repository.

## The updater

The app checks `https://github.com/DavidNiessen/spellbar/releases/latest/download/latest.json`
(`plugins.updater.endpoints`) a minute after it starts and then daily while
`[general] check-for-updates` is on, and on Check for Updates in Settings › About. It shows the
release notes, downloads the package for its platform and installer type, checks the
signature against the built-in public key and installs it; Windows runs the installer in
passive mode, the other systems ask for a restart. `apps/desktop/src-tauri/src/updates.rs`
has the details.

Copies a package manager installed must not update themselves. A package marks itself with a
file named `package-manager` that contains the manager's name (shown in Settings › About), next
to the executable or in `<prefix>/share/spellbar/`; Flatpak is recognised by itself. The AUR
package and the Scoop manifest write it; the Homebrew cask declares `auto_updates` instead and
lets the app update itself; winget installs the regular installer, which the app updates.

## Package managers

`packaging/` holds the manifests, generated whole by `scripts/update-packaging.mjs` (edit the
script, then `node scripts/update-packaging.mjs --refresh`; `pnpm test` fails when they
drift). After each release the workflow opens a pull request with the new version and
checksums. Then submit them:

| Manager | Where | How |
| --- | --- | --- |
| Homebrew | `packaging/homebrew/spellbar.rb` | The first time, open a pull request to `Homebrew/homebrew-cask` with it as `Casks/s/spellbar.rb` (the repository must be public and reasonably known). Later versions are picked up by Homebrew's autobump; or keep a tap (`DavidNiessen/homebrew-tap`) and copy the file there. |
| winget | `packaging/winget/` | `wingetcreate submit packaging/winget` with a token, or a pull request to `microsoft/winget-pkgs` under `manifests/d/DavidNiessen/Spellbar/<version>/`. |
| Scoop | `packaging/scoop/spellbar.json` | Put it in a bucket repository (`DavidNiessen/scoop-bucket`, then `scoop bucket add spellbar https://github.com/DavidNiessen/scoop-bucket`), or propose it to the `extras` bucket. `checkver` and `autoupdate` let the bucket update itself. |
| AUR | `packaging/aur/PKGBUILD`, `.SRCINFO` | Create the `spellbar-bin` package on the AUR and push both files to `ssh://aur@aur.archlinux.org/spellbar-bin.git`. |

Flatpak is not provided: a launcher has to start host applications, read the system's app
list and window list, register global shortcuts and type into other apps, which the Flatpak
sandbox blocks unless every call goes through `flatpak-spawn --host`. That needs support in
`spellbar-platform` first; the updater already turns itself off inside Flatpak for when it
comes.
