import { Glyph, type GlyphName } from "@glinto/ui";
import logo from "../../../../../assets/brand/logo.svg";
import { PRODUCT_NAME } from "../../brand";
import styles from "../Onboarding.module.css";

const HIGHLIGHTS: readonly { glyph: GlyphName; title: string; text: string }[] = [
  {
    glyph: "search",
    title: "One bar for everything",
    text: "Apps, files, commands, answers and settings, a hotkey away.",
  },
  {
    glyph: "clipboard",
    title: "The small tools, built in",
    text: "Clipboard history, snippets, window layouts, emoji and a calculator.",
  },
  {
    glyph: "lock",
    title: "Yours alone",
    text: "No account, no cloud, no tracking. Everything stays on this computer.",
  },
];

export function WelcomeStep() {
  return (
    <div className={styles.welcome}>
      <img className={styles.logo} src={logo} alt="" width={88} height={88} />
      <h1 className={styles.welcomeTitle} tabIndex={-1}>
        Welcome to {PRODUCT_NAME}
      </h1>
      <p className={styles.lead}>
        A few choices and {PRODUCT_NAME} is ready. Every one of them can be changed later in
        Settings.
      </p>
      <ul className={styles.highlights}>
        {HIGHLIGHTS.map((item) => (
          <li key={item.title}>
            <span className={styles.highlightIcon} aria-hidden="true">
              <Glyph name={item.glyph} size={18} />
            </span>
            <span className={styles.highlightTitle}>{item.title}</span>
            <span className={styles.highlightText}>{item.text}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
