// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

// src/say-hello.ts
import { clipboard, getPreferenceValues, showHud } from "@glinto/api";
async function sayHello({ arguments: args }) {
  const { greeting } = getPreferenceValues();
  const name = args.name?.trim() || "world";
  const text = `${greeting}, ${name}!`;
  await clipboard.copy(text);
  await showHud(`Copied \u201C${text}\u201D`);
}
export {
  sayHello as default
};
