import type { Transport } from "@copilot/contracts";

type TransportPickerProps = {
  value: Transport;
  /** The kinds this user can add here. */
  kinds: readonly Transport[];
  onChange: (value: Transport) => void;
};

const OPTIONS: { value: Transport; label: string; hint: string }[] = [
  { value: "http", label: "Remote Server", hint: "An MCP server at an http or https address." },
  {
    value: "stdio",
    label: "Program on This Server",
    hint: "stdio: Copilot starts the program for each thread and talks to it over stdin and stdout.",
  },
  {
    value: "device",
    label: "Program on This Computer",
    hint: "stdio: this app starts the program for each of your threads. Its tools work while the app is open here.",
  },
];

/**
 * Where a new tool server is: at an address, a program the Copilot server starts (administrators),
 * or one on this computer (the Linux app). Nothing to choose from shows nothing.
 */
export function TransportPicker({ value, kinds, onChange }: TransportPickerProps) {
  if (kinds.length < 2) return null;
  return (
    <fieldset>
      <legend className="field-label">Kind</legend>
      <div className="mt-2 grid gap-2 sm:grid-cols-2">
        {OPTIONS.filter((option) => kinds.includes(option.value)).map((option) => (
          <label key={option.value} className="choice-card flex-col gap-0.5">
            <input
              type="radio"
              name="transport"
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
