import { signalColor } from "@crab/shared/logic/ports";
import { isSelectableVariableType, variablePortTy, variableTypeChoices } from "@crab/shared/logic/tags";

export function VariableTypeSelect({ label, value, onChange, className }: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  className: string;
}) {
  const color = signalColor(variablePortTy(value));
  return (
    <select aria-label={label} value={value} className={className}
      style={{ color, borderColor: color }} onChange={e => onChange(e.target.value)}>
      {variableTypeChoices(value).map(type => (
        <option key={type} value={type} disabled={!isSelectableVariableType(type)}
          style={{ color: signalColor(variablePortTy(type)), backgroundColor: "var(--background)" }}>
          {type}
        </option>
      ))}
    </select>
  );
}
