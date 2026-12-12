/**
 * The React renderer of plugin views.
 *
 * Components render to *host elements* (`list`, `list-item`, `action`, …), plain nodes with
 * props and children. After every commit the tree of a view is serialised to JSON — props
 * as they are, every function prop replaced by a handler number — and sent to the app as a
 * full snapshot. The app checks the tree and turns it into the view protocol the bar renders
 * for built-in commands too; nothing the plugin sends is trusted.
 *
 * Handler numbers are stable: a host element keeps the number of each of its function props
 * for as long as it is mounted, so an action the user picks keeps working across renderings
 * even though a new closure was passed.
 */

import { createContext, type ReactNode } from "react";
import Reconciler from "react-reconciler";
import {
  ConcurrentRoot,
  DefaultEventPriority,
  DiscreteEventPriority,
  NoEventPriority,
} from "react-reconciler/constants";

/** A node of a view's tree. */
export interface HostNode {
  type: string;
  props: Record<string, unknown>;
  children: HostNode[];
  /** Stable handler numbers of the function props, by prop name. */
  handlers: Map<string, number>;
  text?: string;
}

/** What a tree serialises to. */
export interface SerializedNode {
  type: string;
  props: Record<string, unknown>;
  children: SerializedNode[];
}

type Props = Record<string, unknown>;

/** One rendered view: the container React renders into. */
export class ViewRoot {
  readonly children: HostNode[] = [];
  /** The callbacks of the latest commit, by handler number. */
  handlers = new Map<number, (...args: unknown[]) => unknown>();
  /** The latest commit, serialised. */
  json: string | null = null;
  /** Called after each commit with the new JSON, if it changed. */
  onCommit: ((json: string) => void) | null = null;
  fiberRoot: unknown = null;

  constructor(readonly id: number) {}

  /** Serialises the tree and keeps the callbacks; returns the JSON when it changed. */
  commit(): string | null {
    const handlers = new Map<number, (...args: unknown[]) => unknown>();
    let json: string;
    try {
      const tree = this.children.map((child) => serialize(child, handlers));
      json = JSON.stringify(
        tree.length === 0
          ? null
          : tree.length === 1
            ? tree[0]
            : { type: "fragment", props: {}, children: tree },
      );
    } catch (error) {
      // A prop that cannot be sent: show what is wrong instead of the view.
      const message = error instanceof Error ? error.message : String(error);
      console.error(message);
      handlers.clear();
      json = JSON.stringify({
        type: "detail",
        props: { markdown: `# Something went wrong\n\n${message}` },
        children: [],
      });
    }
    this.handlers = handlers;
    if (json === this.json) return null;
    this.json = json;
    return json;
  }
}

let nextHandler = 1;

const isElement = (value: unknown): boolean =>
  typeof value === "object" && value !== null && "$$typeof" in value;

/** Turns a prop value into JSON-safe data. */
function plain(value: unknown, path: string): unknown {
  if (value === null || typeof value === "string" || typeof value === "boolean") return value;
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (value instanceof Date) return value.toISOString();
  if (Array.isArray(value)) return value.map((item, index) => plain(item, `${path}[${index}]`));
  if (isElement(value)) {
    throw new TypeError(`${path}: elements must be passed as children or element props`);
  }
  if (typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [key, item] of Object.entries(value)) {
      if (item !== undefined && typeof item !== "function")
        out[key] = plain(item, `${path}.${key}`);
    }
    return out;
  }
  return undefined;
}

function serialize(
  node: HostNode,
  handlers: Map<number, (...args: unknown[]) => unknown>,
): SerializedNode {
  if (node.type === "#text") {
    return { type: "#text", props: { text: node.text ?? "" }, children: [] };
  }
  const props: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(node.props)) {
    if (key === "children" || value === undefined) continue;
    if (typeof value === "function") {
      let id = node.handlers.get(key);
      if (id === undefined) {
        id = nextHandler++;
        node.handlers.set(key, id);
      }
      handlers.set(id, value as (...args: unknown[]) => unknown);
      props[key] = id;
    } else {
      props[key] = plain(value, `${node.type}.${key}`);
    }
  }
  return {
    type: node.type,
    props,
    children: node.children.map((child) => serialize(child, handlers)),
  };
}

function remove<T>(list: T[], item: T): void {
  const index = list.indexOf(item);
  if (index >= 0) list.splice(index, 1);
}

function insertBefore<T>(list: T[], item: T, before: T): void {
  remove(list, item);
  const index = list.indexOf(before);
  list.splice(index < 0 ? list.length : index, 0, item);
}

let updatePriority: number = NoEventPriority;

