// "Tip of the Day": a background command. Once an hour it makes sure today's tip is the
// command's subtitle in root search, so the tip is there whenever the bar opens. Run by hand,
// it also shows the tip in the HUD.
import { environment, showHud, updateCommandMetadata } from "@spellbar/api";
import { tipOfTheDay, tipText } from "./tips";

export default async function TipOfTheDay() {
  const text = tipText(tipOfTheDay(new Date()), environment.platform);
  await updateCommandMetadata({ subtitle: text });
  if (environment.launchType === "userInitiated") await showHud(`💡 ${text}`);
}
