// The "say-hello" command. Written by hand while @glinto/cli does not exist yet; later
// `glinto build` writes this file from src/.
import { clipboard, getPreferenceValues, showHud } from "@glinto/api";

export default async function sayHello({ arguments: args }) {
  const { greeting } = getPreferenceValues();
  const name = args.name?.trim() || "world";
  const text = `${greeting}, ${name}!`;
  await clipboard.copy(text);
  await showHud(`Copied “${text}”`);
}
