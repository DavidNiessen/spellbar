# AI tools

**Status:** planned for a coming release. This page describes the contract so you can plan a
plugin around it; the manifest already accepts `tools` and the `ai.tools` capability, and
`spellbar-plugin create` will get an AI tool template.

Spellbar's on-device model can call functions that plugins offer, so a request like "create an
issue for the crash I copied" can use your plugin. A tool is a typed function with a
description; the model sees a short list of tools that fit the request, calls one with input
that matches its schema, and Spellbar's capability broker checks the call like any other.

## Declaring tools

```json
{
  "capabilities": { "ai.tools": true, "network": ["api.example.com"] },
  "tools": [
    { "name": "create-issue", "title": "Create issue", "confirm": true }
  ]
}
```

Each tool is a module, `src/tools/<name>.ts`, that exports its description, an input schema
and the function.

- **Capabilities still apply.** A tool can only do what its plugin's other capabilities allow;
  `ai.tools` only lets the plugin offer tools.
- **`confirm`** shows the user a card with what the tool is about to do, and waits for
  approval. Use it for anything that changes data, sends something or costs money.
- **Every call is logged** in the privacy dashboard, with the tool, the plugin and the
  outcome.

## Writing good tools

- One clear job per tool, with a title and description the model can tell apart from others.
- Small inputs with descriptions per field; validate them anyway.
- Return short, structured results; the model's context is small.

Follow the [roadmap](../../../ROADMAP.md) for when tools ship.
