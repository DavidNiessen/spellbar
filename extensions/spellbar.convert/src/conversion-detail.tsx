// The result of a conversion: the answer, the value in every unit of its quantity, and how
// it was worked out.
import { Action, ActionPanel, Detail } from "@spellbar/api";
import { useEffect } from "react";
import { remember } from "./history";
import { convert, formatNumber, type Quantity, statement, type Unit } from "./units";

export interface ConversionProps {
  value: number;
  from: Unit;
  to: Unit;
  quantity: Quantity;
}

/** How the conversion is worked out, for the metadata panel. */
export function formula(from: Unit, to: Unit): string {
  if (from.offset !== undefined || to.offset !== undefined) {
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

export function conversionMarkdown({ value, from, to, quantity }: ConversionProps): string {
  const rows = quantity.units
    .filter((unit) => unit.id !== from.id)
    .map((unit) => {
      const cell = `${formatNumber(convert(value, from, unit))} ${unit.symbol}`;
      return `| ${unit.id === to.id ? `**${unit.name}**` : unit.name} | ${unit.id === to.id ? `**${cell}**` : cell} |`;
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
    ...rows,
  ].join("\n");
}

export function ConversionDetail(props: ConversionProps) {
  const { value, from, to, quantity } = props;
  const result = convert(value, from, to);
  useEffect(() => {
    void remember({ value, from: from.id, to: to.id });
  }, [value, from.id, to.id]);
  return (
    <Detail
      navigationTitle={statement(value, from, to)}
      markdown={conversionMarkdown(props)}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.Label title="Quantity" text={quantity.name} />
          <Detail.Metadata.Label title="From" text={`${from.name} (${from.symbol})`} />
          <Detail.Metadata.Label title="To" text={`${to.name} (${to.symbol})`} />
          <Detail.Metadata.Separator />
          <Detail.Metadata.Label title="Formula" text={formula(from, to)} />
          <Detail.Metadata.Label title="Exact" text={String(result)} />
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          <Action.Copy title="Copy Result" content={formatNumber(result)} />
          <Action.Copy title="Copy with Unit" content={`${formatNumber(result)} ${to.symbol}`} />
          <Action.Copy
            title="Copy Statement"
            content={statement(value, from, to)}
            shortcut="mod+shift+c"
          />
          <Action.Paste
            title="Paste Result"
            content={formatNumber(result)}
            shortcut="mod+shift+v"
          />
        </ActionPanel>
      }
    />
  );
}
