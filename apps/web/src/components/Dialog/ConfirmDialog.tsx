import Button from "@web/components/Button/Button";
import { afterClose, holdWhileBusy, useBackdropTap } from "@web/components/Dialog/dialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { type ReactNode, useEffect, useId, useRef } from "react";

type ConfirmDialogProps = {
  open: boolean;
  title: string;
  children: ReactNode;
  /** The confirm button's label ("Delete provider"). */
  confirm: string;
  /** `danger` for destructive actions. */
  tone?: "danger" | "primary";
  busy?: boolean;
  /** Why the last attempt failed. */
  error?: string;
  onConfirm: () => void;
  /** Called on Cancel, Escape, and a backdrop tap (none of which work while busy). */
  onCancel: () => void;
};

/**
 * A modal confirmation (`<dialog>`): the browser traps focus, makes the page inert, and closes it
 * on Escape. Cancel comes first, so `showModal` focuses it and Enter never confirms a destructive
 * action by accident.
 */
export function ConfirmDialog({
  open,
  title,
  children,
  confirm,
  tone = "danger",
  busy = false,
  error,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const bodyId = useId();
  const backdrop = useBackdropTap(() => {
    if (!busy) onCancel();
  });

  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (open && !element.open) element.showModal();
    if (!open && element.open) element.close();
  }, [open]);

  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: a backdrop tap is the pointer shortcut; keyboards use Escape or Cancel
    <dialog
      ref={dialog}
      aria-labelledby={titleId}
      aria-describedby={bodyId}
      onCancel={holdWhileBusy(busy)}
      onClose={() => {
        const next = afterClose(open, busy);
        if (next === "reopen") dialog.current?.showModal();
        else if (next === "close") onCancel();
      }}
      onPointerDown={backdrop.onPointerDown}
      onClick={backdrop.onClick}
      className="m-auto w-[min(28rem,calc(100vw-2rem))] rounded-md border border-line bg-canvas p-0 text-fg shadow-md backdrop:bg-black/50"
    >
      <div className="space-y-4 p-5">
        <h1 id={titleId} className="text-base font-semibold tracking-tight">
          {title}
        </h1>
        <div id={bodyId} className="space-y-2 text-sm text-muted">
          {children}
        </div>
        <FormAlert>{error}</FormAlert>
        <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
          <Button variant="secondary" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <Button variant={tone} busy={busy} onClick={onConfirm}>
            {confirm}
          </Button>
        </div>
      </div>
    </dialog>
  );
}
