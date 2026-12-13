import { Glyph, type GlyphName } from "@spellbar/ui";
import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../../settings/context";
import { Switch } from "../../settings/controls";
import { useField } from "../../settings/useField";
import styles from "../Onboarding.module.css";
import { StepHeader } from "./StepHeader";

/** Clipboard history on or off (CLIP-1), with what it keeps and what it never records (CLIP-2). */
export function ClipboardStep() {
  const { settings } = useSettings();
  const field = useField("clipboard.history");
  const { history, keepDays, ignorePasswords } = settings.clipboard;

  const privacy: { glyph: GlyphName; text: string }[] = [
    { glyph: "lock", text: "Clips stay on this computer, encrypted." },
    ignorePasswords
      ? { glyph: "key", text: "Passwords and copies from password managers are never recorded." }
      : { glyph: "key", text: "Passwords are recorded too; turn that off in Settings." },
    {
      glyph: "clock",
      text: keepDays
        ? `Clips older than ${keepDays} days are deleted; pinned ones stay.`
        : "Clips are kept until the history is full; pinned ones stay.",
    },
    { glyph: "eye", text: "Leave out any app, or clear the history, in Settings › Clipboard." },
  ];

  return (
    <>
      <StepHeader glyph="clipboard" title="Clipboard History">
        {PRODUCT_NAME} can remember what you copy, so you can search it and paste it again later.
      </StepHeader>
      <div className={styles.card}>
        <div className={styles.switchRow}>
          <label className={styles.fieldLabel} htmlFor="onboarding-clipboard">
            Keep Clipboard History
          </label>
          <Switch
            id="onboarding-clipboard"
            checked={history}
            onChange={(value) => void field.save({ setting: "clipboardHistory", value })}
          />
        </div>
        {field.problem && (
          <p className={styles.problem} role="alert">
            {field.problem}
          </p>
        )}
        <ul className={styles.facts} data-muted={!history || undefined}>
          {privacy.map((fact) => (
            <li key={fact.text}>
              <Glyph name={fact.glyph} size={15} />
              {fact.text}
            </li>
          ))}
        </ul>
      </div>
    </>
  );
}
