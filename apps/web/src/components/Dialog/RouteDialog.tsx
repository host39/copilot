import { DialogBody, DialogHeader, Modal, type Placement } from "@web/components/Dialog/Modal";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { createContext, Suspense, useContext, useEffect, useRef } from "react";
import { Outlet } from "react-router-dom";

/** Closes the dialog the address opened (`AppShell` goes back to the page behind it). */
export const RouteCloseContext = createContext<() => void>(() => undefined);

type RouteDialogProps = {
  /** Names the dialog; a `bare` one shows it while its screen loads. */
  title: string;
  placement?: Placement;
  /** The screens draw their own `DialogHeader` (a back link, actions). */
  bare?: boolean;
};

const FOCUSABLE =
  "[data-autofocus], [autofocus], input:not([type=hidden]):not([disabled]), textarea:not([disabled]), select:not([disabled]), a[href], button:not([disabled]), [tabindex]:not([tabindex='-1'])";

/**
 * Once a screen's code arrived, puts focus in the dialog when it was lost (the loading screen's
 * buttons it had are gone), as the browser does when a dialog opens.
 */
function Settle() {
  const mark = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const dialog = mark.current?.closest("dialog");
    if (!dialog || dialog.contains(document.activeElement)) return;
    (
      dialog.querySelector<HTMLElement>("[data-autofocus]") ??
      dialog.querySelector<HTMLElement>(FOCUSABLE)
    )?.focus();
  }, []);
  return <span ref={mark} hidden />;
}

/**
 * The frame of a screen the address opens as a dialog (Settings, Search, Scheduled, New
 * project): a modal `Modal` that stays open while its child routes change, loads their code
 * inside itself, and closes by leaving the address.
 */
export function RouteDialog({ title, placement = "center", bare = false }: RouteDialogProps) {
  const close = useContext(RouteCloseContext);
  const loading = bare ? (
    <>
      <DialogHeader title={title} />
      <DialogBody>
        <PageLoading />
      </DialogBody>
    </>
  ) : (
    <PageLoading />
  );
  return (
    <Modal open route title={title} placement={placement} bare={bare} onClose={close}>
      <Suspense fallback={loading}>
        <Outlet />
        <Settle />
      </Suspense>
    </Modal>
  );
}
