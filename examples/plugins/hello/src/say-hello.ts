// The "say-hello" command: no view. It reads a preference and its argument, copies a
// greeting (the first time, Spellbar asks whether the plugin may write to the clipboard) and
// confirms in the HUD.
import { clipboard, getPreferenceValues, showHud } from "@spellbar/api";

interface Preferences {
  greeting: string;
}

export default async function sayHello({ arguments: args }: { arguments: { name?: string } }) {
  const { greeting } = getPreferenceValues<Preferences>();
  const name = args.name?.trim() || "world";
  const text = `${greeting}, ${name}!`;
  await clipboard.copy(text);
  await showHud(`Copied “${text}”`);
}
