// "Show Spellbar Tip": a no-view command. It shows a tip in the HUD and closes; the next run
// shows the next tip (or a random one, as the preference says).
import { environment, getPreferenceValues, LocalStorage, showHud } from "@spellbar/api";
import { nextTip, randomTip, tipText } from "./tips";

interface Preferences {
  order?: "sequential" | "random";
}

export default async function ShowTip() {
  const { order = "sequential" } = getPreferenceValues<Preferences>();
  const last = await LocalStorage.getItem<string>("last-tip");
  const tip = order === "random" ? randomTip(last, Math.random()) : nextTip(last);
  await LocalStorage.setItem("last-tip", tip.id);
  await showHud(`💡 ${tipText(tip, environment.platform)}`);
}
