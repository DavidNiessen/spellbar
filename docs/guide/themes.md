# Themes

Settings › Appearance chooses light, dark or the system's appearance, and the theme. Built in:
**Spellbar** (the default), **High Contrast**, **Paper**, **Grove**, **Ember** and
**Midnight**. More are in the [store](store.md) and on the
[marketplace pages](https://davidniessen.github.io/spellbar/marketplace/).

A theme applies to every window at once, the bar, settings, widgets and the dock, and fades
over smoothly (instantly with reduced motion).

From the bar, **Change Theme** lists the installed themes with the one in use selected: the bar
takes on each theme as you move through the list, and ↵ keeps it (Esc goes back to the theme
you had). **Toggle Light and Dark** switches to the other appearance; from "system", to the
opposite of what the system shows now. Searching settings for "appearance" or "themes" finds
the Appearance page.

## Accessibility

While your system asks for more contrast, the default theme becomes High Contrast. With the
system's forced colors on, its colors win over any theme. **Reduce Motion** in Settings ›
Appearance turns off animations; Spellbar also follows the system's setting. More in
[Accessibility](accessibility.md).

## Make your own

**New Theme** copies the theme in use into the editor:

- a live preview of the bar, in light and dark, over a desktop;
- every color with a picker, **pick from the screen**, and "work it out again" from the main
  colors;
- corners, text size and font, translucency and row density;
- contrast checks for every pair of colors as you edit. A theme whose text cannot be read is
  refused; weaker pairs are flagged.

**Save** keeps it in the `themes` folder of your configuration (so it syncs), **Export** saves
the file anywhere, and **Import** reads one. **Prepare for Submission** writes everything a
marketplace needs, screenshots included; see [Themes for plugin authors](plugins/themes.md).
