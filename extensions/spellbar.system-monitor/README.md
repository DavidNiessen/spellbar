# System Monitor

Live charts of how busy your computer is, as widgets for the bar, the desktop and the dock,
and a system overview in the bar.

![CPU, memory and network charts](metadata/1-widgets.png)

## Widgets

| Widget | Shows |
| --- | --- |
| **CPU Chart** | Processor use over the last two minutes, with the current share. |
| **Memory Chart** | Memory in use over the last two minutes, with used and total memory. |
| **Network Chart** | Download (blue) and upload (orange) speed over the last two minutes. |
| **System Load** | Processor and memory use now as a gauge or tiles, renewed every minute. |

The three charts are canvas widgets: each reads the load every two seconds while it is on
screen and keeps its line between showings, so a pinned desktop chart picks up where it left
off. **System Load** is a template widget and costs nothing between its renders.

## Commands

- **System Overview**: processor, memory and network use now, updated every two seconds while
  it is open, with the average processor use since it opened. **Copy Summary** copies one line
  such as `CPU 12% · Memory 8.0 GB of 16.0 GB (50%) · ↓ 1.5 MB/s ↑ 40.0 KB/s`.

## Permissions

- `system.stats`: reads processor use, memory use and network throughput (bytes sent and
  received over all interfaces but loopback). Nothing about processes, files or what is sent
  is visible to the plugin, and it sends nothing anywhere: it has no network access.

Widgets never ask for permissions themselves. Run **System Overview** once and choose
**Always Allow**; until then the widgets say so.

## Development

```sh
pnpm --filter spellbar-extension-system-monitor dev
pnpm --filter spellbar-extension-system-monitor test
pnpm marketplace:check --plugin spellbar.system-monitor
```
