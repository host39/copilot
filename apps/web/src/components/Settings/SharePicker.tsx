import { SHARES, type Share } from "@web/routes/settings/sharing";
import { useId } from "react";

type SharePickerProps = {
  value: Share;
  onChange: (value: Share) => void;
  disabled?: boolean;
};

/** Who may use a connection or tool server: private, everyone, or selected users. */
export function SharePicker({ value, onChange, disabled = false }: SharePickerProps) {
  const name = useId();
  return (
    <fieldset disabled={disabled}>
      <legend className="field-label">Who can use it</legend>
      <div className="mt-2 grid gap-2 sm:grid-cols-3">
        {SHARES.map((option) => (
          <label key={option.value} className="choice-card choice-option">
            <input
              type="radio"
              name={name}
              value={option.value}
              checked={value === option.value}
              onChange={() => onChange(option.value)}
              className="sr-only"
            />
            <span className="font-medium">{option.label}</span>
            <span className="text-muted">{option.hint}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
