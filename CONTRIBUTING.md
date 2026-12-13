# Contributing to Spellbar

Thanks for wanting to help. Bug reports, ideas, plugins, themes, documentation and pull
requests are all welcome.

## Before you start

- **Bugs and ideas:** open an issue first with one of the
  [issue forms](https://github.com/DavidNiessen/spellbar/issues/new/choose), so we agree on
  the problem before anyone writes code. A bug report with steps to reproduce, the version
  and the platform gets fixed far sooner.
- **Larger changes** need a plan in an issue and a go-ahead before the code: a new built-in
  command or settings page, a change to the plugin API (`@spellbar/api`), the manifest or
  catalogue formats in `schemas/`, the capability model, the IPC between the app and its
  sidecars, or a new dependency in the main process.
- **Plugins and themes for the official store** follow their own guide:
  [extensions/CONTRIBUTING.md](extensions/CONTRIBUTING.md).
- **Security problems:** do not open an issue; see [SECURITY.md](SECURITY.md).
- **Questions:** see [SUPPORT.md](SUPPORT.md).

Read [ROADMAP.md](ROADMAP.md) to see what is planned, and the specs in
[docs/spec/](docs/spec) for how things are meant to work. Pull requests that change behaviour
keep the specs, the user guide in [docs/guide/](docs/guide) and the roadmap in step.

## Setting up

You need:

- **Rust** through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the version
  (currently 1.97) and installs `rustfmt` and `clippy` with it the first time you run `cargo`.
- **Node.js 22.12 or later** (`.nvmrc` says 22) and **pnpm 10**: `corepack enable` picks the
  version from `package.json`.
- **CMake and a C++ compiler** for llama.cpp, which the AI sidecar (`crates/spellbar-ai-host`)
  builds from source.
- The **system libraries Tauri needs**:
  - **Linux, Debian and Ubuntu:**
    ```sh
    sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
      libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      build-essential cmake pkg-config
    ```
  - **Linux, Fedora:**
    ```sh
    sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
      libappindicator-gtk3-devel librsvg2-devel libxdo-devel openssl-devel \
      gcc-c++ cmake
    ```
  - **Linux, Arch:**
    ```sh
    sudo pacman -S --needed webkit2gtk-4.1 gtk3 libsoup3 libappindicator-gtk3 \
      librsvg xdotool openssl base-devel cmake
    ```
  - **macOS:** the Xcode command line tools (`xcode-select --install`) and CMake
    (`brew install cmake`).
  - **Windows:** Visual Studio Build Tools with "Desktop development with C++", CMake, and
    the WebView2 runtime (already part of Windows 11).

Then, from a clone:

```sh
pnpm install
pnpm dev                         # the app with hot reload: Vite for the UI, Tauri for Rust
```

`pnpm dev` compiles the Rust workspace the first time, which takes a while (llama.cpp is the
slowest part). Development builds find their sidecars next to the app in `target/debug/`;
build the AI sidecar once with `cargo build -p spellbar-ai-host` if you work on AI features.

Useful while developing: `SPELLBAR_KEEP_OPEN=1` keeps the bar open when it loses focus, so
you can inspect it; `SPELLBAR_SKIP_ONBOARDING=1` starts without the first-start setup; on
Linux, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` point the app at throwaway folders so your own
settings stay untouched. After you change a Rust command or event, regenerate the TypeScript
bindings with `SPELLBAR_UPDATE_BINDINGS=1 cargo test -p spellbar-desktop bindings_are_up_to_date`
(development builds also rewrite them when they start).

## How the code fits together

| Path | What lives there |
| --- | --- |
| `apps/desktop/src/` | The React UI of every window: bar, settings, chat, widgets, onboarding, HUD. `ipc/bindings.gen.ts` is generated from the Rust commands by tauri-specta. |
| `apps/desktop/src-tauri/` | The main process: windows, the hotkey, IPC commands, settings, the store, updates, and the wiring between the crates. |
| `crates/spellbar-core` | Search providers, fuzzy matching, ranking and frecency, the view host. |
| `crates/spellbar-builtins` | Built-in commands and the settings file (`settings.toml`). |
| `crates/spellbar-platform` | Everything OS-specific, one module per OS behind traits. |
| `crates/spellbar-plugin`, `spellbar-plugin-host`, `spellbar-broker` | Plugin manifests and the host supervisor; the QuickJS sidecar that runs plugins; the capability broker and audit log. |
| `crates/spellbar-market` | Marketplaces, packages, signatures and the store. |
| `crates/spellbar-ai`, `spellbar-ai-host`, `spellbar-mcp` | The AI supervisor, chats and providers; the llama.cpp sidecar; the MCP client and server. |
| Other `crates/` | Calculator, emoji data, placeholders, file index, SQLite store, config files, shared protocol types. |
| `packages/api`, `packages/cli`, `packages/ui` | The plugin SDK, the `spellbar-plugin` tool, and the design tokens and components every UI shares. |
| `extensions/`, `themes/`, `spellbar-marketplace.json` | The official marketplace. |
| `website/` | The Astro site deployed to GitHub Pages. |
| `scripts/` | Repository scripts: sidecar builds, brand renames, marketplace checks, model publishing, packaging. |

The [architecture spec](docs/spec/architecture.md) describes the process model, the IPC and
each subsystem in detail.

## Checks

Pull requests run the same checks as [CI](.github/workflows/ci.yml) on Linux, macOS and
Windows. Run them before you push:

```sh
pnpm lint                                   # Biome: lint and format check (pnpm lint:fix to fix)
pnpm typecheck                              # TypeScript in every package
pnpm test                                   # repository scripts and every package's Vitest suite
pnpm --filter @spellbar/desktop build       # the UI; the Rust build embeds it
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
```

While you work, run only what you touch: `cargo test -p spellbar-core`, `pnpm --filter
@spellbar/desktop test -- BarApp`, `pnpm --filter @spellbar/api test`. Clippy runs with
`pedantic` lints and CI treats warnings as errors.

New behaviour comes with tests. Rust tests sit next to the code (`mod tests` or a `tests.rs`
beside the module); UI tests are `*.test.tsx` next to the component and run against the
in-memory backends in `apps/desktop/src/ipc/mock*.ts`, which you extend when you add a
command. For anything visible, include a screenshot of the real app in the pull request.

The [performance job](.github/workflows/perf.yml) holds every pull request to the budgets in
`crates/spellbar-perf/budgets.toml` and to the last run on `master`. To measure locally:

```sh
pnpm perf                                   # search latency, engine start and memory
pnpm --filter @spellbar/desktop build && \
  cargo build --release -p spellbar-desktop --features tauri/custom-protocol && \
  pnpm perf --app target/release/spellbar-desktop   # also cold start, bar show time, memory
pnpm perf --json now.json; pnpm perf --baseline now.json   # compare two runs
```

Measuring the app needs Linux and a display (`xvfb-run -a pnpm perf --app …` without one).
For finer work on one part, the criterion benchmarks remain: `cargo bench -p spellbar-core`.

## Common contributions

### A setting

1. Add the key to `crates/spellbar-builtins/src/general/mod.rs`: the field, its default, the
   `SettingChange` variant, and the reader. Cover it in `general/tests.rs`.
2. Apply it in `apps/desktop/src-tauri/src/settings/apply.rs` if the app must react to it.
3. Add the control to its page in `apps/desktop/src/settings/pages/`, its entry in
   `settings/catalog.ts` (so settings search finds it) and the mock in
   `ipc/mockSettings.ts`.
4. Regenerate the bindings (see above) and document the key in
   [docs/guide/settings.md](docs/guide/settings.md) and the architecture spec.

### A built-in command

Built-in commands are providers in `crates/spellbar-builtins` registered with the search core.
Look at a small one, such as the system commands, for the pattern: the provider returns items
with actions; views use the shared view protocol so the bar renders them. Add a page to
`docs/guide/` and list it in `website/docs.config.mjs`.

### A plugin, a theme or an example

Use the plugin tool from this repository:

```sh
node packages/cli/bin/spellbar-plugin.js create examples/plugins/<name>
```

Plugins for the official store go to `extensions/` and follow
[extensions/CONTRIBUTING.md](extensions/CONTRIBUTING.md), with its own pull request template
(`?template=plugin.md`) and `pnpm marketplace:check`.

### Documentation

The guide in `docs/guide/` is also the website's documentation. Check it with
`pnpm --filter "@spellbar/website..." build`, which fails on broken internal links.

## Style

- **Rust:** `rustfmt` and Clippy pedantic. No `unwrap()` outside tests; errors that reach the
  UI are `CommandError` with a message written for the user.
- **TypeScript:** Biome (`biome.json`), strict TypeScript, React function components. Use
  `@spellbar/ui` components and the design tokens; no hard-coded colours.
- **Text the user sees:** short, plain sentences in title case for labels and buttons
  ("Check for Updates"), sentence case for descriptions. The UI never names other products.
- **Comments** say why, in full sentences, and every public item has a doc comment.
- **Commits and pull request titles** follow
  [Conventional Commits](https://www.conventionalcommits.org/): `feat(bar): …`,
  `fix(clipboard): …`, `docs: …`, `ci: …`, `chore(deps): …`. The subject starts with a
  lowercase letter and has no full stop; `pr-title.yml` checks the title. The types are
  `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore` and `revert`.
  The scope is the area you changed (`bar`, `settings`, `ai`, `store`, `plugins`, `api`,
  `cli`, `website`…). `feat` and `fix` end up in the changelog, so write them for users.

## Pull requests

1. Fork the repository and branch from `master`.
2. Keep a pull request to one change; small ones are reviewed quickly.
3. Fill in the template: what changes, why, and how you checked it, with a screenshot for
   anything visible.
4. Make sure the checks pass. A maintainer reviews it (see `.github/CODEOWNERS`) and merges
   it. The commit messages, or the pull request title when it is squashed, become the
   changelog, so both follow the convention above.

## Releases

Releases are automated with [release-please](https://github.com/googleapis/release-please):
merged `feat` and `fix` commits collect in a release pull request that bumps the versions and
writes `CHANGELOG.md`; merging it tags the release and builds signed installers for every
platform. [docs/releasing.md](docs/releasing.md) has the details.

## Licence

Spellbar is licensed under the [MIT License](LICENSE). By submitting a contribution you agree
that it is licensed under the same terms, and that you have the right to submit it.
