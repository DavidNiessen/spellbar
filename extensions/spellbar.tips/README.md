# Spellbar Tips

Learn Spellbar a little at a time: a tip in the HUD whenever you ask, and a tip of the day
under its command in root search.

This plugin is also the smallest example of commands without a view: a `no-view` command and
a `background` command, preferences, storage and the root search subtitle.

![Tip of the Day in root search](metadata/1-tip-of-the-day.png)

## Commands

| Command | Mode | What it does |
| --- | --- | --- |
| **Show Spellbar Tip** | no-view | Shows a tip in the HUD and closes. Each run shows the next tip, or a random one (the command's **Order** setting). |
| **Tip of the Day** | background, hourly | Puts today's tip under the command in root search, so it is there when the bar opens. Run by hand, it also shows the tip in the HUD. |

## Permissions

None. The plugin keeps which tip it showed last in its own storage.

## Development

```sh
pnpm --filter spellbar-extension-tips test
pnpm marketplace:check --plugin spellbar.tips
```
