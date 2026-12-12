// Built from src/ by @spellbar/cli; do not edit.

// src/convert.tsx
import { Action as Action2, ActionPanel as ActionPanel2, Detail as Detail2 } from "@spellbar/api";

// src/conversion-detail.tsx
import { Action, ActionPanel, Detail } from "@spellbar/api";
import { useEffect } from "react";

// src/history.ts
import { LocalStorage } from "@spellbar/api";
var KEY = "history";
var HISTORY_LIMIT = 30;
async function loadHistory() {
  const text = await LocalStorage.getItem(KEY);
  try {
    return text ? JSON.parse(text) : [];
  } catch {
    return [];
  }
}
async function remember(conversion, now = Date.now()) {
  const history = await loadHistory();
  const same = (other) => other.value === conversion.value && other.from === conversion.from && other.to === conversion.to;
  const next = [{ ...conversion, at: now }, ...history.filter((other) => !same(other))];
  await LocalStorage.setItem(KEY, JSON.stringify(next.slice(0, HISTORY_LIMIT)));
}

// src/units.ts
var unit = (id, name, symbol, factor, aliases = [], offset) => ({ id, name, symbol, factor, aliases, ...offset === void 0 ? {} : { offset } });
var QUANTITIES = [
  {
    id: "length",
    name: "Length",
    units: [
      unit("mm", "Millimetre", "mm", 1e-3, ["millimeter", "millimeters", "millimetres"]),
      unit("cm", "Centimetre", "cm", 0.01, ["centimeter", "centimeters", "centimetres"]),
      unit("m", "Metre", "m", 1, ["meter", "meters", "metres"]),
      unit("km", "Kilometre", "km", 1e3, ["kilometer", "kilometers", "kilometres"]),
      unit("in", "Inch", "in", 0.0254, ["inch", "inches", '"']),
      unit("ft", "Foot", "ft", 0.3048, ["foot", "feet", "'"]),
      unit("yd", "Yard", "yd", 0.9144, ["yard", "yards"]),
      unit("mi", "Mile", "mi", 1609.344, ["mile", "miles"]),
      unit("nmi", "Nautical Mile", "nmi", 1852, ["nautical mile", "nautical miles"])
    ]
  },
  {
    id: "mass",
    name: "Mass",
    units: [
      unit("mg", "Milligram", "mg", 1e-6, ["milligram", "milligrams"]),
      unit("g", "Gram", "g", 1e-3, ["gram", "grams"]),
      unit("kg", "Kilogram", "kg", 1, ["kilogram", "kilograms", "kilo", "kilos"]),
      unit("t", "Tonne", "t", 1e3, ["tonne", "tonnes", "metric ton"]),
      unit("oz", "Ounce", "oz", 0.028349523125, ["ounce", "ounces"]),
      unit("lb", "Pound", "lb", 0.45359237, ["pound", "pounds", "lbs"]),
      unit("st", "Stone", "st", 6.35029318, ["stone", "stones"])
    ]
  },
  {
    id: "temperature",
    name: "Temperature",
    units: [
      unit("degC", "Celsius", "°C", 1, ["c", "celsius", "°c"], 273.15),
      unit("degF", "Fahrenheit", "°F", 5 / 9, ["f", "fahrenheit", "°f"], 459.67 * (5 / 9)),
      unit("K", "Kelvin", "K", 1, ["k", "kelvin"], 0)
    ]
  },
  {
    id: "volume",
    name: "Volume",
    units: [
      unit("ml", "Millilitre", "ml", 1e-3, ["milliliter", "milliliters", "millilitres", "mL"]),
      unit("l", "Litre", "l", 1, ["liter", "liters", "litres", "L"]),
      unit("m3", "Cubic Metre", "m³", 1e3, ["cubic meter", "cubic metres", "m³"]),
      unit("tsp", "Teaspoon", "tsp", 0.00492892159375, ["teaspoon", "teaspoons"]),
      unit("tbsp", "Tablespoon", "tbsp", 0.01478676478125, ["tablespoon", "tablespoons"]),
      unit("floz", "Fluid Ounce (US)", "fl oz", 0.0295735295625, [
        "fl oz",
        "fluid ounce",
        "fluid ounces"
      ]),
      unit("cup", "Cup (US)", "cup", 0.2365882365, ["cups"]),
      unit("pt", "Pint (US)", "pt", 0.473176473, ["pint", "pints"]),
      unit("gal", "Gallon (US)", "gal", 3.785411784, ["gallon", "gallons"])
    ]
  },
  {
    id: "area",
    name: "Area",
    units: [
      unit("m2", "Square Metre", "m²", 1, ["square meter", "square metres", "m²", "sqm"]),
      unit("km2", "Square Kilometre", "km²", 1e6, ["square kilometer", "km²"]),
      unit("ha", "Hectare", "ha", 1e4, ["hectare", "hectares"]),
      unit("ft2", "Square Foot", "ft²", 0.09290304, ["square foot", "square feet", "sqft", "ft²"]),
      unit("ac", "Acre", "ac", 4046.8564224, ["acre", "acres"]),
      unit("mi2", "Square Mile", "mi²", 2589988110336e-6, ["square mile", "square miles", "mi²"])
    ]
  },
  {
    id: "speed",
    name: "Speed",
    units: [
      unit("mps", "Metres per Second", "m/s", 1, ["m/s", "meters per second"]),
      unit("kmh", "Kilometres per Hour", "km/h", 1 / 3.6, ["km/h", "kph", "kilometers per hour"]),
      unit("mph", "Miles per Hour", "mph", 0.44704, ["miles per hour", "mi/h"]),
      unit("kn", "Knot", "kn", 1852 / 3600, ["knot", "knots", "kt"])
    ]
  },
  {
    id: "data",
    name: "Data",
    units: [
      unit("B", "Byte", "B", 1, ["byte", "bytes"]),
      unit("KB", "Kilobyte", "KB", 1e3, ["kilobyte", "kilobytes", "kb"]),
      unit("MB", "Megabyte", "MB", 1e3 ** 2, ["megabyte", "megabytes", "mb"]),
      unit("GB", "Gigabyte", "GB", 1e3 ** 3, ["gigabyte", "gigabytes", "gb"]),
      unit("TB", "Terabyte", "TB", 1e3 ** 4, ["terabyte", "terabytes", "tb"]),
      unit("KiB", "Kibibyte", "KiB", 1024, ["kibibyte", "kibibytes", "kib"]),
      unit("MiB", "Mebibyte", "MiB", 1024 ** 2, ["mebibyte", "mebibytes", "mib"]),
      unit("GiB", "Gibibyte", "GiB", 1024 ** 3, ["gibibyte", "gibibytes", "gib"]),
      unit("TiB", "Tebibyte", "TiB", 1024 ** 4, ["tebibyte", "tebibytes", "tib"])
    ]
  },
  {
    id: "time",
    name: "Time",
    units: [
      unit("ms", "Millisecond", "ms", 1e-3, ["millisecond", "milliseconds"]),
      unit("s", "Second", "s", 1, ["sec", "second", "seconds"]),
      unit("min", "Minute", "min", 60, ["minute", "minutes"]),
      unit("h", "Hour", "h", 3600, ["hr", "hour", "hours"]),
      unit("d", "Day", "d", 86400, ["day", "days"]),
      unit("wk", "Week", "wk", 604800, ["week", "weeks"]),
      unit("yr", "Year", "yr", 31557600, ["year", "years"])
    ]
  },
  {
    id: "energy",
    name: "Energy",
    units: [
      unit("J", "Joule", "J", 1, ["joule", "joules"]),
      unit("kJ", "Kilojoule", "kJ", 1e3, ["kilojoule", "kilojoules", "kj"]),
      unit("cal", "Calorie", "cal", 4.184, ["calorie", "calories"]),
      unit("kcal", "Kilocalorie", "kcal", 4184, ["kilocalorie", "kilocalories", "Cal"]),
      unit("Wh", "Watt-hour", "Wh", 3600, ["watt hour", "watt hours", "wh"]),
      unit("kWh", "Kilowatt-hour", "kWh", 36e5, ["kilowatt hour", "kilowatt hours", "kwh"])
    ]
  },
  {
    id: "pressure",
    name: "Pressure",
    units: [
      unit("Pa", "Pascal", "Pa", 1, ["pascal", "pascals", "pa"]),
      unit("kPa", "Kilopascal", "kPa", 1e3, ["kilopascal", "kpa"]),
      unit("bar", "Bar", "bar", 1e5, ["bars"]),
      unit("atm", "Atmosphere", "atm", 101325, ["atmosphere", "atmospheres"]),
      unit("psi", "Pound per Square Inch", "psi", 6894.757293168, ["pounds per square inch"]),
      unit("mmHg", "Millimetre of Mercury", "mmHg", 133.322387415, ["mmhg"])
    ]
  }
];
function unitById(id) {
  for (const quantity of QUANTITIES) {
    const found = quantity.units.find((candidate) => candidate.id === id);
    if (found) return { unit: found, quantity };
  }
  return null;
}
function findUnit(word) {
  const text = word.trim();
  if (!text) return null;
  const lower = text.toLowerCase();
  const all = QUANTITIES.flatMap((quantity) => quantity.units.map((unit2) => ({ unit: unit2, quantity })));
  return all.find(
    ({ unit: unit2 }) => unit2.id === text || unit2.symbol === text || unit2.aliases.includes(text)
  ) ?? all.find(
    ({ unit: unit2 }) => unit2.id.toLowerCase() === lower || unit2.symbol.toLowerCase() === lower || unit2.name.toLowerCase() === lower || unit2.aliases.some((alias) => alias.toLowerCase() === lower)
  ) ?? null;
}
function convert(value, from, to) {
  const base = value * from.factor + (from.offset ?? 0);
  return (base - (to.offset ?? 0)) / to.factor;
}
function formatNumber(value, digits = 6) {
  if (!Number.isFinite(value)) return String(value);
  if (value === 0) return "0";
  const magnitude = Math.abs(value);
  if (magnitude >= 1e15 || magnitude < 1e-6) {
    return value.toExponential(digits - 1).replace(/\.?0+e/, "e");
  }
  const rounded = Number(value.toPrecision(digits));
  const [whole = "0", fraction] = String(Math.abs(rounded)).split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return `${rounded < 0 ? "-" : ""}${grouped}${fraction ? `.${fraction}` : ""}`;
}
var COUNTERPARTS = {
  mm: "in",
  cm: "in",
  m: "ft",
  km: "mi",
  in: "cm",
  ft: "m",
  yd: "m",
  mi: "km",
  nmi: "km",
  mg: "g",
  g: "oz",
  kg: "lb",
  t: "lb",
  oz: "g",
  lb: "kg",
  st: "kg",
  degC: "degF",
  degF: "degC",
  K: "degC",
  ml: "floz",
  l: "gal",
  m3: "l",
  tsp: "ml",
  tbsp: "ml",
  floz: "ml",
  cup: "ml",
  pt: "l",
  gal: "l",
  m2: "ft2",
  km2: "mi2",
  ha: "ac",
  ft2: "m2",
  ac: "ha",
  mi2: "km2",
  mps: "kmh",
  kmh: "mph",
  mph: "kmh",
  kn: "kmh",
  B: "KB",
  KB: "KiB",
  MB: "MiB",
  GB: "GiB",
  TB: "TiB",
  KiB: "KB",
  MiB: "MB",
  GiB: "GB",
  TiB: "TB",
  ms: "s",
  s: "min",
  min: "h",
  h: "min",
  d: "h",
  wk: "d",
  yr: "d",
  J: "cal",
  kJ: "kcal",
  cal: "J",
  kcal: "kJ",
  Wh: "kJ",
  kWh: "kJ",
  Pa: "kPa",
  kPa: "psi",
  bar: "psi",
  atm: "kPa",
  psi: "kPa",
  mmHg: "kPa"
};
function counterpart(found) {
  return unitById(COUNTERPARTS[found.unit.id] ?? "") ?? found;
}
function parseRequest(text) {
  const match = /^\s*(-?[\d.,]+(?:e-?\d+)?)\s*(.+?)(?:\s+(?:to|in|as|into|->|=)\s+(.+?))?\s*$/i.exec(text);
  if (!match) throw new Error("Type a number and a unit, such as “5 km to mi”");
  const [, number = "", fromWord = "", toWord] = match;
  const value = Number(number.replaceAll(",", ""));
  if (!Number.isFinite(value)) throw new Error(`“${number}” is not a number`);
  const from = findUnit(fromWord);
  if (!from) throw new Error(`“${fromWord}” is not a unit this plugin knows`);
  if (toWord === void 0) return { value, from };
  const to = findUnit(toWord);
  if (!to) throw new Error(`“${toWord}” is not a unit this plugin knows`);
  if (to.quantity.id !== from.quantity.id) {
    throw new Error(
      `${from.unit.name} measures ${from.quantity.name.toLowerCase()} and ${to.unit.name} ${to.quantity.name.toLowerCase()}`
    );
  }
  return { value, from, to };
}
function statement(value, from, to) {
  return `${formatNumber(value)} ${from.symbol} = ${formatNumber(convert(value, from, to))} ${to.symbol}`;
}

