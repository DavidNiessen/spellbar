import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { clipboard, showHud, showToast, updateCommandMetadata } from "./api";
import { Action, ActionPanel, Detail, Form, List } from "./components";
import { useFetch, useLocalStorage } from "./hooks";
import { useNavigation } from "./runtime";
import { cleanup, render, run } from "./testing";

afterEach(cleanup);

function Todos() {
  const { value = "[]", setValue } = useLocalStorage<string>("todos", "[]");
  const todos = JSON.parse(value) as string[];
  const { push } = useNavigation();
  return (
    <List searchBarPlaceholder="Filter">
      {todos.map((todo) => (
        <List.Item
          key={todo}
          id={todo}
          title={todo}
          actions={
            <ActionPanel>
              <Action.Copy content={todo} />
              <Action
                title="Done"
                onAction={async () => {
                  await setValue(JSON.stringify(todos.filter((other) => other !== todo)));
                  await showToast({ style: "success", title: `Finished ${todo}` });
                }}
              />
              <Action title="Show" onAction={() => push(<Detail markdown={`# ${todo}`} />)} />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}

function Create() {
  const [saved, setSaved] = useState<string | null>(null);
  if (saved) return <Detail markdown={`Saved ${saved}`} />;
  return (
    <Form
      actions={
        <ActionPanel>
          <Action.SubmitForm
            onSubmit={(values) => {
              if (!values.title) return { errors: { title: "Required" } };
              setSaved(String(values.title));
              return undefined;
            }}
          />
        </ActionPanel>
      }
    >
      <Form.TextField id="title" title="Title" />
    </Form>
  );
}

function Repos() {
  const { data, isLoading } = useFetch<{ name: string }[]>("https://api.example.com/repos");
  return (
    <List isLoading={isLoading}>
      {(data ?? []).map((repo) => (
        <List.Item key={repo.name} title={repo.name} />
      ))}
    </List>
  );
}

describe("render", () => {
  it("renders with stored data and runs actions", async () => {
    const { view, host } = await render(Todos, { storage: { todos: '["milk","eggs"]' } });
    expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["milk", "eggs"]);
    await view.action("Done", { item: "milk" });
    expect(view.findAll("list-item").map((row) => row.props.title)).toEqual(["eggs"]);
    expect(host.storage.get("todos")).toBe('["eggs"]');
    expect(host.toasts.at(-1)).toMatchObject({ style: "success", title: "Finished milk" });
    await view.action("Copy to Clipboard", { item: "eggs" });
    expect(host.clipboard).toBe("eggs");
  });

  it("follows navigation and snapshots without handler numbers", async () => {
    const { view, host } = await render(Todos, { storage: { todos: '["milk"]' } });
    await view.action("Show");
    expect(host.views).toHaveLength(2);
    expect(host.top?.tree).toMatchObject({ type: "detail", props: { markdown: "# milk" } });
    const action = view.find("action", { title: "Done" });
    expect(view.toJSON().children[0]?.children[0]?.children[0]?.children[0]).toBeDefined();
    expect(JSON.stringify(view.toJSON())).toContain('"onAction":"[handler]"');
    expect(typeof action?.props.onAction).toBe("number");
  });

  it("submits forms and keeps their errors", async () => {
    const { view } = await render(Create);
    await view.submit({ title: "" });
    expect(view.rejection).toEqual({ errors: { title: "Required" } });
    await view.submit({ title: "Report" });
    expect(view.tree).toMatchObject({ type: "detail", props: { markdown: "Saved Report" } });
  });

  it("answers fetch with the mock and refuses what the test denies", async () => {
    const { view, host } = await render(Repos, {
      fetch: (request) => ({ body: [{ name: request.url.endsWith("/repos") ? "spellbar" : "?" }] }),
    });
    expect(view.find("list-item")?.props.title).toBe("spellbar");
    expect(host.requests[0]?.method).toBe("GET");

    const refused = run(
      async () => {
        await clipboard.copy("secret");
      },
      { deny: ["clipboard.copy"] },
    );
    await expect(refused).rejects.toMatchObject({ code: "PermissionDenied" });
  });
});

describe("run", () => {
  it("records what a command without a view asked for", async () => {
    const host = await run(
      async ({ arguments: args }) => {
        await clipboard.copy(`Hello, ${args.name}!`);
        await showHud("Copied");
        await updateCommandMetadata({ subtitle: "3 open" });
      },
      { arguments: { name: "Ada" } },
    );
    expect(host.clipboard).toBe("Hello, Ada!");
    expect(host.huds).toEqual(["Copied"]);
    expect(host.subtitle).toBe("3 open");
  });
});
