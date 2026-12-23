import { Select } from "@web/components/Form/Select";
import { LuX } from "react-icons/lu";

/** Picked items as chips, and a list to pick more from. */
export function Picks({
  label,
  placeholder,
  value,
  title,
  options,
  error,
  onChange,
}: {
  label: string;
  placeholder: string;
  value: string[];
  title: (id: string) => string;
  /** What can be picked; picked items are left out. */
  options: { id: string; label: string }[];
  error?: string;
  onChange: (value: string[]) => void;
}) {
  const offered = options.filter((option) => !value.includes(option.id));
  return (
    <>
      <ul className="flex flex-wrap gap-1.5 empty:hidden">
        {value.map((id) => (
          <li key={id} className="chip bg-raised pr-1 font-medium">
            <span className="truncate">{title(id)}</span>
            <button
              type="button"
              aria-label={`Remove ${title(id)}`}
              className="flex size-5 items-center justify-center rounded hover:bg-line pointer-coarse:size-8"
              onClick={() => onChange(value.filter((item) => item !== id))}
            >
              <LuX aria-hidden />
            </button>
          </li>
        ))}
      </ul>
      <Select
        label={label}
        value=""
        error={error}
        disabled={offered.length === 0}
        onChange={(event) => onChange([...value, event.target.value])}
      >
        <option value="">{placeholder}</option>
        {offered.map((option) => (
          <option key={option.id} value={option.id}>
            {option.label}
          </option>
        ))}
      </Select>
    </>
  );
}