// src/conversion-detail.tsx
import { jsx, jsxs } from "react/jsx-runtime";
function formula(from, to) {
  if (from.offset !== void 0 || to.offset !== void 0) {
    if (from.id === "degC" && to.id === "degF") return "°F = °C × 9/5 + 32";
    if (from.id === "degF" && to.id === "degC") return "°C = (°F − 32) × 5/9";
    if (from.id === "degC" && to.id === "K") return "K = °C + 273.15";
    if (from.id === "K" && to.id === "degC") return "°C = K − 273.15";
    if (from.id === "degF" && to.id === "K") return "K = (°F + 459.67) × 5/9";
    if (from.id === "K" && to.id === "degF") return "°F = K × 9/5 − 459.67";
    return `1 ${from.symbol} = 1 ${to.symbol}`;
  }
  return `1 ${from.symbol} = ${formatNumber(convert(1, from, to), 8)} ${to.symbol}`;
}
function conversionMarkdown({ value, from, to, quantity }) {
  const rows = quantity.units.filter((unit2) => unit2.id !== from.id).map((unit2) => {
    const cell = `${formatNumber(convert(value, from, unit2))} ${unit2.symbol}`;
    return `| ${unit2.id === to.id ? `**${unit2.name}**` : unit2.name} | ${unit2.id === to.id ? `**${cell}**` : cell} |`;
  });
  return [
    `# ${formatNumber(convert(value, from, to))} ${to.symbol}`,
    "",
    `${formatNumber(value)} ${from.name.toLowerCase()}${value === 1 ? "" : "s"} in ${to.name.toLowerCase()}s.`,
    "",
    `## ${formatNumber(value)} ${from.symbol} in every unit of ${quantity.name.toLowerCase()}`,
    "",
    "| Unit | Value |",
    "| --- | ---: |",
    ...rows
  ].join("\n");
}
function ConversionDetail(props) {
  const { value, from, to, quantity } = props;
  const result = convert(value, from, to);
  useEffect(() => {
    void remember({ value, from: from.id, to: to.id });
  }, [value, from.id, to.id]);
  return /* @__PURE__ */ jsx(
    Detail,
    {
      navigationTitle: statement(value, from, to),
      markdown: conversionMarkdown(props),
      metadata: /* @__PURE__ */ jsxs(Detail.Metadata, { children: [
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "Quantity", text: quantity.name }),
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "From", text: `${from.name} (${from.symbol})` }),
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "To", text: `${to.name} (${to.symbol})` }),
        /* @__PURE__ */ jsx(Detail.Metadata.Separator, {}),
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "Formula", text: formula(from, to) }),
        /* @__PURE__ */ jsx(Detail.Metadata.Label, { title: "Exact", text: String(result) })
      ] }),
      actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
        /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Result", content: formatNumber(result) }),
        /* @__PURE__ */ jsx(Action.Copy, { title: "Copy with Unit", content: `${formatNumber(result)} ${to.symbol}` }),
        /* @__PURE__ */ jsx(
          Action.Copy,
          {
            title: "Copy Statement",
            content: statement(value, from, to),
            shortcut: "mod+shift+c"
          }
        ),
        /* @__PURE__ */ jsx(
          Action.Paste,
          {
            title: "Paste Result",
            content: formatNumber(result),
            shortcut: "mod+shift+v"
          }
        )
      ] })
    }
  );
}

// src/convert.tsx
import { jsx as jsx2 } from "react/jsx-runtime";
var EXAMPLES = ["5 km to mi", "72 °F in C", "3.5 kg in lb", "1.5 GiB to MB", "90 km/h to mph"];
function Convert({ arguments: args }) {
  const text = args.expression ?? "";
  try {
    const request = parseRequest(text);
    const to = request.to ?? counterpart(request.from);
    return /* @__PURE__ */ jsx2(
      ConversionDetail,
      {
        value: request.value,
        from: request.from.unit,
        to: to.unit,
        quantity: request.from.quantity
      }
    );
  } catch (error) {
    return /* @__PURE__ */ jsx2(
      Detail2,
      {
        navigationTitle: "Convert",
        markdown: `## ${error.message}

For example:

${EXAMPLES.map((example) => `- \`${example}\``).join("\n")}`,
        actions: /* @__PURE__ */ jsx2(ActionPanel2, { children: /* @__PURE__ */ jsx2(Action2.Copy, { title: "Copy Example", content: EXAMPLES[0] ?? "" }) })
      }
    );
  }
}
export {
  Convert as default
};
