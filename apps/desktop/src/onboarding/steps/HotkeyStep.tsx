import { HotkeyRecorder, hotkeyShortcut, Kbd } from "@spellbar/ui";
import { CircleCheck } from "lucide-react";
import { useEffect, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../../settings/context";
import { Button, describedBy, Path } from "../../settings/controls";
import { useField } from "../../settings/useField";
import { suggestedHotkeys } from "../flow";
import styles from "../Onboarding.module.css";
import type { StepProps } from "../OnboardingApp";
import { StepHeader } from "./StepHeader";

/**
 * The bar's hotkey (BAR-1): record one or pick a suggestion, each checked against other
 * items and applications like in the settings, then try it: while this step is open the
 * hotkey reports here instead of opening the bar.
 */
export function HotkeyStep({ backend, access }: StepProps) {
  const { settings, platform } = useSettings();
  const field = useField("bar.hotkey");
  const current = settings.bar.hotkey;
  const [triedWith, setTriedWith] = useState<string | null>(null);
  const [taken, setTaken] = useState<Record<string, string | null>>({});
  const suggestions = suggestedHotkeys(platform);

  useEffect(() => {
    void backend.listenForBarHotkey(true).catch(() => {});
    const stop = backend.onBarHotkeyPressed(setTriedWith);
    return () => {
      stop();
      void backend.listenForBarHotkey(false).catch(() => {});
    };
  }, [backend]);

  // Which suggestions another item or application already has.
  // biome-ignore lint/correctness/useExhaustiveDependencies: checked again when the hotkey changes.
  useEffect(() => {
    let cancelled = false;
    for (const hotkey of suggestions) {
      backend
        .checkBarHotkey(hotkey)
        .then((reason) => {
          if (!cancelled) setTaken((before) => ({ ...before, [hotkey]: reason }));
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [backend, current]);

  const tried = triedWith !== null && triedWith === current;
  const wayland = access?.session === "wayland";

  return (
    <>
      <StepHeader glyph="keyboard" title="Pick Your Hotkey">
        This key combination opens {PRODUCT_NAME} from any app. Press it again to close it.
      </StepHeader>
      <div className={styles.card}>
        <div className={styles.hotkeyRow}>
          <label className={styles.fieldLabel} htmlFor="onboarding-hotkey">
            {PRODUCT_NAME} Hotkey
          </label>
          <div className={styles.hotkeyControl}>
            <HotkeyRecorder
              control={{
                id: "onboarding-hotkey",
                ...describedBy("onboarding-hotkey", { problem: field.problem }),
              }}
              label={`${PRODUCT_NAME} Hotkey`}
              value={current}
              placeholder="Click and press keys"
              required={false}
              platform={platform}
              onChange={(value) => void field.save({ setting: "hotkey", value })}
            />
          </div>
        </div>
        {field.problem && (
          <p className={styles.problem} id="onboarding-hotkey-problem" role="alert">
            {field.problem}
          </p>
        )}
        <div className={styles.suggestions}>
          <span className={styles.fieldHint}>Or choose:</span>
          {suggestions.map((hotkey) => {
            const reason = hotkey === current ? null : (taken[hotkey] ?? null);
            return (
              <Button
                key={hotkey}
                className={styles.suggestion}
                aria-pressed={hotkey === current}
                disabled={Boolean(reason)}
                title={reason ?? undefined}
                aria-label={reason ? `${hotkey}: ${reason}` : hotkey}
                onClick={() => void field.save({ setting: "hotkey", value: hotkey })}
              >
                <Kbd shortcut={hotkeyShortcut(hotkey)} platform={platform} />
              </Button>
            );
          })}
        </div>
      </div>
      <div className={styles.tryIt} data-tried={tried || undefined} aria-live="polite">
        {!current ? (
          <p>
            Without a hotkey, open {PRODUCT_NAME} with <Path>spellbar toggle</Path> or a shortcut
            you bind to it in your system's keyboard settings.
          </p>
        ) : tried ? (
          <p className={styles.tryItDone}>
            <CircleCheck size={18} aria-hidden="true" />
            It works. That's how you open {PRODUCT_NAME} from anywhere.
          </p>
        ) : (
          <p>
            Try it now: press{" "}
            <span className={styles.tryKey}>
              <Kbd shortcut={hotkeyShortcut(current)} platform={platform} />
            </span>
          </p>
        )}
        {wayland && current && !tried && (
          <p className={styles.fieldHint}>
            On Wayland, if nothing happens, add a shortcut in your desktop's keyboard settings that
            runs <Path>spellbar toggle</Path>.
          </p>
        )}
      </div>
    </>
  );
}
