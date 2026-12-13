/**
 * `@spellbar/api`: the SDK for Spellbar plugins.
 *
 * View commands export a React component that renders `List`, `Grid`, `Detail` or `Form`;
 * widgets export one that renders a `Widget`; AI tools export `defineTool(…)`; other commands
 * export an async function. Plugins run in Spellbar's plugin host, where this
 * module, `react` and `react/jsx-runtime` are provided by the app: bundle plugins with
 * those three as externals.
 */

export { AI, type AIState, type AnswerStream, type AskOptions, useAI } from "./ai";
export {
  type AlertOptions,
  Cache,
  clipboard,
  closeBar,
  confirmAlert,
  type Environment,
  environment,
  getPreferenceValues,
  getSelectedText,
  getSystemStats,
  type LaunchOptions,
  LocalStorage,
  launchCommand,
  open,
  popToRoot,
  reveal,
  type StorageValue,
  type SystemStats,
  showHud,
  showToast,
  Toast,
  type ToastOptions,
  type ToastStyle,
  updateCommandMetadata,
} from "./api";
export type { ApiError } from "./bridge";
export {
  type Accessory,
  Action,
  type ActionBaseProps,
  ActionPanel,
  type ActionPanelProps,
  type ActionPanelSectionProps,
  type ActionProps,
  type CheckboxProps,
  type CopyProps,
  type DatePickerProps,
  type DatePickerType,
  Detail,
  type DetailProps,
  type DropdownItemProps,
  type DropdownSectionProps,
  type EmptyViewProps,
  type FilePickerProps,
  Form,
  type FormDropdownProps,
  type FormProps,
  type FormRejection,
  type FormValues,
  Grid,
  type GridContent,
  type GridItemProps,
  type GridProps,
  type Icon,
  List,
  type ListItemDetailProps,
  type ListItemProps,
  type ListProps,
  type ListSectionProps,
  type MetadataLabelProps,
  type MetadataLinkProps,
  type MetadataTagListProps,
  type MetadataTagProps,
  type OpenProps,
  type OpenUrlProps,
  type Pagination,
  type PasteProps,
  type PushProps,
  type RevealProps,
  type SearchDropdownProps,
  type Shortcut,
  type SubmitFormProps,
  type TagPickerProps,
  type TextAreaProps,
  type TextFieldProps,
  Tray,
  type TrayItemProps,
  type TrayProps,
  type TraySectionProps,
} from "./components";
export { fetch, Headers, type HeadersInit, type RequestInit, Response } from "./fetch";
export {
  type AsyncState,
  type FetchOptions,
  type PromiseOptions,
  useCachedState,
  useFetch,
  useLocalStorage,
  usePreferences,
  usePromise,
} from "./hooks";
export { OAuthClient, type OAuthClientOptions, type OAuthTokens } from "./oauth";
export { type Navigation, useNavigation } from "./runtime";
export { defineTool, type Tool, type ToolDefinition, type ToolResult } from "./tools";
export {
  type CloseEvent,
  type ErrorEvent,
  type MessageEvent,
  WebSocket,
  type WebSocketEvent,
} from "./websocket";
export {
  type ChartProps,
  type ClockProps,
  type EmptyProps,
  type GaugeProps,
  type ImageProps,
  type StatProps,
  type TextProps,
  type TileProps,
  type TimerProps,
  type TimersProps,
  type Tone,
  type Trend,
  Widget,
  type WidgetComponentProps,
  type WidgetListItemProps,
  type WidgetListProps,
  type WidgetProps,
  type WidgetSize,
} from "./widgets";
