/**
 * The components of plugin views. Each renders host elements that the app turns into the
 * view protocol, so plugin views look and behave like built-in ones.
 *
 * Element props (`actions`, `detail`, `metadata`, `searchBarAccessory`) are rendered as
 * children of a `slot` element named after the prop, so components inside them can use hooks
 * and context like any other.
 */

import { createElement, type ReactElement, type ReactNode } from "react";
import { callSync } from "./bridge";
import { useNavigation } from "./runtime";

/**
 * An icon: an emoji, an image inside the plugin folder (`"assets/logo.png"`), a glyph of
 * Glinto's icon set or a color swatch.
 */
export type Icon = string | { glyph: string } | { color: string };

/** Extra information at the end of a row. */
export type Accessory =
  | { text: string; tooltip?: string }
  | { tag: string; tooltip?: string }
  | { date: Date; tooltip?: string }
  | { icon: string; tooltip?: string };

/** A key chord in Glinto's notation: `"mod+shift+c"`; `mod` is ⌘ on macOS, Ctrl elsewhere. */
export type Shortcut = string;

type Children = ReactNode;

function slot(name: string, content: ReactNode): ReactNode {
  return content === undefined || content === null || content === false
    ? null
    : createElement("slot", { name }, content);
}

function host(type: string, props: object, ...children: ReactNode[]): ReactElement {
  return createElement(type, props, ...children);
}

function dateText(date: Date): string {
  const months = [
    "Jan",
    "Feb",
    "Mar",
    "Apr",
    "May",
    "Jun",
    "Jul",
    "Aug",
    "Sep",
    "Oct",
    "Nov",
    "Dec",
  ];
  const now = new Date();
  const day = `${months[date.getMonth()]} ${date.getDate()}`;
  return date.getFullYear() === now.getFullYear() ? day : `${day}, ${date.getFullYear()}`;
}

function accessories(list: Accessory[] | undefined): object[] | undefined {
  return list?.map((accessory) => {
    if ("date" in accessory) return { text: dateText(accessory.date) };
    if ("icon" in accessory) return { text: accessory.icon };
    if ("tag" in accessory) return { tag: accessory.tag };
    return { text: accessory.text };
  });
}

// ---------------------------------------------------------------------------------------
// Actions

/** Props shared by every action. */
export interface ActionBaseProps {
  /** Label in the action panel. */
  title: string;
  /** Icon in the action panel. */
  icon?: Icon;
  /** Default shortcut. The first action runs on ↵ and the second on ⌘↵ anyway. */
  shortcut?: Shortcut;
  /** `destructive` actions are shown in red. */
  style?: "regular" | "destructive";
}

/** An action that runs a function of the plugin. */
export interface ActionProps extends ActionBaseProps {
  onAction?: () => unknown;
}

function actionElement(
  kind: string,
  props: Partial<ActionBaseProps> & Record<string, unknown>,
): ReactElement {
  const { title, icon, shortcut, style, ...rest } = props;
  return host("action", { kind, title, icon, shortcut, style, ...rest });
}

/** Copies text; needs no capability, since the user picks it. */
export interface CopyProps extends Partial<ActionBaseProps> {
  content: string | number;
}

/** Pastes text into the app the user worked in before the bar opened. */
export interface PasteProps extends Partial<ActionBaseProps> {
  content: string | number;
}

/** Opens a web or mail link in the default browser. */
export interface OpenUrlProps extends Partial<ActionBaseProps> {
  url: string;
}

/** Opens a link, or a file or folder (which needs the `fs.read` capability for it). */
export interface OpenProps extends ActionBaseProps {
  target: string;
}

/** Shows a file or folder in the file manager (needs the `fs.read` capability for it). */
export interface RevealProps extends Partial<ActionBaseProps> {
  path: string;
}

/** Shows another view on top of this one. */
export interface PushProps extends ActionBaseProps {
  target: ReactNode;
  onPush?: () => void;
}

/** What a form's submit handler gets: the values by field ID. */
export type FormValues = Record<string, string | boolean>;

/** What a submit handler may answer to reject the values. */
export interface FormRejection {
  /** A message per field ID, shown under the fields. */
  errors?: Record<string, string>;
  /** A message about the whole form. */
  message?: string;
}

