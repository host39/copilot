import type { Served } from "@web/components/Chat/details";
import { useAnchored } from "@web/components/Popover/anchored";
import { useShortcuts } from "@web/hooks/useShortcuts";
import { lazy, type PointerEvent, Suspense, useEffect, useId, useRef } from "react";
import { LuInfo } from "react-icons/lu";

const loadPanel = () => import("@web/components/Chat/DetailsPanel");
const DetailsPanel = lazy(loadPanel);

/** How long the mouse rests on the button before the details show. */
const OPEN_DELAY_MS = 300;
/** How long they stay after the mouse left (time to move onto them). */
const CLOSE_DELAY_MS = 250;

/**
 * An answer's info button and its details pop-over (`DetailsPanel`, loaded when first wanted).
 * With a mouse, resting on the button shows the details and leaving the button and the pop-over
 * hides them; a click (a tap, Enter, or Space) keeps them open until a second click, Escape, or a
 * tap outside. The pop-over sits above the button when there is room (it never covers the
 * composer below) and is a sheet along the bottom on phones. `shortcut` binds Ctrl/Cmd+I to it
 * (the last answer's).
 */
export function AnswerInfo({
  message,
  shortcut,
  chatId,
}: {
  message: Served;
  shortcut: boolean;
  /** The chat, while memory is on (`DetailsPanel`). */
  chatId?: string;
}) {
  // Within the conversation's scroll area, so the details never cover the composer.
  const { button, panel, open, show, hide, popover, attributes, frame } = useAnchored(
    "start",
    true
  );
  const id = useId();
  const titleId = `${id}-title`;
  // Opened by a click (or the shortcut), not by resting the mouse: leaving does not close it.
  const pinned = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const clear = () => clearTimeout(timer.current);

  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => {
    if (!open) pinned.current = false;
  }, [open]);

  useShortcuts(
    {
      details: () => {
        clear();
        if (open) {
          hide();
          return;
        }
        pinned.current = true;
        button.current?.scrollIntoView({ block: "nearest" });
        button.current?.focus({ preventScroll: true });
        show();
      },
    },
    shortcut
  );

  function enter(event: PointerEvent) {
    if (event.pointerType !== "mouse") return;
    clear();
    void loadPanel();
    if (!open) timer.current = setTimeout(show, OPEN_DELAY_MS);
  }

  function leave(event: PointerEvent) {
    if (event.pointerType !== "mouse") return;
    clear();
    if (open && !pinned.current) timer.current = setTimeout(hide, CLOSE_DELAY_MS);
  }

  return (
    <>
      <button
        ref={button}
        type="button"
        // The popover's own invoker: a click on it never counts as a tap outside.
        popoverTarget={popover ? id : undefined}
        onClick={(event) => {
          clear();
          if (open && !pinned.current) {
            // Resting the mouse opened it: the click keeps it open instead of closing it.
            event.preventDefault();
            pinned.current = true;
          } else if (!open) {
            pinned.current = true;
            if (!popover) show();
          } else if (!popover) hide();
        }}
        onPointerEnter={enter}
        onPointerLeave={leave}
        aria-label="Answer Details"
        aria-expanded={open}
        className="quiet-button"
      >
        <LuInfo aria-hidden />
      </button>
      <div
        ref={panel}
        id={id}
        {...attributes}
        role="dialog"
        aria-labelledby={titleId}
        onPointerEnter={enter}
        onPointerLeave={leave}
        className={`pop-panel sm:w-[30rem] ${frame}`}
      >
        {open ? (
          <Suspense fallback={<p className="p-3 text-sm text-muted">Loading...</p>}>
            <DetailsPanel message={message} titleId={titleId} onClose={hide} chatId={chatId} />
          </Suspense>
        ) : null}
      </div>
    </>
  );
}
