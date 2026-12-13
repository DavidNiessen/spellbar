import { cleanup, render, settle } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import AskAi from "./ask-ai";

afterEach(cleanup);

test("streams the answer into the detail view", async () => {
  const { view, host } = await render(AskAi, {
    arguments: { question: "What is a launcher?" },
    ai: () => ["A launcher ", "opens things ", "fast."],
  });
  await settle(10);
  expect(view.find("detail")?.props).toMatchObject({
    markdown: "A launcher opens things fast.",
    isLoading: false,
  });
  expect(host.connections.prompts).toEqual(["What is a launcher?"]);
});

test("says when the model cannot answer", async () => {
  const { view } = await render(AskAi, { arguments: { question: "Hello?" } });
  await settle(10);
  expect(String(view.find("detail")?.props.markdown)).toContain("AI is turned off");
});
