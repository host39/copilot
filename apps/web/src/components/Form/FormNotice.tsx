import type { ReactNode } from "react";

/**
 * A success message ("Saved."). The live region is always in the page, so screen readers announce
 * each new message politely.
 */
export function FormNotice({ children }: { children?: ReactNode }) {
  return (
    <div role="status" aria-live="polite">
      {children ? <p className="form-notice">{children}</p> : null}
    </div>
  );
}
