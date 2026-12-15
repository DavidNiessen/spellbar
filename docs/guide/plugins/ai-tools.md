# AI tools

Spellbar's AI model can call functions that plugins offer, so a request in AI Chat like
"create an issue for the crash I copied" can use your plugin. The model is the on-device one
unless the user picked a provider in Settings › AI. A tool is a typed function with a
description; the model calls it with input that matches its schema, and Spellbar's capability
broker checks the call like any other.

Start with the template:

```sh
spellbar-plugin create my-tools --template ai-tool
```

## Declaring tools

```json
{
  "capabilities": { "ai.tools": true, "network": ["api.example.com"] },
  "tools": [
    {
      "name": "create-issue",
      "title": "Create Issue",
      "description": "Creates an issue in the user's tracker. Use it when the user asks to file a bug.",
      "input": {
        "type": "object",
        "properties": {
          "title": { "type": "string", "description": "A one-line summary" },
          "body": { "type": "string", "description": "What happened, in Markdown" }
        },
        "required": ["title"]
      },
      "capabilities": ["network"],
      "approval": "ask"
    }
  ]
}
```

| Field | Meaning |
| --- | --- |
| `name` | Unique among the plugin's tools; the module is `src/tools/<name>.ts`. |
| `title` | Shown on the tool's card in chat and in Settings › AI › Tools. |
| `description` | What the tool does and when to use it, for the model. Required. |
| `input` | JSON Schema of the input, an object. Left out, the tool takes no input. |
| `capabilities` | The plugin's capabilities the tool uses (`network`, `clipboard`…). |
| `approval` | `ask` (every call), `ask-once` (the first call in each chat, the default) or `allow` (for tools that only read harmless data). The user can change it. |

Each tool is a module that exports the function:

```ts
import { defineTool } from "@spellbar/api";

export default defineTool<{ title: string; body?: string }>({
  async run({ title, body }) {
    const issue = await createIssue(title, body ?? "");
    return { url: issue.url }; // any JSON value, or a string
  },
});
```

- **The model sees** the description and schema under a name made of the last part of the
  plugin's ID and the tool's name (`issues_create_issue`). Arguments are checked against the
  schema before the tool runs; a mismatch goes back to the model as an error, as does an
  `Error` the tool throws.
- **Capabilities still apply.** A tool runs without UI, gets only `ai.tools` and the
  capabilities it lists, and can never ask for a capability itself. `ai.tools` only lets the
  plugin offer tools.
- **Approval.** A call that asks shows a card in the chat with the arguments and Allow Once,
  Always Allow and Don't Allow. When `ai.tools` or a listed capability has not been approved
  yet, the card asks for it too.
- **Every call is logged** in the privacy dashboard, with the tool, the plugin and the
  outcome.

## Writing good tools

- One clear job per tool, with a title and description the model can tell apart from others.
- Small inputs with descriptions per field; validate them anyway.
- Return short, structured results; results longer than 12,000 characters are cut.
- Test `run` like any function: the template comes with a Vitest test.
