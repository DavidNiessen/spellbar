# Components

A view command's default export is a React component that renders one of the views below. The
bar draws them with its own components, so they follow the user's theme, keyboard and screen
reader without any work from you. Every prop is in the [API reference](https://davidniessen.github.io/spellbar/docs/api/).

## List

A searchable list with sections, rows, accessories and an optional detail pane.

```tsx
import { Action, ActionPanel, Icon, List } from "@spellbar/api";

export default function Repositories() {
  return (
    <List searchBarPlaceholder="Search repositories" isShowingDetail>
      <List.Section title="Pinned">
        <List.Item
          id="spellbar"
          title="spellbar"
          subtitle="Rust"
          accessories={[{ tag: "public" }, { text: "★ 1.2k" }]}
          detail={<List.Item.Detail markdown="A fast, local-first launcher." />}
          actions={
            <ActionPanel>
              <Action.OpenUrl url="https://github.com" />
              <Action.Copy title="Copy Name" content="spellbar" />
            </ActionPanel>
          }
        />
      </List.Section>
      <List.EmptyView title="No repositories" />
    </List>
  );
}
```

- The bar filters rows by their title and keywords as the user types. Handle
  `onSearchTextChange` to search yourself; filtering then turns off unless you set
  `filtering`.
- Accessories at the end of a row are `{ text }`, `{ tag }`, `{ date }` or `{ icon }`, each
  with an optional `tooltip`.
- `List.Dropdown` as `searchBarAccessory` adds a filter menu to the search field.
- `onSelectionChange(id)` reports the selected row.
- `pagination={{ hasMore, onLoadMore, pageSize }}` loads more rows as the user scrolls to the
  end; set `isLoading` while a page loads.

## Grid

The same as List, with tiles of images, icons or colors: `Grid`, `Grid.Section`,
`Grid.Item` whose `content` is an emoji or short text, `{ icon }` or `{ color }`, and
`columns` (2 to 12 tiles per row).

## Detail

A full view of Markdown (headings, code, tables, images) with a metadata side panel:
`Detail.Metadata` with `Label`, `Link`, `TagList` and `Separator`.

## Form

```tsx
import { Action, ActionPanel, Form, showToast } from "@spellbar/api";

export default function NewIssue() {
  return (
    <Form
      actions={
        <ActionPanel>
          <Action.SubmitForm
            title="Create Issue"
            onSubmit={async (values) => {
              if (!String(values.title).trim()) return { errors: { title: "Give it a title" } };
              await showToast({ title: "Issue created", style: "success" });
            }}
          />
        </ActionPanel>
      }
    >
      <Form.TextField id="title" title="Title" required />
      <Form.TextArea id="body" title="Description" />
      <Form.Dropdown id="label" title="Label" defaultValue="bug">
        <Form.Dropdown.Item value="bug" title="Bug" />
        <Form.Dropdown.Item value="idea" title="Idea" />
      </Form.Dropdown>
      <Form.DatePicker id="due" title="Due" />
    </Form>
  );
}
```

Fields: `TextField`, `PasswordField`, `TextArea` (`monospace` for code), `Checkbox`,
`Dropdown`, `DatePicker` (a day, or a day and time), `TagPicker`, `FilePicker` (files or
folders, one or several), `Description` and `Separator`.

- The bar keeps what the user typed when the form renders again, for example after data
  loaded.
- The first action submits (⌘↵, or ↵ in a single-line field) after the bar checked required
  fields. Values arrive keyed by field `id`: strings, booleans, a `Date` or `null`, and
  lists of strings for tag and file pickers.
- Return `{ errors: { field: "message" }, message }` from `onSubmit` to reject input: the
  bar shows each error under its field and moves focus to the first.

## Actions

`ActionPanel` holds a row's or view's actions, in `ActionPanel.Section`s and
`ActionPanel.Submenu`s. The first runs on ↵, the second on ⌘↵.

`Action` takes a `title`, an `onAction`, an optional `icon`, `shortcut` and
`style: "destructive"`. Presets do the common things with the standard shortcuts:
`Action.Copy`, `Action.Paste`, `Action.Open`, `Action.OpenUrl`, `Action.Reveal`,
`Action.Push` (opens another view), `Action.Pop` and `Action.SubmitForm`. Copying and
pasting through an action is the user's own doing and needs no capability.

## Navigation

`Action.Push` with a `target`, or `useNavigation().push(<View />)`, opens another view on
the bar; Esc or `pop()` comes back.

## Tray

A `tray` command renders a `Tray` with `Tray.Item`, `Tray.Section` and `Tray.Submenu`:
a title and icon in the menu bar or notification area, and a menu. It renders again on its
interval.

## Icons

`icon` props take an image path in the plugin folder or an emoji, `{ glyph }` for an icon of
Spellbar's own set, or `{ color }` for a swatch.
