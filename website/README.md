# Website

The Spellbar website: the landing page, the documentation, the plugin API reference and the
marketplace pages. It is built with [Astro](https://astro.build) and
[Starlight](https://starlight.astro.build) and deployed to GitHub Pages by
[`.github/workflows/pages.yml`](../.github/workflows/pages.yml).

```sh
pnpm --filter "@spellbar/website..." build   # the site and what it needs, into website/dist
pnpm -C website dev                          # a dev server with the generated content
pnpm -C website test                         # the build scripts' unit tests
```

## Where the content comes from

Nothing in `src/content/docs/` is written by hand. `scripts/prepare.mjs` generates it before
every build:

| Step        | Source                                    | Output                                     |
| ----------- | ----------------------------------------- | ------------------------------------------ |
| `docs`      | `docs/guide/` and the pages listed in `docs.config.mjs` | the guide pages, links rewritten |
| `api`       | `packages/api/src/index.ts`, with TypeDoc | `docs/api/`, the API reference             |
| `assets`    | `schemas/`, `assets/brand/`               | `public/schemas/`, the favicon             |
| `catalogue` | `spellbar-marketplace.json`, `extensions/`, `themes/` | `public/extensions/`: the catalogue the app reads, packages and store assets |
| `demo`      | `apps/desktop`, with its in-memory backend | `public/demo/`, the live demo             |

Run one step with `node scripts/prepare.mjs --only docs`, or leave one out with `--skip demo`.
Edit the guide in `docs/guide/`; add a page to the sidebar in `docs.config.mjs`. After the
build, `scripts/check-links.mjs` fails on any broken internal link or anchor.

The landing page's screenshots in `public/screens/` are captures of the app at twice the
pixel density, in light and dark.

## Address

By default the site is served at `https://<owner>.github.io/<repo>/`, from `brand.json`'s
repository. Set `SITE_URL` and `BASE_PATH` to serve it elsewhere, for example
`SITE_URL=https://example.org BASE_PATH=/`. The Pages workflow passes the values GitHub
reports, so a custom domain set in the repository's Pages settings needs no change here.

`SPELLBAR_MARKETPLACE_KEY` signs the catalogue; without it the catalogue is unsigned.