/** Submits a form; must be the form's first action. */
export interface SubmitFormProps extends Partial<ActionBaseProps> {
  /** Answers with a {@link FormRejection} to keep the form open with errors. */
  onSubmit: (values: FormValues) => unknown;
}

function Copy({ content, title = "Copy to Clipboard", ...props }: CopyProps): ReactElement {
  return actionElement("copy", { title, ...props, content: String(content) });
}

function Paste({ content, title = "Paste", ...props }: PasteProps): ReactElement {
  return actionElement("paste", { title, ...props, content: String(content) });
}

function OpenUrl({ url, title = "Open in Browser", ...props }: OpenUrlProps): ReactElement {
  return actionElement("openUrl", { title, ...props, url });
}

function Open({ target, ...props }: OpenProps): ReactElement {
  return actionElement("open", { ...props, target });
}

function Reveal({ path, title = "Show in File Manager", ...props }: RevealProps): ReactElement {
  return actionElement("reveal", { title, ...props, path });
}

function Push({ target, onPush, ...props }: PushProps): ReactElement {
  const navigation = useNavigation();
  return actionElement("custom", {
    ...props,
    onAction: () => {
      navigation.push(target);
      onPush?.();
    },
  });
}

function Pop({ title = "Go Back", ...props }: Partial<ActionBaseProps>): ReactElement {
  const navigation = useNavigation();
  return actionElement("custom", { title, ...props, onAction: () => navigation.pop() });
}

function SubmitForm({ title = "Submit", onSubmit, ...props }: SubmitFormProps): ReactElement {
  return actionElement("submit", {
    title,
    ...props,
    onAction: async (values: FormValues) => {
      const answer = (await onSubmit(values ?? {})) as FormRejection | undefined | null;
      if (answer && typeof answer === "object" && (answer.errors || answer.message)) {
        callSync("form.reject", {
          errors: answer.errors ?? {},
          ...(answer.message ? { message: answer.message } : {}),
        });
      }
    },
  });
}

function ActionComponent({ onAction, ...props }: ActionProps): ReactElement {
  return actionElement("custom", { ...props, onAction });
}

/** An action of a row or view, with the presets as properties. */
export const Action = Object.assign(ActionComponent, {
  Copy,
  Paste,
  OpenUrl,
  Open,
  Reveal,
  Push,
  Pop,
  SubmitForm,
});

/** The actions of a row or view; the first runs on ↵ and the second on ⌘↵. */
export interface ActionPanelProps {
  title?: string;
  children?: Children;
}

/** A titled group of actions. */
export interface ActionPanelSectionProps {
  title?: string;
  children?: Children;
}

function ActionPanelComponent({ title, children }: ActionPanelProps): ReactElement {
  return host("action-panel", { title }, children);
}

function ActionPanelSection({ title, children }: ActionPanelSectionProps): ReactElement {
  return host("action-panel-section", { title }, children);
}

export const ActionPanel = Object.assign(ActionPanelComponent, { Section: ActionPanelSection });

// ---------------------------------------------------------------------------------------
// Metadata

export interface MetadataLabelProps {
  title: string;
  text?: string;
  icon?: Icon;
}

export interface MetadataLinkProps {
  title: string;
  text: string;
  target: string;
}

export interface MetadataTagListProps {
  title: string;
  children?: Children;
}

export interface MetadataTagProps {
  text: string;
  color?: string;
}

function MetadataComponent({ children }: { children?: Children }): ReactElement {
  return host("metadata", {}, children);
}

const Metadata = Object.assign(MetadataComponent, {
  Label: ({ title, text, icon }: MetadataLabelProps) =>
    host("metadata-label", { title, text: text ?? (typeof icon === "string" ? icon : "") }),
  Link: ({ title, text, target }: MetadataLinkProps) =>
    host("metadata-link", { title, text, url: target }),
  TagList: Object.assign(
    ({ title, children }: MetadataTagListProps) => host("metadata-tag-list", { title }, children),
    { Item: ({ text }: MetadataTagProps) => host("metadata-tag", { text }) },
  ),
  Separator: () => host("metadata-separator", {}),
});

// ---------------------------------------------------------------------------------------
// Detail

export interface DetailProps {
  /** The document. */
  markdown?: string;
  navigationTitle?: string;
  isLoading?: boolean;
  /** A `<Detail.Metadata>` side panel. */
  metadata?: ReactNode;
  /** An `<ActionPanel>`. */
  actions?: ReactNode;
}

