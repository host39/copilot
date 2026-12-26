import Button from "@web/components/Button/Button";
import { afterClose, closeRequest, useBackdropTap } from "@web/components/Dialog/dialog";
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { LuArrowLeft, LuX } from "react-icons/lu";
import { Link } from "react-router-dom";

export type Placement = "center" | "sheet" | "side" | "large" | "wide" | "palette";

type ModalProps = {
  open: boolean;
  title: string;
  /**
   * Called on the Close button, Escape, and a backdrop tap (none of which work while busy; with
   * unsaved changes they ask first).
   */
  onClose: () => void;
  children: ReactNode;
  /**
   * `center` opens in the middle. `sheet` moves to the bottom on phones.
   * `large` is a taller and wider dialog (a list, a long form);
   * `wide` a big fixed-size panel with room for a side list (Settings); `palette` sits near the
   * top (Search); `side` slides in at the right edge, full height. On phones `large`, `wide`,
   * and `palette` fill the screen.
   */
  placement?: Placement;
  /** Keeps the dialog open (Escape, a backdrop tap, Close) while an action runs. */
  busy?: boolean;
  /**
   * The content draws its own header (`DialogHeader`, which names the dialog) and scrolling
   * body (`DialogBody`) instead of the title bar and padded body.
   */
  bare?: boolean;
  /** The dialog the address opened (`RouteDialog`); global shortcuts still work over it. */
  route?: boolean;
};

/** Lets a form inside the dialog keep it open while it saves ([`useModalBusy`]). */
const HoldContext = createContext<(busy: boolean) => void>(() => undefined);

/** Lets a form inside the dialog say it holds unsaved changes ([`useModalDirty`]). */
const DirtyContext = createContext<(dirty: boolean) => void>(() => undefined);

type ModalState = {
  /** The id the dialog's title must carry (`aria-labelledby`). */
  titleId: string;
  /** Asks to close, as the Close button does (ignored while busy, a question while dirty). */
  close: () => void;
  /** An action runs: Close is disabled. */
  blocked: boolean;
};

const ModalContext = createContext<ModalState | null>(null);

/** The surrounding `Modal`'s title id and close request, for content that draws its header. */
export function useModal(): ModalState | null {
  return useContext(ModalContext);
}

/**
 * Keeps the surrounding `Modal` open (Escape, a backdrop tap, Close) while `busy`: a form inside
 * one calls it with its pending save, so the sheet never vanishes mid-save and its error shows.
 */
export function useModalBusy(busy: boolean) {
  const hold = useContext(HoldContext);
  useEffect(() => {
    hold(busy);
    return () => hold(false);
  }, [busy, hold]);
}

/**
 * Makes the surrounding `Modal` ask "Discard your changes?" before Escape, a backdrop tap, or Close
 * closes it while `dirty`: a form inside one calls it with whether its fields differ from what is
 * saved.
 */
export function useModalDirty(dirty: boolean) {
  const mark = useContext(DirtyContext);
  useEffect(() => {
    mark(dirty);
    return () => mark(false);
  }, [dirty, mark]);
}

/** Phones get `large`, `wide`, and `palette` as a sheet that fills the screen. */
const FULL_ON_PHONES =
  "max-sm:m-0 max-sm:h-dvh max-sm:max-h-none max-sm:w-full max-sm:max-w-none max-sm:rounded-none max-sm:border-0";

const CENTER =
  "m-auto max-h-[min(40rem,calc(100dvh-2rem))] w-[min(32rem,calc(100vw-2rem))] rounded-lg border";

const PLACEMENT_CLASS_MAP: Record<Placement, string> = {
  center: CENTER,
  sheet: `${CENTER} max-sm:top-auto max-sm:bottom-0 max-sm:m-0 max-sm:max-h-[85dvh] max-sm:w-full max-sm:max-w-none max-sm:rounded-b-none max-sm:border-x-0 max-sm:border-b-0 max-sm:pb-[env(safe-area-inset-bottom)]`,
  large: `m-auto max-h-[min(48rem,calc(100dvh-4rem))] w-[min(44rem,calc(100vw-2rem))] rounded-lg border ${FULL_ON_PHONES}`,
  // Up to `md` it fills the screen: its side list and content then take turns.
  wide: "m-auto h-[min(44rem,calc(100dvh-4rem))] max-h-none w-[min(64rem,calc(100vw-4rem))] max-w-none rounded-lg border max-md:m-0 max-md:h-dvh max-md:w-full max-md:rounded-none max-md:border-0",
  palette: `mx-auto mt-[12dvh] mb-auto max-h-[min(32rem,76dvh)] w-[min(40rem,calc(100vw-2rem))] rounded-lg border ${FULL_ON_PHONES}`,
  side: "my-0 mr-0 ml-auto h-dvh max-h-none w-[min(28rem,100vw)] max-w-none border-l",
};

/** Whether `element` can take focus back (still on the page, not inside a closed dialog). */
function focusable(element: Element | null): element is HTMLElement {
  return (
    element instanceof HTMLElement &&
    element.isConnected &&
    element !== document.body &&
    !element.closest("dialog:not([open])")
  );
}

/**
 * Puts focus back on what had it before the dialog opened, unless something else took it
 * meanwhile (a page the dialog led to). The browser does this when a dialog closes; a dialog the
 * address opened is also removed from the page without closing (its route ends).
 */
function restore(opener: Element | null, dialog: HTMLDialogElement | null) {
  const active = document.activeElement;
  const lost = !active || active === document.body || (dialog?.contains(active) ?? false);
  if (lost && focusable(opener)) opener.focus();
}

/**
 * A modal `<dialog>` with a title and a Close button: the browser traps focus, makes the page
 * inert, and closes it on Escape; a backdrop tap closes it too, and focus goes back to what had
 * it before. Its content mounts only while it is open, so forms start fresh.
 */
