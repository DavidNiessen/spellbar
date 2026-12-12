// The form that creates an issue, shared by "Create Issue" and the list's action.
import {
  Action,
  ActionPanel,
  Form,
  type FormValues,
  getPreferenceValues,
  showToast,
  Toast,
  useNavigation,
} from "@glinto/api";
import { addIssue, LABELS } from "./store";

export function IssueForm({ onCreate }: { onCreate?: () => void }) {
  const { pop } = useNavigation();
  const { author } = getPreferenceValues<{ author: string }>();

  async function submit(values: FormValues) {
    const title = String(values.title ?? "").trim();
    if (title.length < 4) {
      return { errors: { title: "Give the issue a title of at least four characters" } };
    }
    const toast = await showToast({ style: Toast.Style.Animated, title: "Creating issue…" });
    const issue = await addIssue({
      title,
      body: String(values.body ?? ""),
      author,
      labels: [values.label, values.urgent ? "urgent" : ""].map(String).filter(Boolean),
      priority: values.urgent ? "high" : ((values.priority as "low" | "normal") ?? "normal"),
    });
    toast.style = Toast.Style.Success;
    toast.title = `Created issue #${issue.number}`;
    onCreate?.();
    if (onCreate) pop();
    return undefined;
  }

  return (
    <Form
      navigationTitle="New Issue"
      description={`Opened by ${author}. Kept in the plugin's own storage.`}
      actions={
        <ActionPanel>
          <Action.SubmitForm title="Create Issue" onSubmit={submit} />
        </ActionPanel>
      }
    >
      <Form.TextField id="title" title="Title" placeholder="What is wrong?" required />
      <Form.TextArea id="body" title="Description" placeholder="Steps, expected, actual" />
      <Form.Separator />
      <Form.Dropdown id="label" title="Label" defaultValue="bug">
        <Form.Dropdown.Section title="Kind">
          {LABELS.slice(0, 3).map((label) => (
            <Form.Dropdown.Item key={label} value={label} title={label} />
          ))}
        </Form.Dropdown.Section>
        <Form.Dropdown.Section title="Area">
          {LABELS.slice(3).map((label) => (
            <Form.Dropdown.Item key={label} value={label} title={label} />
          ))}
        </Form.Dropdown.Section>
      </Form.Dropdown>
      <Form.Dropdown id="priority" title="Priority" defaultValue="normal">
        <Form.Dropdown.Item value="low" title="Low" />
        <Form.Dropdown.Item value="normal" title="Normal" />
      </Form.Dropdown>
      <Form.Checkbox id="urgent" title="Urgency" label="Needs attention today" />
      <Form.Description text="Press ⌘↵ to create the issue." />
    </Form>
  );
}
