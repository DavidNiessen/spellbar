import { hotkeyShortcut, Kbd } from "@spellbar/ui";
import type { ReactNode } from "react";
import { PRODUCT_NAME } from "../../brand";
import { useSettings } from "../../settings/context";
import { Path } from "../../settings/controls";
import styles from "../Onboarding.module.css";
import type { StepProps } from "../OnboardingApp";
import { StepHeader } from "./StepHeader";

/** The end: a few tips, then the bar opens. */
export function DoneStep({ access }: StepProps) {
  const { settings, platform } = useSettings();
  const hotkey = settings.bar.hotkey;
  const restartNeeded = access?.permissions.some((permission) => permission.restartNeeded);

  const tips: { keys: ReactNode; title: string; text: string }[] = [
    {
      keys: hotkey ? (
        <Kbd shortcut={hotkeyShortcut(hotkey)} platform={platform} />
      ) : (
        <Path>spellbar toggle</Path>
      ),
      title: `Open ${PRODUCT_NAME}`,
      text: "From any app, then type what you are looking for.",
    },
    {
      keys: <Kbd shortcut="mod+k" platform={platform} />,
      title: "See every action",
      text: "Press it on any result for everything it can do: reveal, copy, open with…",
    },
    {
      keys: <Kbd shortcut="mod+k" platform={platform} />,
      title: "Add an alias",
      text: "Choose Set Alias… in the actions to open anything with a few letters.",
    },
    {
      keys: <Kbd shortcut="mod+," platform={platform} />,
      title: "Change your mind",
      text: "Settings has everything from this setup, and much more.",
    },
  ];

  return (
    <>
      <StepHeader glyph="rocket" title="You're All Set">
        {restartNeeded
          ? `${PRODUCT_NAME} restarts once to use the permissions you allowed, then it's ready.`
          : `${PRODUCT_NAME} is ready. A few things worth knowing:`}
      </StepHeader>
      <ul className={styles.tips}>
        {tips.map((tip) => (
          <li key={tip.title}>
            <span className={styles.tipKeys}>{tip.keys}</span>
            <span className={styles.tipTitle}>{tip.title}</span>
            <span className={styles.tipText}>{tip.text}</span>
          </li>
        ))}
      </ul>
    </>
  );
}
