import { type ReactNode, useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { type Bridge, installBridge } from "./bridge";
import {
  Action,
  ActionPanel,
  Detail,
  dateValue,
  Form,
  type FormValues,
  Grid,
  List,
  parseDateValue,
} from "./components";
import { usePromise } from "./hooks";
import { openViews, renderer, useNavigation } from "./runtime";

interface Call {
  method: string;
  params: Record<string, unknown>;
}

class FakeBridge implements Bridge {
  calls: Call[] = [];
  updates: { view: number; tree: Node }[] = [];
  answers: Record<string, unknown> = {};

  callSync(method: string, params: object): unknown {
    this.calls.push({ method, params: params as Record<string, unknown> });
    const answer = this.answers[method];
    if (answer instanceof Error) throw answer;
    return answer ?? null;
  }
  async callAsync(method: string, params: object): Promise<unknown> {
    return this.callSync(method, params);
  }
  update(view: number, json: string): void {
    this.updates.push({ view, tree: JSON.parse(json) });
  }
  setRenderer(): void {}
}

interface Node {
  type: string;
  props: Record<string, unknown>;
  children: Node[];
}

let fake: FakeBridge;

beforeEach(() => {
  fake = new FakeBridge();
  installBridge(fake);
});

afterEach(() => {
  for (const view of openViews()) renderer.release(view);
  installBridge(undefined);
});

/** Waits for timers and promises the view scheduled. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

function mount(component: () => ReactNode): { view: number; tree(): Node } {
  const view = renderer.mount(component, {});
  return {
    view,
    tree: () => JSON.parse(renderer.snapshot(view) ?? "null") as Node,
  };
}

const find = (node: Node, type: string): Node[] =>
  (node.type === type ? [node] : []).concat(node.children.flatMap((child) => find(child, type)));

function Counter() {
  const [count, setCount] = useState(0);
  return (
    <Detail
      markdown={`count ${count}`}
      actions={
        <ActionPanel>
          <Action title="Add" onAction={() => setCount(count + 1)} />
        </ActionPanel>
      }
    />
  );
}

function Later() {
  const [text, setText] = useState("loading");
  useEffect(() => {
    setText("ready");
  }, []);
  return <Detail markdown={text} />;
}

let resolve: (value: string[]) => void = () => {};
const load = () => new Promise<string[]>((done) => (resolve = done));

function Names() {
  const { data, isLoading } = usePromise(load);
  return (
    <List isLoading={isLoading}>
      {data?.map((name) => (
        <List.Item key={name} id={name} title={name} />
      ))}
    </List>
  );
}

function Parent() {
  const { pop } = useNavigation();
  return (
    <List>
      <List.Item
        title="Open"
        actions={
          <ActionPanel>
            <Action.Push title="Show" target={<Detail markdown="child" />} />
            <Action title="Back" onAction={pop} />
          </ActionPanel>
        }
      />
    </List>
  );
}

function Broken(): ReactNode {
  throw new Error("kaput");
}

let cleaned = false;

function Ticking() {
  useEffect(() => {
    const timer = setInterval(() => {}, 1000);
    return () => {
      clearInterval(timer);
      cleaned = true;
    };
  }, []);
  return <Detail markdown="tick" />;
}

describe("the renderer", () => {
  it("serialises host elements with props, slots and handler numbers", () => {
    const { tree } = mount(() => (
      <List searchBarPlaceholder="Search fruit" isShowingDetail>
        <List.Section title="Fruit">
          <List.Item
            id="apple"
            title="Apple"
            subtitle="Red"
            icon="🍎"
            accessories={[{ tag: "new" }, { text: "3" }]}
            detail={<List.Item.Detail markdown="# Apple" />}
            actions={
              <ActionPanel>
                <Action title="Eat" onAction={() => {}} />
                <Action.Copy content="apple" />
              </ActionPanel>
            }
          />
        </List.Section>
      </List>
    ));
    const list = tree();
    expect(list.type).toBe("list");
    expect(list.props).toEqual({
      searchBarPlaceholder: "Search fruit",
      isShowingDetail: true,
      filtering: true,
    });
    const [item] = find(list, "list-item");
    expect(item?.props).toEqual({
      id: "apple",
      title: "Apple",
      subtitle: "Red",
      icon: "🍎",
      accessories: [{ tag: "new" }, { text: "3" }],
    });
    const slots = item?.children.map((child) => [child.type, child.props.name]);
    expect(slots).toEqual([
      ["slot", "actions"],
      ["slot", "detail"],
    ]);
    const actions = find(list, "action");
    expect(actions.map((action) => action.props.kind)).toEqual(["custom", "copy"]);
    expect(typeof actions[0]?.props.onAction).toBe("number");
    expect(actions[1]?.props).toEqual({
      kind: "copy",
      title: "Copy to Clipboard",
      content: "apple",
    });
  });

  it("lists that search themselves do not filter", () => {
    const { tree } = mount(() => <List onSearchTextChange={() => {}} />);
    expect(tree().props.filtering).toBe(false);
    expect(typeof tree().props.onSearchTextChange).toBe("number");
  });

  it("runs callbacks, sends updates and keeps handler numbers stable", async () => {
    const { view, tree } = mount(Counter);
    const first = tree();
    const handler = find(first, "action")[0]?.props.onAction as number;
    await renderer.invoke(view, handler, []);
    expect(fake.updates).toHaveLength(1);
    const updated = fake.updates[0]?.tree as Node;
    expect(updated.props.markdown).toBe("count 1");
    expect(find(updated, "action")[0]?.props.onAction).toBe(handler);
    await renderer.invoke(view, handler, []);
    expect(fake.updates[1]?.tree.props.markdown).toBe("count 2");
  });

  it("does not send updates before the view is announced", async () => {
    const view = renderer.mount(Later, {});
    await settle();
    expect(fake.updates).toHaveLength(0);
    expect(JSON.parse(renderer.snapshot(view) ?? "null").props.markdown).toBe("ready");
  });

  it("loads data with usePromise and updates the view", async () => {
    const { view } = mount(Names);
    expect(JSON.parse(renderer.snapshot(view) ?? "").props.isLoading).toBe(true);
    resolve(["Ada", "Grace"]);
    await settle();
    const last = fake.updates.at(-1)?.tree as Node;
    expect(last.props.isLoading).toBe(false);
    expect(find(last, "list-item").map((item) => item.props.title)).toEqual(["Ada", "Grace"]);
  });

  it("passes arguments to callbacks", async () => {
    const seen: string[] = [];
    const { view, tree } = mount(() => <List onSearchTextChange={(text) => seen.push(text)} />);
    await renderer.invoke(view, tree().props.onSearchTextChange as number, ["kiwi"]);
    expect(seen).toEqual(["kiwi"]);
  });

  it("rejects unknown handlers", async () => {
    const { view } = mount(() => <Detail markdown="x" />);
    await expect(renderer.invoke(view, 9999, [])).rejects.toThrow("no longer available");
  });

  it("pushes and pops views through the app", async () => {
    const { view, tree } = mount(Parent);
    const [push, back] = find(tree(), "action");
    await renderer.invoke(view, push?.props.onAction as number, []);
    const pushed = fake.calls.find((call) => call.method === "navigation.push");
    expect(pushed).toBeDefined();
    const child = pushed?.params.view as number;
    expect(JSON.parse(pushed?.params.content as string).props.markdown).toBe("child");
    expect(openViews()).toContain(child);
    await renderer.invoke(view, back?.props.onAction as number, []);
    expect(fake.calls.at(-1)?.method).toBe("navigation.pop");
  });

  it("forgets a pushed view the app refused", async () => {
    fake.answers["navigation.push"] = Object.assign(new Error("not now"), { code: "Failed" });
    const { view, tree } = mount(() => (
      <Detail
        markdown="x"
        actions={
          <ActionPanel>
            <Action.Push title="Show" target={<Detail markdown="child" />} />
          </ActionPanel>
        }
      />
    ));
    const before = openViews().length;
    await expect(
      renderer.invoke(view, find(tree(), "action")[0]?.props.onAction as number, []),
    ).rejects.toThrow("not now");
    expect(openViews()).toHaveLength(before);
  });

  it("forms submit values and report rejections", async () => {
    const submitted: unknown[] = [];
    const { view, tree } = mount(() => (
      <Form
        actions={
          <ActionPanel>
            <Action.SubmitForm
              title="Create"
              onSubmit={(values) => {
                submitted.push(values);
                return values.name ? undefined : { errors: { name: "Required" } };
              }}
            />
          </ActionPanel>
        }
      >
        <Form.TextField id="name" title="Name" required />
        <Form.Checkbox id="done" label="Done" defaultValue />
        <Form.Dropdown id="kind" title="Kind">
          <Form.Dropdown.Item value="bug" title="Bug" />
        </Form.Dropdown>
        <Form.Separator />
      </Form>
    ));
    const form = tree();
    expect(form.children.map((child) => child.type)).toEqual([
      "slot",
      "text-field",
      "checkbox",
      "dropdown",
      "separator",
    ]);
    const submit = find(form, "action")[0];
    expect(submit?.props.kind).toBe("submit");
    await renderer.invoke(view, submit?.props.onAction as number, [{ name: "", done: true }]);
    expect(fake.calls.at(-1)).toEqual({
      method: "form.reject",
      params: { errors: { name: "Required" } },
    });
    fake.calls = [];
    await renderer.invoke(view, submit?.props.onAction as number, [{ name: "Ada" }]);
    expect(fake.calls).toEqual([]);
    expect(submitted).toHaveLength(2);
  });

  it("shows an error view when a component throws", async () => {
    const errors: unknown[] = [];
    const original = console.error;
    console.error = (...values: unknown[]) => errors.push(values);
    try {
      const { tree } = mount(Broken);
      await settle();
      expect(tree().type).toBe("detail");
      expect(tree().props.markdown).toContain("kaput");
      expect(errors.length).toBeGreaterThan(0);
    } finally {
      console.error = original;
    }
  });

  it("unmounts released views, which ends their effects", async () => {
    cleaned = false;
    const { view } = mount(Ticking);
    await settle();
    renderer.release(view);
    expect(cleaned).toBe(true);
    expect(openViews()).not.toContain(view);
  });

  it("refuses elements in plain props", () => {
    const original = console.error;
    console.error = () => {};
    try {
      const { tree } = mount(() => (
        <List.Item title="x" accessories={[{ text: (<b />) as unknown as string }]} />
      ));
      expect(tree().props.markdown).toContain("elements must be passed");
    } finally {
      console.error = original;
    }
  });
});

describe("pages and pickers", () => {
  it("lists that load in pages send hasMore and a load handler", async () => {
    const loads: number[] = [];
    const { view, tree } = mount(() => (
      <List
        onSelectionChange={() => {}}
        pagination={{ hasMore: true, onLoadMore: () => loads.push(1), pageSize: 20 }}
      >
        <List.Item title="One" />
      </List>
    ));
    const props = tree().props;
    expect(props.hasMore).toBe(true);
    expect(props.pagination).toBeUndefined();
    expect(props.pageSize).toBeUndefined();
    expect(typeof props.onSelectionChange).toBe("number");
    await renderer.invoke(view, props.onLoadMore as number, []);
    expect(loads).toEqual([1]);

    const grid = mount(() => <Grid pagination={{ hasMore: false, onLoadMore: () => {} }} />);
    expect(grid.tree().props.hasMore).toBe(false);
    expect(typeof grid.tree().props.onLoadMore).toBe("number");
    expect(mount(() => <List />).tree().props.hasMore).toBeUndefined();
  });

  it("date, tag and file pickers serialise and submit typed values", async () => {
    const submitted: FormValues[] = [];
    const due = new Date(2026, 11, 24, 9, 30);
    const { view, tree } = mount(() => (
      <Form
        actions={
          <ActionPanel>
            <Action.SubmitForm onSubmit={(values) => void submitted.push(values)} />
          </ActionPanel>
        }
      >
        <Form.DatePicker id="due" title="Due" defaultValue={due} />
        <Form.DatePicker
          id="at"
          title="At"
          type={Form.DatePicker.Type.DateTime}
          defaultValue={due}
        />
        <Form.TagPicker id="labels" title="Labels" defaultValue={["bug"]}>
          <Form.TagPicker.Item value="bug" title="Bug" />
          <Form.TagPicker.Item value="docs" title="Docs" />
        </Form.TagPicker>
        <Form.FilePicker id="files" title="Files" allowMultipleSelection canChooseDirectories />
      </Form>
    ));
    const form = tree();
    const [day, time] = find(form, "date-picker");
    expect(day?.props).toEqual({
      id: "due",
      title: "Due",
      type: "date",
      defaultValue: "2026-12-24",
    });
    expect(time?.props.defaultValue).toBe("2026-12-24T09:30");
    const [tags] = find(form, "tag-picker");
    expect(tags?.props.defaultValue).toEqual(["bug"]);
    expect(find(form, "dropdown-item").map((item) => item.props.value)).toEqual(["bug", "docs"]);
    expect(find(form, "file-picker")[0]?.props).toEqual({
      id: "files",
      title: "Files",
      allowMultipleSelection: true,
      canChooseDirectories: true,
    });

    const submit = find(form, "action")[0]?.props.onAction as number;
    await renderer.invoke(view, submit, [
      { due: "2027-01-02", at: "", labels: ["docs"], files: ["/home/ada/notes.md"] },
    ]);
    const values = submitted[0] ?? {};
    expect(values.due).toEqual(new Date(2027, 0, 2));
    expect(values.at).toBeNull();
    expect(values.labels).toEqual(["docs"]);
    expect(values.files).toEqual(["/home/ada/notes.md"]);
  });

  it("formats and parses date values in local time", () => {
    expect(dateValue(null, "date")).toBe("");
    expect(dateValue(new Date(2026, 0, 5, 7, 4), "dateTime")).toBe("2026-01-05T07:04");
    expect(parseDateValue("2026-01-05T07:04")).toEqual(new Date(2026, 0, 5, 7, 4));
    expect(parseDateValue("tomorrow")).toBeNull();
  });
});
