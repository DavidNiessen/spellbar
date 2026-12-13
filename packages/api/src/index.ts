/**
 * `@spellbar/api`: the SDK for Spellbar plugins.
 *
 * View commands export a React component that renders `List`, `Grid`, `Detail` or `Form`;
 * widgets export one that renders a `Widget`; AI tools export `defineTool(…)`; other commands
 * export an async function. Plugins run in Spellbar's plugin host, where this
 * module, `react` and `react/jsx-runtime` are provided by the app: bundle plugins with
 * those three as externals.
 */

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
  type ActionProps,
  type DatePickerProps,
  type DatePickerType,
  Detail,
  type DetailProps,
  type FilePickerProps,
  Form,
  type FormProps,
  type FormRejection,
  type FormValues,
  Grid,
  type GridContent,
  type GridItemProps,
  type GridProps,
  type Icon,
  List,
  type ListItemProps,
  type ListProps,
  type Pagination,
  type Shortcut,
  type TagPickerProps,
  Tray,
  type TrayItemProps,
  type TrayProps,
} from "./components";
export { fetch, Headers, type RequestInit, Response } from "./fetch";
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
export { type Navigation, useNavigation } from "./runtime";
export { defineTool, type Tool, type ToolDefinition, type ToolResult } from "./tools";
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
