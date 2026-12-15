import { useEffect, useId, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../../settings/context";
import { Switch } from "../../settings/controls";
import { formatBytes, statusText } from "../../settings/pages/AiPage";
import type { AiState, ModelProgress } from "../../settings/types";
import { useField } from "../../settings/useField";
import styles from "../Onboarding.module.css";
import { StepHeader } from "./StepHeader";

/**
 * The on-device AI model (AI-1). Turning the switch on records `[ai] download-model`, and the
 * app downloads the model recommended for this computer's memory in the background; the step
 * shows its progress.
 */
export function AiStep() {
  const { settings, backend } = useSettings();
  const field = useField("ai.download-model");
  const descriptionId = useId();
  const [ai, setAi] = useState<AiState | null>(null);
  const [progress, setProgress] = useState<ModelProgress | null>(null);

  useEffect(() => {
    const load = () => {
      backend
        .aiState()
        .then((state) => {
          setAi(state);
          if (!state.models.some((model) => model.progress)) setProgress(null);
        })
        .catch(() => setAi(null));
    };
    load();
    const stopChanges = backend.onAiChanged(load);
    const stopProgress = backend.onModelProgress((_, next) => setProgress(next));
    return () => {
      stopChanges();
      stopProgress();
    };
  }, [backend]);

  const recommended = ai?.models.find((model) => model.id === ai.recommended) ?? null;
  const active =
    ai?.models.find((model) => model.progress) ??
    ai?.models.find((model) => model.status.state === "installed") ??
    null;

  return (
    <>
      <StepHeader glyph="sparkles" title="On-Device AI">
        {PRODUCT_NAME}'s AI runs entirely on this computer: no account, no usage limits, and nothing
        you ask leaves your machine.
      </StepHeader>
      <div className={styles.card}>
        <div className={styles.switchRow}>
          <label className={styles.fieldLabel} htmlFor="onboarding-model">
            Download the Model Now
          </label>
          <Switch
            id="onboarding-model"
            checked={settings.ai.downloadModel}
            describedBy={descriptionId}
            onChange={(value) => void field.save({ setting: "downloadModel", value })}
          />
        </div>
        <p className={styles.fieldHint} id={descriptionId}>
          {recommended
            ? `${PRODUCT_NAME} downloads the ${recommended.title} model (${formatBytes(recommended.size ?? 0)}), which suits ${ai?.memoryGb ? `this computer's ${ai.memoryGb} GB of memory` : "this computer"}, in the background. You can change models in Settings › AI.`
            : `${PRODUCT_NAME} downloads the model that suits this computer's memory in the background. You can change models in Settings › AI.`}
        </p>
        {settings.ai.downloadModel && !active && recommended?.error && (
          <p className={styles.problem} role="alert">
            Could not download the {recommended.title} model:{" "}
            {recommended.error.replace(/\.?$/, ".")} You can try again in Settings › AI.
          </p>
        )}
        {settings.ai.downloadModel && active && (
          <p className={styles.fieldHint} aria-live="polite">
            {active.title}: {statusText(active, progress ?? active.progress)}
          </p>
        )}
        {field.problem && (
          <p className={styles.problem} role="alert">
            {field.problem}
          </p>
        )}
      </div>
    </>
  );
}