export function Modal({
  open,
  title,
  onClose,
  children,
  placement = "center",
  busy = false,
  bare = false,
  route = false,
}: ModalProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const question = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);
  const titleId = useId();
  const [held, setHeld] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [asking, setAsking] = useState(false);
  const blocked = busy || held;

  useEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (open && !element.open) {
      opener.current = document.activeElement;
      element.showModal();
      // React focuses `autoFocus` fields before the dialog opens, and opening moves focus to the
      // first button: a field marked `data-autofocus` takes it back.
      element.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    }
    if (!open && element.open) {
      element.close();
      restore(opener.current, element);
    }
    if (!open) setAsking(false);
  }, [open]);

  // A dialog removed while open (its route ended) gives focus back too.
  useEffect(() => {
    const element = dialog.current;
    return () => {
      if (element?.open) restore(opener.current, element);
    };
  }, []);

  useEffect(() => {
    if (asking) question.current?.querySelector("button")?.focus();
  }, [asking]);

  /** Escape, a backdrop tap, or Close: ignored while busy, a question while dirty. */
  const request = () => {
    const next = closeRequest(blocked, dirty);
    if (next === "ask") setAsking(true);
    else if (next === "close") onClose();
  };
  const backdrop = useBackdropTap(request);
  const state: ModalState = { titleId, close: request, blocked };

  const ask = asking ? (
    <div
      ref={question}
      role="alert"
      className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line bg-surface px-4 py-2.5"
    >
      <p className="min-w-0 flex-1 text-sm">Discard your unsaved changes?</p>
      <Button variant="secondary" onClick={() => setAsking(false)}>
        Keep Editing
      </Button>
      <Button
        variant="danger"
        onClick={() => {
          setAsking(false);
          onClose();
        }}
      >
        Discard
      </Button>
    </div>
  ) : null;

  const content = (
    <HoldContext.Provider value={setHeld}>
      <DirtyContext.Provider value={setDirty}>{children}</DirtyContext.Provider>
    </HoldContext.Provider>
  );

  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: a backdrop tap is the pointer shortcut; keyboards use Escape or Close
    <dialog
      ref={dialog}
      aria-labelledby={titleId}
      data-route={route ? "" : undefined}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return;
        const next = closeRequest(blocked, dirty);
        // A plain close goes on: the browser closes the dialog and `onClose` below tells the page.
        if (next === "close") return;
        event.preventDefault();
        // Escape again answers the question with Keep editing.
        if (next === "ask") setAsking(!asking);
      }}
      onClose={(event) => {
        if (event.target !== event.currentTarget) return;
        const next = afterClose(open, blocked || dirty);
        if (next === "reopen") {
          dialog.current?.showModal();
          if (!blocked) setAsking(true);
        } else if (next === "close") onClose();
      }}
      onPointerDown={backdrop.onPointerDown}
      onClick={backdrop.onClick}
      className={`flex-col border-line bg-canvas p-0 text-fg shadow-xl open:flex ${PLACEMENT_CLASS_MAP[placement]}`}
    >
      {open ? (
        <ModalContext.Provider value={state}>
          {/* Not `h-full`: WebKitGTK takes it as zero in a dialog as tall as its content. */}
          <div className="flex min-h-0 flex-auto flex-col">
            {bare ? (
              <>
                {ask}
                {content}
              </>
            ) : (
              <>
                <DialogHeader title={title} />
                {ask}
                <DialogBody>{content}</DialogBody>
              </>
            )}
          </div>
        </ModalContext.Provider>
      ) : null}
    </dialog>
  );
}

type DialogHeaderProps = {
  /** The dialog's name (a level-1 heading, the first in the dialog's scope). */
  title: ReactNode;
  /** A link back to the list a nested page belongs to ("Providers"). */
  back?: { to: string; label: string };
  /** Buttons beside the title. */
  actions?: ReactNode;
  /** Classes for the bar (a phone-only header, for example). */
  className?: string;
  /** Leaves out the Close button (a column beside another header that has it). */
  closable?: boolean;
};

/** A dialog's title bar: back, the title that names the dialog, actions, and Close. */
export function DialogHeader({
  title,
  back,
  actions,
  className = "",
  closable = true,
}: DialogHeaderProps) {
  const modal = useModal();
  return (
    <div
      className={`flex min-h-12 shrink-0 items-center gap-1 border-b border-line px-2 sm:px-3 ${className}`}
    >
      {back ? (
        <Link
          to={back.to}
          aria-label={`Back to ${back.label}`}
          title={back.label}
          className="icon-button"
        >
          <LuArrowLeft aria-hidden />
        </Link>
      ) : null}
      <h1
        id={modal?.titleId}
        className={`min-w-0 flex-1 truncate text-lg font-semibold ${back ? "pl-1" : "pl-2"}`}
      >
        {title}
      </h1>
      {actions ? <div className="flex shrink-0 items-center gap-1">{actions}</div> : null}
      {closable ? <DialogClose /> : null}
    </div>
  );
}

/** The surrounding dialog's Close button (disabled while an action in it runs). */
export function DialogClose({ className = "" }: { className?: string }) {
  const modal = useModal();
  if (!modal) return null;
  return (
    <button
      type="button"
      onClick={modal.close}
      disabled={modal.blocked}
      aria-label="Close"
      title="Close (Esc)"
      className={`icon-button ${className}`}
    >
      <LuX aria-hidden className="size-[1.125rem]" />
    </button>
  );
}

/** A dialog's scrolling body under its header. */
export function DialogBody({
  children,
  className = "",
}: {
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={`relative min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 py-4 sm:px-5 ${className}`}
    >
      {children}
    </div>
  );
}
