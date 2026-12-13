/**
 * AI tools (AI-5): typed functions the model may call.
 *
 * A tool is declared in `spellbar.json` under `tools` (name, title, description, the JSON
 * Schema of its `input`, the capabilities it uses and its default approval) and implemented
 * in `src/tools/<name>.ts`, whose default export is `defineTool(…)`. Spellbar checks the
 * model's arguments against the schema before the tool runs, asks the user when the tool's
 * approval says so, and gives the model what `run` returns: a string, or any JSON value.
 */

/** A JSON value a tool may return. */
export type ToolResult =
  | string
  | number
  | boolean
  | null
  | ToolResult[]
  | { [key: string]: ToolResult | undefined };

/** What `defineTool` takes. */
export interface ToolDefinition<Input> {
  /**
   * Runs the tool with the model's arguments, already checked against the manifest's
   * `input` schema. Throw an `Error` to tell the model what went wrong.
   */
  run(input: Input): ToolResult | undefined | Promise<ToolResult | undefined>;
}

/** A tool, as the module's default export. */
export type Tool<Input> = ((input: Input) => Promise<ToolResult | null>) & {
  readonly spellbarTool: true;
};

/**
 * Defines the tool a module exports:
 *
 * ```ts
 * export default defineTool<{ title: string }>({
 *   async run({ title }) {
 *     const issue = await createIssue(title);
 *     return { url: issue.url };
 *   },
 * });
 * ```
 */
export function defineTool<Input = Record<string, unknown>>(
  definition: ToolDefinition<Input>,
): Tool<Input> {
  if (typeof definition?.run !== "function") {
    throw new TypeError("defineTool needs a run function");
  }
  const tool = async (input: Input) => {
    const result = await definition.run(input);
    return result === undefined ? null : result;
  };
  return Object.assign(tool, { spellbarTool: true as const });
}
