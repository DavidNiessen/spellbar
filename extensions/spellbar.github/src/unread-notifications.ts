// "Unread Notifications": counts unread notifications in the background and shows the count
// under the command in root search.
import { LocalStorage, updateCommandMetadata } from "@spellbar/api";
import { notifications } from "./github";

export default async function UnreadNotifications() {
  const unread = await notifications(false);
  const count = unread.filter((notification) => notification.unread).length;
  await LocalStorage.setItem("unread-count", count);
  await updateCommandMetadata({
    subtitle: count === 0 ? "No unread notifications" : `${count} unread`,
  });
}
