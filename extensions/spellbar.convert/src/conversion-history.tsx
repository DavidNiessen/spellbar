// "Conversion History": the last conversions, to see or copy again.
import { Action, ActionPanel, confirmAlert, List, usePromise } from "@spellbar/api";
import { ConversionDetail } from "./conversion-detail";
import { clearHistory, loadHistory } from "./history";
import { convert, formatNumber, statement, unitById } from "./units";

export default function ConversionHistory() {
  const { data = [], isLoading, mutate } = usePromise(loadHistory);
  const clear = async () => {
    const sure = await confirmAlert({
      title: "Clear the conversion history?",
      primaryAction: { title: "Clear", style: "destructive" },
    });
    if (!sure) return;
    await clearHistory();
    mutate([]);
  };
  return (
    <List isLoading={isLoading} searchBarPlaceholder="Filter conversions">
      <List.EmptyView
        icon={{ glyph: "convert" }}
        title="No conversions yet"
        description="Conversions from Convert and Convert Units appear here."
      />
      {data.map((entry) => {
        const from = unitById(entry.from);
        const to = unitById(entry.to);
        if (!from || !to) return null;
        const result = convert(entry.value, from.unit, to.unit);
        return (
          <List.Item
            key={`${entry.value} ${entry.from} ${entry.to}`}
            id={`${entry.value}-${entry.from}-${entry.to}`}
            title={statement(entry.value, from.unit, to.unit)}
            subtitle={from.quantity.name}
            icon={{ glyph: "convert" }}
            accessories={[{ date: new Date(entry.at) }]}
            actions={
              <ActionPanel>
                <Action.Push
                  title="Show Conversion"
                  target={
                    <ConversionDetail
                      value={entry.value}
                      from={from.unit}
                      to={to.unit}
                      quantity={from.quantity}
                    />
                  }
                />
                <Action.Copy title="Copy Result" content={formatNumber(result)} />
                <ActionPanel.Section>
                  <Action title="Clear History" style="destructive" onAction={clear} />
                </ActionPanel.Section>
              </ActionPanel>
            }
          />
        );
      })}
    </List>
  );
}
