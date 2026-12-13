# Specifications

| Document | Covers |
| --- | --- |
| [product.md](product.md) | Vision, principles, audience, feature catalogue with IDs and priorities, quality targets, platforms |
| [architecture.md](architecture.md) | Stack, repository layout, process model, search pipeline, platform layer, data, security, testing, distribution |
| [extensions.md](extensions.md) | Plugin anatomy and manifest, capabilities, SDK, widgets, developer tooling, marketplace |
| [ai.md](ai.md) | On-device AI runtime, models, features, privacy, evaluation |
| [design.md](design.md) | Layout, tokens, motion, keyboard map, accessibility, icons |

The delivery plan is in [ROADMAP.md](../../ROADMAP.md). The user guide and the plugin
developer guide are in [docs/guide](../guide/README.md); the website publishes them with an
API reference generated from the SDK (`website/`).

Specs are living documents. Change them in the same pull request as the code that changes the
behaviour, and keep feature IDs stable so issues and commits can refer to them.
