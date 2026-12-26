import { type ReactNode, useRef } from "react";
import { LuX } from "react-icons/lu";

type FilterChipProps = {
  label: string;
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
};

/** A list filter keeps the native picker and a separate way to remove just this filter. */
export function FilterChip({ label, value, onChange, children }: FilterChipProps) {
  const select = useRef<HTMLSelectElement>(null);

  return (
    <div className="inline-flex max-w-full items-center rounded-md bg-raised text-xs">
      <label className="flex min-w-0 items-center gap-1 pl-2">
        <span className="shrink-0">{label}</span>
        <select
          ref={select}
          aria-label={label}
          value={value}
          onChange={(event) => onChange(event.target.value)}
          className="h-6 min-w-0 max-w-48 rounded-md bg-transparent [field-sizing:content] focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:h-10"
        >
          {children}
        </select>
      </label>
      {value !== "any" ? (
        <button
          type="button"
          aria-label={`Clear ${label} Filter`}
          className="flex size-6 shrink-0 items-center justify-center rounded-md text-muted hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:size-10"
          onClick={() => {
            onChange("any");
            select.current?.focus();
          }}
        >
          <LuX aria-hidden />
        </button>
      ) : null}
    </div>
  );
}
