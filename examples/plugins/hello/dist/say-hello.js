// Built from src/ by @glinto/cli; do not edit.

// src/say-hello.ts
import { clipboard, getPreferenceValues, showHud } from "@glinto/api";
async function sayHello({ arguments: args }) {
  const { greeting } = getPreferenceValues();
  const name = args.name?.trim() || "world";
  const text = `${greeting}, ${name}!`;
  await clipboard.copy(text);
  await showHud(`Copied “${text}”`);
}
export {
  sayHello as default
};
