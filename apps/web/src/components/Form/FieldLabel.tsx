import { InfoTooltip } from "@web/components/Tooltip/InfoTooltip";
import type { ReactNode } from "react";

/** A field's label, with its hint in an info tooltip beside it. */
export function FieldLabel({
  htmlFor,
  hint,
  hintId,
  hidden = false,
  children,
}: {
  htmlFor: string;
  hint?: ReactNode;
  /** The hint's id, for the field's `aria-describedby`. */
  hintId: string;
  /** Hides the label text but keeps it for screen readers. */
  hidden?: boolean;
  children: ReactNode;
}) {
  return (
    <div className="flex items-center gap-1">
      <label htmlFor={htmlFor} className={hidden ? "sr-only" : "field-label"}>
        {children}
      </label>
      {hint ? <InfoTooltip id={hintId}>{hint}</InfoTooltip> : null}
    </div>
  );
}
