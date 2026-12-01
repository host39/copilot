import { useAnchored } from "@web/components/Popover/anchored";
import { type ReactNode, useId } from "react";
import { LuInfo } from "react-icons/lu";

type InfoTooltipProps = {
  children: ReactNode;
  /** The trigger's name for screen readers. */
  label?: string;
  /** Names the message, so a field can point `aria-describedby` at it. */
  id?: string;
};

/**
 * An (i) button that explains something in a small panel, so a hint does not sit on the page
 * all the time. A mouse opens it by hovering, a tap or the keyboard by pressing the button; a tap
 * outside or Escape closes it. The message stays in the page for screen readers.
 */
export function InfoTooltip({ children, label = "More information", id }: InfoTooltipProps) {
  const { button, panel, open, show, hide, attributes, frame } = useAnchored("start");
  const own = useId();
  const panelId = id ?? own;
  return (
    <>
      <button
        ref={button}
        type="button"
        aria-label={label}
        aria-expanded={open}
        aria-describedby={panelId}
        onClick={show}
        onMouseEnter={show}
        onMouseLeave={hide}
        className="inline-flex size-5 shrink-0 items-center justify-center rounded-full text-muted hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:size-8"
      >
        <LuInfo aria-hidden className="size-3.5 pointer-coarse:size-4" />
      </button>
      <div
        ref={panel}
        id={panelId}
        {...attributes}
        role="note"
        className={`pop-panel sm:w-max sm:max-w-72 ${frame}`}
      >
        <div className="space-y-2 p-3 text-sm font-normal text-fg">{children}</div>
      </div>
    </>
  );
}
