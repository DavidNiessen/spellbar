// Units and their conversion. Every unit is a factor of its quantity's base unit, except
// temperatures, which also have an offset.

export interface Unit {
  /** Identifies the unit: `km`, `degF`. */
  id: string;
  /** Name for people: "Kilometre". */
  name: string;
  /** Symbol shown with numbers: "km", "°F". */
  symbol: string;
  /** Other words people type for it. */
  aliases: string[];
  /** Base units in one of this unit. */
  factor: number;
  /** Added after the factor (temperatures only). */
  offset?: number;
}

export interface Quantity {
  id: string;
  name: string;
  units: Unit[];
}

const unit = (
  id: string,
  name: string,
  symbol: string,
  factor: number,
  aliases: string[] = [],
  offset?: number,
): Unit => ({ id, name, symbol, factor, aliases, ...(offset === undefined ? {} : { offset }) });

export const QUANTITIES: Quantity[] = [
  {
    id: "length",
    name: "Length",
    units: [
      unit("mm", "Millimetre", "mm", 0.001, ["millimeter", "millimeters", "millimetres"]),
      unit("cm", "Centimetre", "cm", 0.01, ["centimeter", "centimeters", "centimetres"]),
      unit("m", "Metre", "m", 1, ["meter", "meters", "metres"]),
      unit("km", "Kilometre", "km", 1000, ["kilometer", "kilometers", "kilometres"]),
      unit("in", "Inch", "in", 0.0254, ["inch", "inches", '"']),
      unit("ft", "Foot", "ft", 0.3048, ["foot", "feet", "'"]),
      unit("yd", "Yard", "yd", 0.9144, ["yard", "yards"]),
      unit("mi", "Mile", "mi", 1609.344, ["mile", "miles"]),
      unit("nmi", "Nautical Mile", "nmi", 1852, ["nautical mile", "nautical miles"]),
    ],
  },
  {
    id: "mass",
    name: "Mass",
    units: [
      unit("mg", "Milligram", "mg", 0.000001, ["milligram", "milligrams"]),
      unit("g", "Gram", "g", 0.001, ["gram", "grams"]),
      unit("kg", "Kilogram", "kg", 1, ["kilogram", "kilograms", "kilo", "kilos"]),
      unit("t", "Tonne", "t", 1000, ["tonne", "tonnes", "metric ton"]),
      unit("oz", "Ounce", "oz", 0.028349523125, ["ounce", "ounces"]),
      unit("lb", "Pound", "lb", 0.45359237, ["pound", "pounds", "lbs"]),
      unit("st", "Stone", "st", 6.35029318, ["stone", "stones"]),
    ],
  },
  {
    id: "temperature",
    name: "Temperature",
    units: [
      unit("degC", "Celsius", "°C", 1, ["c", "celsius", "°c"], 273.15),
      unit("degF", "Fahrenheit", "°F", 5 / 9, ["f", "fahrenheit", "°f"], 459.67 * (5 / 9)),
      unit("K", "Kelvin", "K", 1, ["k", "kelvin"], 0),
    ],
  },
  {
    id: "volume",
    name: "Volume",
    units: [
      unit("ml", "Millilitre", "ml", 0.001, ["milliliter", "milliliters", "millilitres", "mL"]),
      unit("l", "Litre", "l", 1, ["liter", "liters", "litres", "L"]),
      unit("m3", "Cubic Metre", "m³", 1000, ["cubic meter", "cubic metres", "m³"]),
      unit("tsp", "Teaspoon", "tsp", 0.00492892159375, ["teaspoon", "teaspoons"]),
      unit("tbsp", "Tablespoon", "tbsp", 0.01478676478125, ["tablespoon", "tablespoons"]),
      unit("floz", "Fluid Ounce (US)", "fl oz", 0.0295735295625, [
        "fl oz",
        "fluid ounce",
        "fluid ounces",
      ]),
      unit("cup", "Cup (US)", "cup", 0.2365882365, ["cups"]),
      unit("pt", "Pint (US)", "pt", 0.473176473, ["pint", "pints"]),
      unit("gal", "Gallon (US)", "gal", 3.785411784, ["gallon", "gallons"]),
    ],
  },
  {
    id: "area",
    name: "Area",
    units: [
      unit("m2", "Square Metre", "m²", 1, ["square meter", "square metres", "m²", "sqm"]),
      unit("km2", "Square Kilometre", "km²", 1_000_000, ["square kilometer", "km²"]),
      unit("ha", "Hectare", "ha", 10_000, ["hectare", "hectares"]),
      unit("ft2", "Square Foot", "ft²", 0.09290304, ["square foot", "square feet", "sqft", "ft²"]),
      unit("ac", "Acre", "ac", 4046.8564224, ["acre", "acres"]),
      unit("mi2", "Square Mile", "mi²", 2_589_988.110336, ["square mile", "square miles", "mi²"]),
    ],
  },
  {
    id: "speed",
    name: "Speed",
    units: [
      unit("mps", "Metres per Second", "m/s", 1, ["m/s", "meters per second"]),
      unit("kmh", "Kilometres per Hour", "km/h", 1 / 3.6, ["km/h", "kph", "kilometers per hour"]),
      unit("mph", "Miles per Hour", "mph", 0.44704, ["miles per hour", "mi/h"]),
      unit("kn", "Knot", "kn", 1852 / 3600, ["knot", "knots", "kt"]),
    ],
  },
  {
    id: "data",
    name: "Data",
    units: [
      unit("B", "Byte", "B", 1, ["byte", "bytes"]),
      unit("KB", "Kilobyte", "KB", 1000, ["kilobyte", "kilobytes", "kb"]),
      unit("MB", "Megabyte", "MB", 1000 ** 2, ["megabyte", "megabytes", "mb"]),
      unit("GB", "Gigabyte", "GB", 1000 ** 3, ["gigabyte", "gigabytes", "gb"]),
      unit("TB", "Terabyte", "TB", 1000 ** 4, ["terabyte", "terabytes", "tb"]),
      unit("KiB", "Kibibyte", "KiB", 1024, ["kibibyte", "kibibytes", "kib"]),
      unit("MiB", "Mebibyte", "MiB", 1024 ** 2, ["mebibyte", "mebibytes", "mib"]),
      unit("GiB", "Gibibyte", "GiB", 1024 ** 3, ["gibibyte", "gibibytes", "gib"]),
      unit("TiB", "Tebibyte", "TiB", 1024 ** 4, ["tebibyte", "tebibytes", "tib"]),
    ],
  },
  {
    id: "time",
    name: "Time",
    units: [
      unit("ms", "Millisecond", "ms", 0.001, ["millisecond", "milliseconds"]),
      unit("s", "Second", "s", 1, ["sec", "second", "seconds"]),
      unit("min", "Minute", "min", 60, ["minute", "minutes"]),
      unit("h", "Hour", "h", 3600, ["hr", "hour", "hours"]),
      unit("d", "Day", "d", 86_400, ["day", "days"]),
      unit("wk", "Week", "wk", 604_800, ["week", "weeks"]),
      unit("yr", "Year", "yr", 31_557_600, ["year", "years"]),
    ],
  },
  {
    id: "energy",
    name: "Energy",
    units: [
      unit("J", "Joule", "J", 1, ["joule", "joules"]),
      unit("kJ", "Kilojoule", "kJ", 1000, ["kilojoule", "kilojoules", "kj"]),
      unit("cal", "Calorie", "cal", 4.184, ["calorie", "calories"]),
      unit("kcal", "Kilocalorie", "kcal", 4184, ["kilocalorie", "kilocalories", "Cal"]),
      unit("Wh", "Watt-hour", "Wh", 3600, ["watt hour", "watt hours", "wh"]),
      unit("kWh", "Kilowatt-hour", "kWh", 3_600_000, ["kilowatt hour", "kilowatt hours", "kwh"]),
    ],
  },
  {
    id: "pressure",
    name: "Pressure",
    units: [
      unit("Pa", "Pascal", "Pa", 1, ["pascal", "pascals", "pa"]),
      unit("kPa", "Kilopascal", "kPa", 1000, ["kilopascal", "kpa"]),
      unit("bar", "Bar", "bar", 100_000, ["bars"]),
      unit("atm", "Atmosphere", "atm", 101_325, ["atmosphere", "atmospheres"]),
      unit("psi", "Pound per Square Inch", "psi", 6894.757293168, ["pounds per square inch"]),
      unit("mmHg", "Millimetre of Mercury", "mmHg", 133.322387415, ["mmhg"]),
    ],
  },
];

