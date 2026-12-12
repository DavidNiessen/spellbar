// The "greetings" command: a list with a detail pane, a dropdown in the search bar, a pushed
// detail view and actions.
import { Action, ActionPanel, Detail, List, showToast, useCachedState } from "@spellbar/api";

interface Greeting {
  id: string;
  text: string;
  language: string;
  flag: string;
  region: "europe" | "asia" | "africa";
}

const greetings: Greeting[] = [
  { id: "en", text: "Hello", language: "English", flag: "🇬🇧", region: "europe" },
  { id: "de", text: "Hallo", language: "German", flag: "🇩🇪", region: "europe" },
  { id: "fr", text: "Bonjour", language: "French", flag: "🇫🇷", region: "europe" },
  { id: "es", text: "Hola", language: "Spanish", flag: "🇪🇸", region: "europe" },
  { id: "it", text: "Ciao", language: "Italian", flag: "🇮🇹", region: "europe" },
  { id: "ja", text: "こんにちは", language: "Japanese", flag: "🇯🇵", region: "asia" },
  { id: "sw", text: "Jambo", language: "Swahili", flag: "🇰🇪", region: "africa" },
];

const regions = { europe: "Europe", asia: "Asia", africa: "Africa" } as const;

function GreetingDetail({ greeting }: { greeting: Greeting }) {
  return (
    <Detail
      navigationTitle={greeting.language}
      markdown={`# ${greeting.flag} ${greeting.text}\n\nHow people say hello in ${greeting.language}.`}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.Label title="Language" text={greeting.language} />
          <Detail.Metadata.Label title="Region" text={regions[greeting.region]} />
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          <Action.Copy content={greeting.text} />
          <Action.Pop />
        </ActionPanel>
      }
    />
  );
}

export default function Greetings() {
  // Remembered between runs in the plugin's cache.
  const [region, setRegion] = useCachedState<string>("region", "all");
  const shown = greetings.filter((greeting) => region === "all" || greeting.region === region);
  return (
    <List
      searchBarPlaceholder="Search greetings"
      isShowingDetail
      searchBarAccessory={
        <List.Dropdown tooltip="Region" value={region} onChange={setRegion}>
          <List.Dropdown.Item value="all" title="All Regions" />
          {Object.entries(regions).map(([value, title]) => (
            <List.Dropdown.Item key={value} value={value} title={title} />
          ))}
        </List.Dropdown>
      }
    >
      <List.Section title="Greetings">
        {shown.map((greeting) => (
          <List.Item
            key={greeting.id}
            id={greeting.id}
            title={greeting.text}
            subtitle={greeting.language}
            icon={greeting.flag}
            keywords={[greeting.language]}
            accessories={[{ tag: greeting.id.toUpperCase() }]}
            detail={
              <List.Item.Detail
                markdown={`# ${greeting.text}\n\nHow people say hello in ${greeting.language}.`}
                metadata={
                  <List.Item.Detail.Metadata>
                    <List.Item.Detail.Metadata.Label title="Language" text={greeting.language} />
                    <List.Item.Detail.Metadata.Label
                      title="Region"
                      text={regions[greeting.region]}
                    />
                  </List.Item.Detail.Metadata>
                }
              />
            }
            actions={
              <ActionPanel>
                <Action.Push
                  title="Show Greeting"
                  target={<GreetingDetail greeting={greeting} />}
                />
                <Action.Copy title="Copy Greeting" content={greeting.text} shortcut="mod+c" />
                <Action
                  title="Say It"
                  onAction={() => showToast({ title: `${greeting.flag} ${greeting.text}!` })}
                />
                <Action.OpenUrl
                  title="Look Up in Wiktionary"
                  shortcut="mod+o"
                  url={`https://en.wiktionary.org/wiki/${encodeURIComponent(greeting.text)}`}
                />
              </ActionPanel>
            }
          />
        ))}
      </List.Section>
    </List>
  );
}
