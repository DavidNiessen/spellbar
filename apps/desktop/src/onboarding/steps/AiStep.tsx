import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../../settings/context";
import { Switch } from "../../settings/controls";
import { useField } from "../../settings/useField";
import styles from "../Onboarding.module.css";
import { StepHeader } from "./StepHeader";

/**
 * The on-device AI model (AI-1). The model manager arrives in a later version, so this only
 * records the wish in `[ai] download-model`; nothing is downloaded now.
 */
export function AiStep() {
  const { settings } = useSettings();
  const field = useField("ai.download-model");

  return (
    <>
      <StepHeader glyph="sparkles" title="On-Device AI">
        {PRODUCT_NAME}'s AI will run entirely on this computer: no account, no usage limits, and
        nothing you ask leaves your machine.
      </StepHeader>
      <div className={styles.card}>
        <div className={styles.switchRow}>
          <label className={styles.fieldLabel} htmlFor="onboarding-model">
            Download the model when it's available
          </label>
          <Switch
            id="onboarding-model"
            checked={settings.ai.downloadModel}
            describedBy="onboarding-model-description"
            onChange={(value) => void field.save({ setting: "downloadModel", value })}
          />
        </div>
        <p className={styles.fieldHint} id="onboarding-model-description">
          On-device AI comes in a later version. Nothing is downloaded now; when it arrives,{" "}
          {PRODUCT_NAME} fetches the model that suits your computer's memory (1.5 to 3 GB).
        </p>
        {field.problem && (
          <p className={styles.problem} role="alert">
            {field.problem}
          </p>
        )}
      </div>
    </>
  );
}
