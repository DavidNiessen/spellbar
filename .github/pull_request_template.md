<!--
Title: a conventional commit, such as "feat(bar): open the action panel with Tab" or
"fix(clipboard): keep pinned clips when the history is cleared".
Submitting a plugin or theme? Use the plugin template instead: add ?template=plugin.md to
this page's address. See CONTRIBUTING.md for everything else.
-->

## What changes

<!-- One or two sentences. Link the issue: "Closes #123". -->

## Why

<!-- The problem it solves for users or contributors. -->

## How I checked it

<!--
The tests you added or ran, and what you tried in the app, on which systems.
For anything visible, add a screenshot or a short recording (light and dark if it is UI).
-->

## Checklist

- [ ] `pnpm lint`, `pnpm typecheck` and `pnpm test` pass
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked` and
      `cargo test --workspace --locked` pass (for Rust changes)
- [ ] New behaviour has tests
- [ ] Generated files are up to date (`ipc/bindings.gen.ts`, the SDK runtime, CODEOWNERS)
- [ ] The user guide (`docs/guide/`), the specs (`docs/spec/`) and `ROADMAP.md` say what
      this changes
- [ ] Tested on: macOS / Windows / Linux X11 / Linux Wayland (strike what you could not test)
