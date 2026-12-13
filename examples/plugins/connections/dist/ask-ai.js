// Built from src/ by @spellbar/cli; do not edit.

// src/ask-ai.tsx
import { Action, ActionPanel, Detail, useAI } from "@spellbar/api";
import { jsx, jsxs } from "react/jsx-runtime";
function AskAi({
  arguments: { question = "" }
}) {
  const { data, isLoading, error, revalidate } = useAI(question, {
    system: "Answer briefly, in Markdown."
  });
  const markdown = error ? `**The model could not answer.** ${error.message}` : data || "…";
  return /* @__PURE__ */ jsx(
    Detail,
    {
      navigationTitle: question,
      isLoading,
      markdown,
      actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
        /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Answer", content: data }),
        /* @__PURE__ */ jsx(Action, { title: "Ask Again", onAction: revalidate })
      ] })
    }
  );
}
export {
  AskAi as default
};
