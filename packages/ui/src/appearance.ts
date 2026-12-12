/** The user's appearance preference. */
export type AppearancePreference = "system" | "light" | "dark";

/**
 * Sets `data-theme` on the document element from the preference, following the system
 * appearance live when the preference is "system". Returns a function that stops following.
 */
export function applyAppearance(
  preference: AppearancePreference,
  root: HTMLElement = document.documentElement,
): () => void {
  if (preference !== "system") {
    root.dataset.theme = preference;
    return () => {};
  }
  const query = window.matchMedia("(prefers-color-scheme: light)");
  const update = () => {
    root.dataset.theme = query.matches ? "light" : "dark";
  };
  update();
  query.addEventListener("change", update);
  return () => query.removeEventListener("change", update);
}

/**
 * Turns animations off with `data-reduce-motion` on the document element when the user asked
 * for it in Spellbar's settings. The system's reduce-motion setting applies either way, through
 * the `prefers-reduced-motion` media query in the tokens.
 */
export function applyReducedMotion(
  reduce: boolean,
  root: HTMLElement = document.documentElement,
): void {
  if (reduce) root.dataset.reduceMotion = "";
  else delete root.dataset.reduceMotion;
}
