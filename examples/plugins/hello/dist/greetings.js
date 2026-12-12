// Built from src/ by packages/api/scripts/build-plugin.mjs; do not edit.

// src/greetings.tsx
import { Action, ActionPanel, Detail, List, showToast, useCachedState } from "@glinto/api";
import { jsx, jsxs } from "react/jsx-runtime";
var greetings = [
  { id: "en", text: "Hello", language: "English", flag: "\u{1F1EC}\u{1F1E7}", region: "europe" },
  { id: "de", text: "Hallo", language: "German", flag: "\u{1F1E9}\u{1F1EA}", region: "europe" },
  { id: "fr", text: "Bonjour", language: "French", flag: "\u{1F1EB}\u{1F1F7}", region: "europe" },
  { id: "es", text: "Hola", language: "Spanish", flag: "\u{1F1EA}\u{1F1F8}", region: "europe" },
  { id: "it", text: "Ciao", language: "Italian", flag: "\u{1F1EE}\u{1F1F9}", region: "europe" },
  { id: "ja", text: "\u3053\u3093\u306B\u3061\u306F", language: "Japanese", flag: "\u{1F1EF}\u{1F1F5}", region: "asia" },
  { id: "sw", text: "Jambo", language: "Swahili", flag: "\u{1F1F0}\u{1F1EA}", region: "africa" }
];
var regions = { europe: "Europe", asia: "Asia", africa: "Africa" };
function GreetingDetail({ greeting }) {
  return /* @__PURE__ */ jsx(
    Detail,
    {
      navigationTitle: greeting.language,
      markdown: `# ${greeting.flag} ${greeting.text}

How people say hello in ${greeting.language}.`,
      metadata: /* @__PURE__ */ jsxs(Detail.Metadata, { children: [
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "Language", text: greeting.language }),
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "Region", text: regions[greeting.region] })
      ] }),
      actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
        /* @__PURE__ */ jsx(Action.Copy, { content: greeting.text }),
        /* @__PURE__ */ jsx(Action.Pop, {})
      ] })
    }
  );
}
function Greetings() {
  const [region, setRegion] = useCachedState("region", "all");
  const shown = greetings.filter((greeting) => region === "all" || greeting.region === region);
  return /* @__PURE__ */ jsx(
    List,
    {
      searchBarPlaceholder: "Search greetings",
      isShowingDetail: true,
      searchBarAccessory: /* @__PURE__ */ jsxs(List.Dropdown, { tooltip: "Region", value: region, onChange: setRegion, children: [
        /* @__PURE__ */ jsx(List.Dropdown.Item, { value: "all", title: "All Regions" }),
        Object.entries(regions).map(([value, title]) => /* @__PURE__ */ jsx(List.Dropdown.Item, { value, title }, value))
      ] }),
      children: /* @__PURE__ */ jsx(List.Section, { title: "Greetings", children: shown.map((greeting) => /* @__PURE__ */ jsx(
        List.Item,
        {
          id: greeting.id,
          title: greeting.text,
          subtitle: greeting.language,
          icon: greeting.flag,
          keywords: [greeting.language],
          accessories: [{ tag: greeting.id.toUpperCase() }],
          detail: /* @__PURE__ */ jsx(
            List.Item.Detail,
            {
              markdown: `# ${greeting.text}

How people say hello in ${greeting.language}.`,
              metadata: /* @__PURE__ */ jsxs(List.Item.Detail.Metadata, { children: [
                /* @__PURE__ */ jsx(List.Item.Detail.Metadata.Label, { title: "Language", text: greeting.language }),
                /* @__PURE__ */ jsx(
                  List.Item.Detail.Metadata.Label,
                  {
                    title: "Region",
                    text: regions[greeting.region]
                  }
                )
              ] })
            }
          ),
          actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
            /* @__PURE__ */ jsx(
              Action.Push,
              {
                title: "Show Greeting",
                target: /* @__PURE__ */ jsx(GreetingDetail, { greeting })
              }
            ),
            /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Greeting", content: greeting.text, shortcut: "mod+c" }),
            /* @__PURE__ */ jsx(
              Action,
              {
                title: "Say It",
                onAction: () => showToast({ title: `${greeting.flag} ${greeting.text}!` })
              }
            ),
            /* @__PURE__ */ jsx(
              Action.OpenUrl,
              {
                title: "Look Up in Wiktionary",
                shortcut: "mod+o",
                url: `https://en.wiktionary.org/wiki/${encodeURIComponent(greeting.text)}`
              }
            )
          ] })
        },
        greeting.id
      )) })
    }
  );
}
export {
  Greetings as default
};
