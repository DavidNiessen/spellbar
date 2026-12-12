// "Convert Units": a form for a value and two units, which opens the result.
import { Action, ActionPanel, Form, type FormValues, useNavigation } from "@spellbar/api";
import { ConversionDetail } from "./conversion-detail";
import { QUANTITIES, unitById } from "./units";

/** The conversion the form asks for, or errors by field. */
export function readForm(
  values: FormValues,
):
  | { ok: true; value: number; from: string; to: string }
  | { ok: false; errors: Record<string, string> } {
  const errors: Record<string, string> = {};
  const text = String(values.value ?? "")
    .trim()
    .replaceAll(",", "");
  const value = Number(text);
  if (text === "" || !Number.isFinite(value)) errors.value = "Type a number, such as 12.5";
  const from = unitById(String(values.from ?? ""));
  const to = unitById(String(values.to ?? ""));
  if (!from) errors.from = "Choose a unit";
  if (!to) errors.to = "Choose a unit";
  if (from && to && from.quantity.id !== to.quantity.id) {
    errors.to = `Choose a unit of ${from.quantity.name.toLowerCase()}, like ${from.unit.name}`;
  }
  if (Object.keys(errors).length > 0 || !from || !to) return { ok: false, errors };
  return { ok: true, value, from: from.unit.id, to: to.unit.id };
}

function UnitDropdown({
  id,
  title,
  defaultValue,
}: {
  id: string;
  title: string;
  defaultValue: string;
}) {
  return (
    <Form.Dropdown id={id} title={title} defaultValue={defaultValue} required>
      {QUANTITIES.map((quantity) => (
        <Form.Dropdown.Section key={quantity.id} title={quantity.name}>
          {quantity.units.map((unit) => (
            <Form.Dropdown.Item
              key={unit.id}
              value={unit.id}
              title={`${unit.name} (${unit.symbol})`}
            />
          ))}
        </Form.Dropdown.Section>
      ))}
    </Form.Dropdown>
  );
}

export default function ConvertUnits() {
  const { push } = useNavigation();
  const submit = (values: FormValues) => {
    const request = readForm(values);
    if (!request.ok) return { errors: request.errors };
    const from = unitById(request.from);
    const to = unitById(request.to);
    if (!from || !to) return { errors: { from: "Choose a unit" } };
    push(
      <ConversionDetail
        value={request.value}
        from={from.unit}
        to={to.unit}
        quantity={from.quantity}
      />,
    );
    return null;
  };
  return (
    <Form
      navigationTitle="Convert Units"
      description="Lengths, weights, temperatures, volumes, areas, speeds, data sizes, times, energy and pressure. Everything is worked out on this computer."
      actions={
        <ActionPanel>
          <Action.SubmitForm title="Convert" onSubmit={submit} />
        </ActionPanel>
      }
    >
      <Form.TextField id="value" title="Value" placeholder="12.5" defaultValue="1" required />
      <UnitDropdown id="from" title="From" defaultValue="km" />
      <UnitDropdown id="to" title="To" defaultValue="mi" />
    </Form>
  );
}
