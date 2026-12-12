// The "greetings" command: a list view as plain data. The @glinto/api components will
// produce the same view from JSX.
import { clipboard, showHud } from "@glinto/api";

const greetings = [
  { id: "en", text: "Hello", language: "English", flag: "🇬🇧" },
  { id: "de", text: "Hallo", language: "German", flag: "🇩🇪" },
  { id: "fr", text: "Bonjour", language: "French", flag: "🇫🇷" },
  { id: "es", text: "Hola", language: "Spanish", flag: "🇪🇸" },
  { id: "it", text: "Ciao", language: "Italian", flag: "🇮🇹" },
  { id: "ja", text: "こんにちは", language: "Japanese", flag: "🇯🇵" },
  { id: "sw", text: "Jambo", language: "Swahili", flag: "🇰🇪" },
];

export default function greetingsList() {
  return {
    type: "list",
    searchBarPlaceholder: "Search greetings",
    showDetail: true,
    items: greetings.map((greeting) => ({
      id: greeting.id,
      title: greeting.text,
      subtitle: greeting.language,
      icon: greeting.flag,
      keywords: [greeting.language],
      accessories: [{ tag: greeting.id.toUpperCase() }],
      detail: {
        markdown: `# ${greeting.text}\n\nHow people say hello in ${greeting.language}.`,
        metadata: [{ title: "Language", text: greeting.language }],
      },
      actions: [
        {
          title: "Copy Greeting",
          onAction: async () => {
            await clipboard.copy(greeting.text);
            await showHud(`Copied “${greeting.text}”`);
          },
        },
        {
          type: "open",
          title: "Look Up in Wiktionary",
          shortcut: "mod+o",
          url: `https://en.wiktionary.org/wiki/${encodeURIComponent(greeting.text)}`,
        },
      ],
    })),
  };
}
