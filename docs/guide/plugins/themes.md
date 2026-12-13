# Themes

A theme is one JSON file, `theme.json`, that sets Spellbar's color roles for a light
appearance, a dark one or both, plus corners, type and density. Themes run no code and ask for
nothing. Make one in the [theme editor](../themes.md#make-your-own) or by hand.

```json
{
  "$schema": "https://davidniessen.github.io/spellbar/schemas/theme.v1.json",
  "format": 1,
  "id": "acme.night",
  "name": "Night",
  "version": "1.0.0",
  "author": "Acme",
  "description": "Deep blue with a cyan accent.",
  "license": "MIT",
  "colors": {
    "dark": {
      "panel": "#0c1120",
      "text": "#e6edff",
      "textSecondary": "#a3b0cc",
      "accent": "#38bdf8"
    }
  },
  "radius": { "panel": 10, "control": 6 },
  "font": { "family": "Inter", "size": 13 },
  "vibrancy": 0.6,
  "density": "compact"
}
```

## Colors

Per appearance, `panel`, `text`, `textSecondary` and `accent` are required. The rest are
worked out from them when left out: `surface`, `surfaceRaised`, `border`, `separator`,
`hover`, `selection`, `textTertiary`, `placeholder`, `accentContrast`, `success`, `warning`
and `danger`. Values are hex or `rgb()`/`rgba()`. A theme with one appearance shows it whatever
the system's appearance is.

## Bounds

| Key | Range |
| --- | --- |
| `radius.panel` | 0–24 px |
| `radius.control` | 0–16 px |
| `font.size` | 12–16 px; the type scale follows |
| `font.family` | a font name; the system font is always the fallback |
| `vibrancy` | 0–1: how much of the desktop shows through where the system blurs it |
| `density` | `comfortable` or `compact` |

## Contrast

Contrast is measured the way people see it: translucent colors over the panel, the panel over
a desktop of its appearance.

- Text on the panel, raised surfaces and the selection must reach 4.5:1; secondary text and
  text on the accent 3:1. Below that the theme is refused.
- Below the AA target, and for tertiary text, placeholders, the accent and the status colors
  below 3:1, you get a warning.
- `"highContrast": true` holds the theme to AAA: 7:1 for text, 4.5:1 for the rest, 3:1 for
  borders, as errors.

Check a file with `spellbar-plugin theme check theme.json`; the editor checks as you go.

## Publishing

In a [marketplace](marketplaces.md), list the theme under `themes` with a folder holding
`theme.json`, a README, a CHANGELOG and one to six screenshots in `metadata/`. The editor's
**Prepare for Submission** writes exactly that folder, screenshots of each appearance included.
For the official marketplace, see [its contribution guide](../../../extensions/CONTRIBUTING.md).
