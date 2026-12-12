import type { SessionKind } from "./types";

/** The steps of onboarding, in order. */
export type StepId = "welcome" | "hotkey" | "permissions" | "files" | "clipboard" | "ai" | "done";

export function isStepId(value: string | null): value is StepId {
  return ALL_STEPS.some((step) => step.id === value);
}

export interface StepInfo {
  id: StepId;
  /** Short name, for the progress indicator and screen readers. */
  title: string;
}

const ALL_STEPS: readonly StepInfo[] = [
  { id: "welcome", title: "Welcome" },
  { id: "hotkey", title: "Hotkey" },
  { id: "permissions", title: "Permissions" },
  { id: "files", title: "File Search" },
  { id: "clipboard", title: "Clipboard" },
  { id: "ai", title: "AI" },
  { id: "done", title: "Done" },
];

/**
 * The steps for a session. The permissions step only appears where there is something to
 * grant (macOS) or to know (Wayland's limits); Windows and X11 need nothing, so they skip it.
 * Until the session is known it is left out, so the count never jumps backwards.
 */
export function stepsFor(session: SessionKind | null): StepInfo[] {
  const permissions = session === "macos" || session === "wayland";
  return ALL_STEPS.filter((step) => step.id !== "permissions" || permissions);
}

/** Where onboarding is, and which way it last moved (for the transition). */
export interface FlowState {
  step: StepId;
  direction: "forward" | "back";
}

export type FlowAction =
  | { type: "next" }
  | { type: "back" }
  | { type: "skipToEnd" }
  | { type: "goTo"; step: StepId };

export const INITIAL_FLOW: FlowState = { step: "welcome", direction: "forward" };

/** Moves through `steps`; moves past either end are ignored. */
export function flow(steps: readonly StepInfo[], state: FlowState, action: FlowAction): FlowState {
  const index = Math.max(
    0,
    steps.findIndex((step) => step.id === state.step),
  );
  const at = (next: number, direction: FlowState["direction"]): FlowState => {
    const step = steps[next];
    return step && step.id !== state.step ? { step: step.id, direction } : state;
  };
  switch (action.type) {
    case "next":
      return at(index + 1, "forward");
    case "back":
      return at(index - 1, "back");
    case "skipToEnd":
      return at(steps.length - 1, "forward");
    case "goTo": {
      const target = steps.findIndex((step) => step.id === action.step);
      return target < 0 ? state : at(target, target < index ? "back" : "forward");
    }
  }
}

/** The hotkeys offered as one-click choices, the default first (BAR-1). */
export function suggestedHotkeys(platform: "macos" | "windows" | "linux"): string[] {
  switch (platform) {
    case "macos":
      return ["Alt+Space", "Ctrl+Space", "Shift+Cmd+Space"];
    case "windows":
      return ["Alt+Space", "Ctrl+Alt+Space", "Shift+Alt+Space"];
    case "linux":
      return ["Alt+Space", "Ctrl+Alt+Space", "Shift+Super+Space"];
  }
}
