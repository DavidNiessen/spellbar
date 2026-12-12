// "Convert": a conversion typed as one argument, "5 km to mi", shown as its result.
import { Action, ActionPanel, Detail } from "@spellbar/api";
import { ConversionDetail } from "./conversion-detail";
import { counterpart, parseRequest } from "./units";

const EXAMPLES = ["5 km to mi", "72 °F in C", "3.5 kg in lb", "1.5 GiB to MB", "90 km/h to mph"];

export default function Convert({ arguments: args }: { arguments: { expression?: string } }) {
  const text = args.expression ?? "";
  try {
    const request = parseRequest(text);
    // Without a target unit, the unit people usually want: miles for kilometres and so on.
    const to = request.to ?? counterpart(request.from);
    return (
      <ConversionDetail
        value={request.value}
        from={request.from.unit}
        to={to.unit}
        quantity={request.from.quantity}
      />
    );
  } catch (error) {
    return (
      <Detail
        navigationTitle="Convert"
        markdown={`## ${(error as Error).message}\n\nFor example:\n\n${EXAMPLES.map((example) => `- \`${example}\``).join("\n")}`}
        actions={
          <ActionPanel>
            <Action.Copy title="Copy Example" content={EXAMPLES[0] ?? ""} />
          </ActionPanel>
        }
      />
    );
  }
}