function DetailComponent({ metadata, actions, ...props }: DetailProps): ReactElement {
  return host("detail", props, slot("metadata", metadata), slot("actions", actions));
}

/** A full Markdown view with optional metadata. */
export const Detail = Object.assign(DetailComponent, { Metadata });

// ---------------------------------------------------------------------------------------
// Dropdowns in the search bar

export interface DropdownItemProps {
  value: string;
  title: string;
  icon?: Icon;
}

export interface DropdownSectionProps {
  title?: string;
  children?: Children;
}

export interface SearchDropdownProps {
  /** Accessible label and tooltip. */
  tooltip: string;
  /** The selected value; the first option when absent. */
  value?: string;
  defaultValue?: string;
  onChange?: (value: string) => void;
  children?: Children;
}

const DropdownItem = ({ value, title }: DropdownItemProps) =>
  host("dropdown-item", { value, title });
const DropdownSection = ({ title, children }: DropdownSectionProps) =>
  host("dropdown-section", { title }, children);

function SearchDropdownComponent({ children, ...props }: SearchDropdownProps): ReactElement {
  return host("search-dropdown", props, children);
}

const SearchDropdown = Object.assign(SearchDropdownComponent, {
  Item: DropdownItem,
  Section: DropdownSection,
});

// ---------------------------------------------------------------------------------------
// List

export interface ListProps {
  navigationTitle?: string;
  searchBarPlaceholder?: string;
  /**
   * Whether the bar filters the rows as the user types. Defaults to `true`, or `false` when
   * the list handles `onSearchTextChange` itself.
   */
  filtering?: boolean;
  isLoading?: boolean;
  /** Shows the selected row's `detail` beside the list. */
  isShowingDetail?: boolean;
  selectedItemId?: string;
  onSearchTextChange?: (text: string) => void;
  onSelectionChange?: (id: string | null) => void;
  /** A `<List.Dropdown>` next to the search field. */
  searchBarAccessory?: ReactNode;
  /** Actions of the list itself, shown while it is empty. */
  actions?: ReactNode;
  children?: Children;
}

export interface ListSectionProps {
  title?: string;
  subtitle?: string;
  children?: Children;
}

export interface ListItemProps {
  /** Identifies the row; defaults to its position. Give one for stable selection. */
  id?: string;
  title: string;
  subtitle?: string;
  icon?: Icon;
  keywords?: string[];
  accessories?: Accessory[];
  /** An `<ActionPanel>`. */
  actions?: ReactNode;
  /** A `<List.Item.Detail>`, shown while the row is selected and the list shows details. */
  detail?: ReactNode;
}

export interface ListItemDetailProps {
  markdown?: string;
  isLoading?: boolean;
  /** A `<List.Item.Detail.Metadata>` panel. */
  metadata?: ReactNode;
}

export interface EmptyViewProps {
  title?: string;
  description?: string;
  icon?: Icon;
  actions?: ReactNode;
}

function ListComponent({
  searchBarAccessory,
  actions,
  children,
  filtering,
  ...props
}: ListProps): ReactElement {
  return host(
    "list",
    { ...props, filtering: filtering ?? props.onSearchTextChange === undefined },
    slot("searchBarAccessory", searchBarAccessory),
    slot("actions", actions),
    children,
  );
}

function ListItemComponent({ actions, detail, accessories: list, ...props }: ListItemProps) {
  return host(
    "list-item",
    { ...props, accessories: accessories(list) },
    slot("actions", actions),
    slot("detail", detail),
  );
}

function ListItemDetail({ metadata, ...props }: ListItemDetailProps): ReactElement {
  return host("list-item-detail", props, slot("metadata", metadata));
}

function EmptyView({ actions, ...props }: EmptyViewProps): ReactElement {
  return host("empty-view", props, slot("actions", actions));
}

/** A searchable list of rows in sections, with an optional detail pane. */
export const List = Object.assign(ListComponent, {
  Section: ({ title, subtitle, children }: ListSectionProps) =>
    host("list-section", { title, subtitle }, children),
  Item: Object.assign(ListItemComponent, {
    Detail: Object.assign(ListItemDetail, { Metadata }),
  }),
  EmptyView,
  Dropdown: SearchDropdown,
});