const hostConfig = {
  rendererPackageName: "@spellbar/api",
  rendererVersion: "1.0.0",
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  isPrimaryRenderer: true,
  warnsIfNotActing: false,
  supportsMicrotasks: true,
  scheduleMicrotask: (task: () => void) => queueMicrotask(task),
  scheduleTimeout: (fn: () => void, ms: number) => setTimeout(fn, ms),
  cancelTimeout: (id: ReturnType<typeof setTimeout>) => clearTimeout(id),
  noTimeout: -1,

  createInstance(type: string, props: Props): HostNode {
    return { type, props, children: [], handlers: new Map() };
  },
  createTextInstance(text: string): HostNode {
    return { type: "#text", props: {}, children: [], handlers: new Map(), text };
  },
  appendInitialChild(parent: HostNode, child: HostNode) {
    parent.children.push(child);
  },
  finalizeInitialChildren: () => false,
  shouldSetTextContent: () => false,
  getRootHostContext: () => ({}),
  getChildHostContext: (context: object) => context,
  getPublicInstance: (instance: HostNode) => instance,
  prepareForCommit: () => null,
  resetAfterCommit(root: ViewRoot) {
    const json = root.commit();
    if (json !== null) root.onCommit?.(json);
  },
  preparePortalMount() {},
  appendChild(parent: HostNode, child: HostNode) {
    remove(parent.children, child);
    parent.children.push(child);
  },
  appendChildToContainer(root: ViewRoot, child: HostNode) {
    remove(root.children, child);
    root.children.push(child);
  },
  insertBefore(parent: HostNode, child: HostNode, before: HostNode) {
    insertBefore(parent.children, child, before);
  },
  insertInContainerBefore(root: ViewRoot, child: HostNode, before: HostNode) {
    insertBefore(root.children, child, before);
  },
  removeChild(parent: HostNode, child: HostNode) {
    remove(parent.children, child);
  },
  removeChildFromContainer(root: ViewRoot, child: HostNode) {
    remove(root.children, child);
  },
  clearContainer(root: ViewRoot) {
    root.children.length = 0;
  },
  commitUpdate(instance: HostNode, _type: string, _old: Props, props: Props) {
    instance.props = props;
  },
  commitTextUpdate(instance: HostNode, _old: string, text: string) {
    instance.text = text;
  },
  resetTextContent() {},
  commitMount() {},
  hideInstance() {},
  unhideInstance() {},
  hideTextInstance() {},
  unhideTextInstance() {},
  detachDeletedInstance() {},
  getInstanceFromNode: () => null,
  getInstanceFromScope: () => null,
  beforeActiveInstanceBlur() {},
  afterActiveInstanceBlur() {},
  prepareScopeUpdate() {},
  setCurrentUpdatePriority(priority: number) {
    updatePriority = priority;
  },
  getCurrentUpdatePriority: () => updatePriority,
  resolveUpdatePriority: () =>
    updatePriority !== NoEventPriority ? updatePriority : DefaultEventPriority,
  trackSchedulerEvent() {},
  resolveEventType: () => null,
  resolveEventTimeStamp: () => -1.1,
  shouldAttemptEagerTransition: () => false,
  requestPostPaintCallback() {},
  maySuspendCommit: () => false,
  maySuspendCommitOnUpdate: () => false,
  maySuspendCommitInSyncRender: () => false,
  preloadInstance: () => true,
  startSuspendingCommit() {},
  suspendInstance() {},
  waitForCommitToBeReady: () => null,
  getSuspendedCommitReason: () => null,
  NotPendingTransition: null,
  HostTransitionContext: createContext<unknown>(null),
  resetFormInstance() {},
  bindToConsole: (method: string, args: unknown[]) =>
    (console as unknown as Record<string, (...a: unknown[]) => void>)[method]?.bind(
      console,
      ...args,
    ),
};

type AnyReconciler = {
  createContainer(...args: unknown[]): unknown;
  updateContainer(element: ReactNode, root: unknown, parent: null, callback: null): void;
  updateContainerSync(element: ReactNode, root: unknown, parent: null, callback: null): void;
  flushSyncWork(): void;
  discreteUpdates<R>(fn: () => R): R;
};

const reconciler = (Reconciler as unknown as (config: unknown) => AnyReconciler)(hostConfig);

/** Called when a component threw and React gave up on the view. */
export type ErrorHandler = (root: ViewRoot, error: unknown) => void;

/** Creates the React root of a view. */
export function createRoot(root: ViewRoot, onError: ErrorHandler): void {
  root.fiberRoot = reconciler.createContainer(
    root,
    ConcurrentRoot,
    null,
    false,
    null,
    `v${root.id}-`,
    (error: unknown) => onError(root, error),
    () => {},
    () => {},
    () => {},
  );
}

/** Renders `element` into a view and commits before returning. */
export function renderSync(root: ViewRoot, element: ReactNode): void {
  reconciler.updateContainerSync(element, root.fiberRoot, null, null);
  reconciler.flushSyncWork();
}

/** Renders `element` into a view at the next opportunity. */
export function renderLater(root: ViewRoot, element: ReactNode): void {
  reconciler.updateContainer(element, root.fiberRoot, null, null);
}

/** Runs a user's action so the state updates it makes are committed together, at once. */
export function discrete<R>(fn: () => R): R {
  const previous = updatePriority;
  updatePriority = DiscreteEventPriority;
  try {
    return reconciler.discreteUpdates(fn);
  } finally {
    updatePriority = previous;
    reconciler.flushSyncWork();
  }
}
