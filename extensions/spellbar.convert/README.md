# Convert

Convert lengths, weights, temperatures, volumes, areas, speeds, data sizes, times, energy and
pressure, from a form or from one typed line. Everything is worked out on this computer; the
plugin needs no permissions.

![Convert Units](metadata/1-convert-units.png)

![The result of a conversion](metadata/2-result.png)

## Commands

| Command | What it does |
| --- | --- |
| **Convert Units** | A form: a value, a unit to convert from and one to convert to, both listed by quantity. ⌘↵ opens the result. |
| **Convert** | Takes one argument such as `5 km to mi`, `72 °F in C`, `1.5 GiB to MB` or just `3.5 kg` (then shown in the unit people usually want, here pounds). |
| **Conversion History** | The last 30 conversions; ↵ opens one again. |

The result shows the converted value large, the value in every other unit of the quantity, and
the formula. Copy the number, the number with its unit or the whole statement
(`10 km = 6.21371 mi`), or paste the number into the app you were in.

Numbers keep six significant digits for reading; **Exact** in the side panel has every digit.

## Permissions

None. Copying and pasting a result are your own actions and need no permission.

## Development

```sh
pnpm --filter spellbar-extension-convert dev
pnpm --filter spellbar-extension-convert test
pnpm marketplace:check --plugin spellbar.convert
```