// ---------------------------------------------------------------------------------------
// Grid

/** What a tile shows: an emoji or short text, an icon, or a color. */
export type GridContent = string | { icon: Icon } | { color: string };

export interface GridProps extends Omit<ListProps, "isShowingDetail"> {
  /** Tiles per row, from 2 to 12. */
  columns?: number;
}

export interface GridItemProps {
  id?: string;
  content: GridContent;
  title: string;
  subtitle?: string;
  keywords?: string[];
  actions?: ReactNode;
}

function GridComponent({
  searchBarAccessory,
  actions,
  children,
  filtering,
  ...props
}: GridProps): ReactElement {
  return host(
    "grid",
    { ...props, filtering: filtering ?? props.onSearchTextChange === undefined },
    slot("searchBarAccessory", searchBarAccessory),
    slot("actions", actions),
    children,
  );
}

/** A searchable grid of tiles. */
export const Grid = Object.assign(GridComponent, {
  Section: ({ title, subtitle, children }: ListSectionProps) =>
    host("grid-section", { title, subtitle }, children),
  Item: ({ actions, ...props }: GridItemProps) =>
    host("grid-item", props, slot("actions", actions)),
  EmptyView,
  Dropdown: SearchDropdown,
});

// ---------------------------------------------------------------------------------------
// Form

interface FieldProps {
  /** Identifies the field; values are keyed by it. */
  id: string;
  /** The label. */
  title?: string;
  /** A hint under the field. */
  info?: string;
  /** Whether the form can only be submitted with a value. */
  required?: boolean;
}

export interface TextFieldProps extends FieldProps {
  placeholder?: string;
  defaultValue?: string;
}

export interface TextAreaProps extends TextFieldProps {
  /** Monospaced text, for code and snippets. */
  monospace?: boolean;
}

export interface CheckboxProps extends Omit<FieldProps, "required"> {
  /** Text beside the box. */
  label: string;
  defaultValue?: boolean;
}

export interface FormDropdownProps extends FieldProps {
  /** With a placeholder the dropdown may stay empty. */
  placeholder?: string;
  defaultValue?: string;
  children?: Children;
}

export interface FormProps {
  navigationTitle?: string;
  /** Text above the fields. */
  description?: string;
  isLoading?: boolean;
  /** An `<ActionPanel>` whose first action, usually `<Action.SubmitForm>`, submits. */
  actions?: ReactNode;
  children?: Children;
}

function FormComponent({ actions, children, ...props }: FormProps): ReactElement {
  return host("form", props, slot("actions", actions), children);
}

/** Input fields, submitted with the form's first action. */
export const Form = Object.assign(FormComponent, {
  TextField: (props: TextFieldProps) => host("text-field", props),
  PasswordField: (props: TextFieldProps) => host("password-field", props),
  TextArea: (props: TextAreaProps) => host("text-area", props),
  Checkbox: (props: CheckboxProps) => host("checkbox", props),
  Dropdown: Object.assign(
    ({ children, ...props }: FormDropdownProps) => host("dropdown", props, children),
    { Item: DropdownItem, Section: DropdownSection },
  ),
  Description: ({ title, text }: { title?: string; text: string }) =>
    host("description", { title, text }),
  Separator: () => host("separator", {}),
});

// ---------------------------------------------------------------------------------------
// Tray menus

export interface TrayProps {
  /** Text next to the icon, where the platform shows one (macOS, some Linux panels). */
  title?: string;
  /** Tooltip of the icon. */
  tooltip?: string;
  isLoading?: boolean;
  children?: Children;
}

export interface TrayItemProps {
  title: string;
  /** Unavailable items are shown greyed out. */
  disabled?: boolean;
  onAction?: () => unknown;
}

export interface TraySectionProps {
  title?: string;
  children?: Children;
}

function TrayComponent({ children, ...props }: TrayProps): ReactElement {
  return host("tray", props, children);
}

/** The menu of a `tray` command, shown from its own icon in the menu bar or tray. */
export const Tray = Object.assign(TrayComponent, {
  Item: (props: TrayItemProps) => host("tray-item", props),
  Section: ({ title, children }: TraySectionProps) => host("tray-section", { title }, children),
  Submenu: ({ title, children }: TraySectionProps) => host("tray-submenu", { title }, children),
  Separator: () => host("tray-separator", {}),
});