/** A unit with its quantity. */
export interface Found {
  unit: Unit;
  quantity: Quantity;
}

/** The unit with this ID. */
export function unitById(id: string): Found | null {
  for (const quantity of QUANTITIES) {
    const found = quantity.units.find((candidate) => candidate.id === id);
    if (found) return { unit: found, quantity };
  }
  return null;
}

/** The unit a word names: its ID or symbol (case first, then any case), name or alias. */
export function findUnit(word: string): Found | null {
  const text = word.trim();
  if (!text) return null;
  const lower = text.toLowerCase();
  const all = QUANTITIES.flatMap((quantity) => quantity.units.map((unit) => ({ unit, quantity })));
  return (
    all.find(
      ({ unit }) => unit.id === text || unit.symbol === text || unit.aliases.includes(text),
    ) ??
    all.find(
      ({ unit }) =>
        unit.id.toLowerCase() === lower ||
        unit.symbol.toLowerCase() === lower ||
        unit.name.toLowerCase() === lower ||
        unit.aliases.some((alias) => alias.toLowerCase() === lower),
    ) ??
    null
  );
}

/** `value` in `from` expressed in `to`; both must measure the same quantity. */
export function convert(value: number, from: Unit, to: Unit): number {
  const base = value * from.factor + (from.offset ?? 0);
  return (base - (to.offset ?? 0)) / to.factor;
}

