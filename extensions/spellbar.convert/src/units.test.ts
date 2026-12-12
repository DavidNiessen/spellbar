import { expect, test } from "vitest";
import {
  convert,
  counterpart,
  findUnit,
  formatNumber,
  parseRequest,
  QUANTITIES,
  statement,
  unitById,
} from "./units";

const unit = (id: string) => {
  const found = unitById(id);
  if (!found) throw new Error(`no unit ${id}`);
  return found.unit;
};

test("units are unique and every quantity converts both ways", () => {
  const ids = QUANTITIES.flatMap((quantity) => quantity.units.map((item) => item.id));
  expect(new Set(ids).size).toBe(ids.length);
  for (const quantity of QUANTITIES) {
    for (const from of quantity.units) {
      for (const to of quantity.units) {
        expect(convert(convert(7.25, from, to), to, from)).toBeCloseTo(7.25, 9);
      }
    }
  }
});

test("every unit has a counterpart of its own quantity", () => {
  for (const quantity of QUANTITIES) {
    for (const item of quantity.units) {
      const other = counterpart({ unit: item, quantity });
      expect(other.quantity.id).toBe(quantity.id);
      expect(other.unit.id).not.toBe(item.id);
    }
  }
});

test("known conversions", () => {
  expect(convert(1, unit("mi"), unit("km"))).toBeCloseTo(1.609344, 12);
  expect(convert(100, unit("degC"), unit("degF"))).toBeCloseTo(212, 9);
  expect(convert(32, unit("degF"), unit("degC"))).toBeCloseTo(0, 9);
  expect(convert(0, unit("K"), unit("degC"))).toBeCloseTo(-273.15, 9);
  expect(convert(1, unit("GiB"), unit("MB"))).toBeCloseTo(1073.741824, 9);
  expect(convert(1, unit("lb"), unit("kg"))).toBeCloseTo(0.45359237, 12);
  expect(convert(36, unit("kmh"), unit("mps"))).toBeCloseTo(10, 12);
  expect(convert(1, unit("kWh"), unit("kcal"))).toBeCloseTo(860.4206501, 6);
});

test("finds units by symbol, name and alias, case first", () => {
  expect(findUnit("km")?.unit.id).toBe("km");
  expect(findUnit("Kilometres")?.unit.id).toBe("km");
  expect(findUnit("°F")?.unit.id).toBe("degF");
  expect(findUnit("C")?.unit.id).toBe("degC");
  expect(findUnit("MB")?.unit.id).toBe("MB");
  expect(findUnit("Cal")?.unit.id).toBe("kcal");
  expect(findUnit("cal")?.unit.id).toBe("cal");
  expect(findUnit("parsec")).toBeNull();
});

test("formats numbers for people", () => {
  expect(formatNumber(3.106855961)).toBe("3.10686");
  expect(formatNumber(1234567.891)).toBe("1,234,570");
  expect(formatNumber(-0.5)).toBe("-0.5");
  expect(formatNumber(0)).toBe("0");
  expect(formatNumber(1e-9)).toBe("1e-9");
  expect(formatNumber(2.5e20)).toBe("2.5e+20");
});

test("reads conversions typed in one line", () => {
  const request = parseRequest("5 km to mi");
  expect([request.value, request.from.unit.id, request.to?.unit.id]).toEqual([5, "km", "mi"]);
  expect(parseRequest("1,200 ft").value).toBe(1200);
  expect(parseRequest("72 °F in C").to?.unit.id).toBe("degC");
  expect(parseRequest("3.5kg").from.unit.id).toBe("kg");
  expect(parseRequest("90 km/h -> mph").to?.unit.id).toBe("mph");
  expect(() => parseRequest("five km")).toThrow("Type a number and a unit");
  expect(() => parseRequest("5 parsec")).toThrow("“parsec” is not a unit this plugin knows");
  expect(() => parseRequest("5 kg to km")).toThrow("Kilogram measures mass and Kilometre length");
  expect(statement(5, unit("km"), unit("mi"))).toBe("5 km = 3.10686 mi");
});
