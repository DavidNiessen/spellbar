/**
 * The views a plugin shows: each is a React root whose commits become snapshots for the app.
 *
 * A view is *announced* once the app knows it (the host asked for its first snapshot, or a
 * push handed it over); from then on every commit that changes it is sent as an update.
 */

import { createContext, createElement, type ReactNode, useContext } from "react";
import { bridge, callSync, type Renderer } from "./bridge";
import { createRoot, discrete, renderLater, renderSync, ViewRoot } from "./reconciler";

const views = new Map<number, ViewRoot>();
const announced = new Set<number>();
let nextView = 1;

/** Navigation within the bar, from the view a component is rendered in. */
export interface Navigation {
  /** Shows a new view on top of this one; works while an action of the plugin runs. */
  push(element: ReactNode): void;
  /** Goes back to the previous view. */
  pop(): void;
}

const navigation: Navigation = {
  push(element) {
    const root = mount(element);
    try {
      callSync("navigation.push", { view: root.id, content: root.json ?? "null" });
    } catch (error) {
      release(root.id);
      throw error;
    }
    announced.add(root.id);
  },
  pop() {
    callSync("navigation.pop");
  },
};

const NavigationContext = createContext<Navigation>(navigation);

/** Push and pop views of the bar. */
export function useNavigation(): Navigation {
  return useContext(NavigationContext);
}

function describe(error: unknown): string {
  if (error instanceof Error)
    return error.stack ? `${error.message}\n${error.stack}` : error.message;
  return String(error);
}

/** A component threw: the view shows what went wrong instead. */
function failed(root: ViewRoot, error: unknown): void {
  console.error(describe(error));
  const message = error instanceof Error ? error.message : String(error);
  const stack = error instanceof Error && error.stack ? `\n\n\`\`\`\n${error.stack}\n\`\`\`` : "";
  renderLater(
    root,
    createElement("detail", { markdown: `# Something went wrong\n\n${message}${stack}` }),
  );
}

function mount(element: ReactNode): ViewRoot {
  const root = new ViewRoot(nextView++);
  root.onCommit = (json) => {
    if (announced.has(root.id)) bridge().update(root.id, json);
  };
  createRoot(root, failed);
  views.set(root.id, root);
  renderSync(root, createElement(NavigationContext.Provider, { value: navigation }, element));
  return root;
}

function release(view: number): void {
  const root = views.get(view);
  if (!root) return;
  views.delete(view);
  announced.delete(view);
  renderSync(root, null);
}

/** The renderer the plugin host uses for view commands. */
export const renderer: Renderer = {
  mount(component, props) {
    if (typeof component !== "function") {
      throw new TypeError("the command's module has no default export function");
    }
    return mount(createElement(component as (props: object) => ReactNode, props)).id;
  },
  snapshot(view) {
    const root = views.get(view);
    if (!root) return null;
    announced.add(view);
    return root.json;
  },
  async invoke(view, handler, args) {
    const callback = views.get(view)?.handlers.get(handler);
    if (typeof callback !== "function") {
      throw new ReferenceError("the action is no longer available");
    }
    let result: unknown;
    discrete(() => {
      result = callback(...args);
    });
    await result;
  },
  release,
};

/** Open views, for tests. */
export function openViews(): number[] {
  return [...views.keys()];
}

/** The latest snapshot of a view, for tests. */
export function viewJson(view: number): string | null {
  return views.get(view)?.json ?? null;
}