/** A number for people: at most `digits` significant digits, no trailing zeros, grouped. */
export function formatNumber(value: number, digits = 6): string {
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

/** The unit a value is usually wanted in when no target is typed: metric and imperial pairs. */
const COUNTERPARTS: Record<string, string> = {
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
  mmHg: "kPa",
};

/** The unit to show `found` in when nothing else is asked for. */
export function counterpart(found: Found): Found {
  return unitById(COUNTERPARTS[found.unit.id] ?? "") ?? found;
}

/** A conversion asked for in words. */
export interface Request {
  value: number;
  from: Found;
  /** Absent when the text names no target: every unit of the quantity is shown. */
  to?: Found;
}

/**
 * Reads "5 km to mi", "72 °F in C", "3.5kg", "1,200 ft": a number, a unit, and optionally
 * "to" or "in" and another unit. Throws with a reason when it cannot.
 */
export function parseRequest(text: string): Request {
  const match =
    /^\s*(-?[\d.,]+(?:e-?\d+)?)\s*(.+?)(?:\s+(?:to|in|as|into|->|=)\s+(.+?))?\s*$/i.exec(text);
  if (!match) throw new Error("Type a number and a unit, such as “5 km to mi”");
  const [, number = "", fromWord = "", toWord] = match;
  const value = Number(number.replaceAll(",", ""));
  if (!Number.isFinite(value)) throw new Error(`“${number}” is not a number`);
  const from = findUnit(fromWord);
  if (!from) throw new Error(`“${fromWord}” is not a unit this plugin knows`);
  if (toWord === undefined) return { value, from };
  const to = findUnit(toWord);
  if (!to) throw new Error(`“${toWord}” is not a unit this plugin knows`);
  if (to.quantity.id !== from.quantity.id) {
    throw new Error(
      `${from.unit.name} measures ${from.quantity.name.toLowerCase()} and ${to.unit.name} ${to.quantity.name.toLowerCase()}`,
    );
  }
  return { value, from, to };
}

/** "5 km = 3.10686 mi". */
export function statement(value: number, from: Unit, to: Unit): string {
  return `${formatNumber(value)} ${from.symbol} = ${formatNumber(convert(value, from, to))} ${to.symbol}`;
}
