// "Ask the Model": the answer streams into a detail view as the model writes it.
import { Action, ActionPanel, Detail, useAI } from "@spellbar/api";

export default function AskAi({
  arguments: { question = "" },
}: {
  arguments: { question?: string };
}) {
  const { data, isLoading, error, revalidate } = useAI(question, {
    system: "Answer briefly, in Markdown.",
  });
  const markdown = error ? `**The model could not answer.** ${error.message}` : data || "…";
  return (
    <Detail
      navigationTitle={question}
      isLoading={isLoading}
      markdown={markdown}
      actions={
        <ActionPanel>
          <Action.Copy title="Copy Answer" content={data} />
          <Action title="Ask Again" onAction={revalidate} />
        </ActionPanel>
      }
    />
  );
}
