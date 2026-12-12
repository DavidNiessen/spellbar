import type { Platform } from "@spellbar/ui";
import { Check } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { PRODUCT_NAME } from "../brand";
import { errorMessage } from "../ipc/backend";
import { SettingsProvider } from "../settings/context";
import { Banner, Button } from "../settings/controls";
import type { SettingsState } from "../settings/types";
import type { OnboardingBackend } from "./backend";
import { type FlowAction, type FlowState, flow, INITIAL_FLOW, type StepId, stepsFor } from "./flow";
import styles from "./Onboarding.module.css";
import { AiStep } from "./steps/AiStep";
import { ClipboardStep } from "./steps/ClipboardStep";
import { DoneStep } from "./steps/DoneStep";
import { FilesStep } from "./steps/FilesStep";
import { HotkeyStep } from "./steps/HotkeyStep";
import { isOptionalPermission, PermissionsStep } from "./steps/PermissionsStep";
import { WelcomeStep } from "./steps/WelcomeStep";
import type { SystemAccess } from "./types";

export interface OnboardingAppProps {
  backend: OnboardingBackend;
  platform: Platform;
  /** The step to start at; the first one unless the browser preview asks for another. */
  initialStep?: StepId;
}

/** What a step shows, and what it tells the window. */
export interface StepProps {
  backend: OnboardingBackend;
  access: SystemAccess | null;
  onAccess(access: SystemAccess): void;
}

const STEP_COMPONENTS: Record<StepId, (props: StepProps) => ReactNode> = {
  welcome: WelcomeStep,
  hotkey: HotkeyStep,
  permissions: PermissionsStep,
  files: FilesStep,
  clipboard: ClipboardStep,
  ai: AiStep,
  done: DoneStep,
};

/**
 * The onboarding window (SET-2): one step at a time, with progress, Back, Continue and Skip
 * Setup. Every choice is saved the moment it is made, through the settings window's
 * commands, so leaving early keeps what was chosen and the defaults for the rest.
 */
export function OnboardingApp({ backend, platform, initialStep }: OnboardingAppProps) {
  const [state, setState] = useState<SettingsState | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [access, setAccess] = useState<SystemAccess | null>(null);
  const [position, setPosition] = useState<FlowState>(
    initialStep ? { ...INITIAL_FLOW, step: initialStep } : INITIAL_FLOW,
  );
  const [finishing, setFinishing] = useState(false);
  const headingRef = useRef<HTMLDivElement>(null);
  const firstRender = useRef(true);

  useEffect(() => {
    let cancelled = false;
    backend
      .state()
      .then((loaded) => {
        if (!cancelled) setState(loaded);
      })
      .catch((error: unknown) => {
        if (!cancelled) setLoadError(errorMessage(error));
      });
    backend
      .systemAccess()
      .then((loaded) => {
        if (!cancelled) setAccess(loaded);
      })
      .catch(() => {});
    const stop = backend.onSettingsChanged(setState);
    return () => {
      cancelled = true;
      stop();
    };
  }, [backend]);

  const steps = useMemo(() => stepsFor(access?.session ?? null), [access?.session]);
  const index = Math.max(
    0,
    steps.findIndex((step) => step.id === position.step),
  );
  const step = steps[index] ?? steps[0];
  const go = useCallback(
    (action: FlowAction) => setPosition((current) => flow(steps, current, action)),
    [steps],
  );

  // Each step starts with its title in focus, so screen readers read it and Tab starts there.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the step is the trigger.
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    headingRef.current?.querySelector<HTMLElement>("h1")?.focus();
  }, [position.step]);

  const restartNeeded = access?.permissions.some((permission) => permission.restartNeeded) ?? false;
  const finish = async () => {
    setFinishing(true);
    try {
      await backend.finish(restartNeeded ? "restart" : "openBar");
    } catch (error) {
      setLoadError(errorMessage(error));
      setFinishing(false);
    }
  };

  const isLast = index === steps.length - 1;
  const primaryLabel = primaryLabelFor(position.step, access, restartNeeded);
  const primary = () => (isLast ? void finish() : go({ type: "next" }));

  // ↵ anywhere but a control continues; the hotkey recorder and buttons keep their own ↵.
  const primaryRef = useRef(primary);
  primaryRef.current = primary;
  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Enter" || event.altKey || event.ctrlKey || event.metaKey) return;
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest("button, input, textarea, select, [role='textbox'], [role='switch'], a"))
        return;
      event.preventDefault();
      primaryRef.current();
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  const Step = step ? STEP_COMPONENTS[step.id] : null;

  return (
    <div className={styles.window}>
      <header className={styles.header}>
        <ol className={styles.progress} aria-label={`${PRODUCT_NAME} setup`}>
          {steps.map((entry, entryIndex) => (
            <li
              key={entry.id}
              className={styles.dot}
              data-state={
                entryIndex < index ? "done" : entryIndex === index ? "current" : "upcoming"
              }
              aria-current={entryIndex === index ? "step" : undefined}
            >
              <span className={styles.visuallyHidden}>
                {entry.title}
                {entryIndex < index ? ", done" : ""}
              </span>
            </li>
          ))}
        </ol>
        <p className={styles.stepCount} aria-live="polite">
          {`Step ${index + 1} of ${steps.length}`}
        </p>
        {!isLast && (
          <Button
            variant="quiet"
            className={styles.skipSetup}
            onClick={() => go({ type: "skipToEnd" })}
          >
            Skip Setup
          </Button>
        )}
      </header>
      <main className={styles.main}>
        {loadError && <Banner tone="danger">{loadError}</Banner>}
        {state && Step ? (
          <SettingsProvider backend={backend} platform={platform} state={state} onState={setState}>
            <div
              key={position.step}
              ref={headingRef}
              className={styles.step}
              data-direction={position.direction}
            >
              <Step backend={backend} access={access} onAccess={setAccess} />
            </div>
          </SettingsProvider>
        ) : (
          !loadError && <p className={styles.loading}>Loading…</p>
        )}
      </main>
      <footer className={styles.footer}>
        {index > 0 && !isLast ? (
          <Button onClick={() => go({ type: "back" })}>Back</Button>
        ) : (
          <span />
        )}
        <Button
          variant="primary"
          className={styles.primary}
          disabled={!state || finishing}
          onClick={primary}
        >
          {isLast && !restartNeeded && <Check size={15} aria-hidden="true" />}
          {primaryLabel}
        </Button>
      </footer>
    </div>
  );
}

function primaryLabelFor(
  step: StepId,
  access: SystemAccess | null,
  restartNeeded: boolean,
): string {
  switch (step) {
    case "welcome":
      return "Get Started";
    case "permissions": {
      const missing = access?.permissions.some(
        (permission) => !permission.granted && !isOptionalPermission(permission.permission),
      );
      return missing ? "Skip for Now" : "Continue";
    }
    case "done":
      return restartNeeded ? `Restart ${PRODUCT_NAME}` : `Open ${PRODUCT_NAME}`;
    default:
      return "Continue";
  }
}
