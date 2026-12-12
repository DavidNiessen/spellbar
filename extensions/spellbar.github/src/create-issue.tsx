// "Create Issue": a form for a new issue in one of the user's repositories.
import {
  Action,
  ActionPanel,
  closeBar,
  Form,
  type FormValues,
  open,
  showHud,
  usePromise,
} from "@spellbar/api";
import { createIssue, repositories } from "./github";

/** Checks the form; returns errors by field, or null when it can be sent. */
export function validate(values: FormValues): Record<string, string> | null {
  const errors: Record<string, string> = {};
  if (typeof values.repository !== "string" || !values.repository.includes("/")) {
    errors.repository = "Choose a repository";
  }
  if (typeof values.title !== "string" || values.title.trim() === "") {
    errors.title = "An issue needs a title";
  } else if (values.title.length > 256) {
    errors.title = "Titles stay under 256 characters";
  }
  return Object.keys(errors).length > 0 ? errors : null;
}

export default function CreateIssue() {
  // The first page of repositories, most recently pushed first, is what people pick from.
  const { data: repos = [], isLoading } = usePromise(repositories, ["all", 1]);
  const writable = repos.filter((repository) => !repository.archived);

  const submit = async (values: FormValues) => {
    const errors = validate(values);
    if (errors) return { errors };
    const repository = String(values.repository);
    try {
      const issue = await createIssue(
        repository,
        String(values.title).trim(),
        String(values.body ?? "").trim(),
      );
      if (values.openAfter === true) await open(issue.html_url);
      await showHud(`Created ${repository}#${issue.number}`);
      await closeBar();
      return null;
    } catch (failure) {
      return { message: (failure as Error).message };
    }
  };

  return (
    <Form
      isLoading={isLoading}
      navigationTitle="Create Issue"
      actions={
        <ActionPanel>
          <Action.SubmitForm title="Create Issue" onSubmit={submit} />
        </ActionPanel>
      }
    >
      <Form.Dropdown id="repository" title="Repository" placeholder="Choose a repository" required>
        {writable.map((repository) => (
          <Form.Dropdown.Item
            key={repository.id}
            value={repository.full_name}
            title={repository.full_name}
          />
        ))}
      </Form.Dropdown>
      <Form.TextField id="title" title="Title" placeholder="Something is broken" required />
      <Form.TextArea
        id="body"
        title="Description"
        placeholder="What happened, what you expected, and how to reproduce it (Markdown)"
      />
      <Form.Separator />
      <Form.Checkbox id="openAfter" label="Open the issue in the browser" defaultValue={false} />
    </Form>
  );
}
