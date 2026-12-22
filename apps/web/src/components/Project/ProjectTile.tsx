import { Modal, type Placement } from "@web/components/Dialog/Modal";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { type ReactNode, Suspense, useId, useState } from "react";

/**
 * A card of a project's page: a heading, what is set now, and a button that opens the form for it.
 * `form` gets the way to close its dialog.
 */
export function ProjectTile({
  title,
  action = "Edit",
  dialog = title,
  placement,
  form,
  children,
}: {
  title: string;
  /** The button's text. */
  action?: string;
  /** The dialog's title. */
  dialog?: string;
  placement?: Placement;
  form?: (close: () => void) => ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  return (
    <section aria-labelledby={id} className="tile">
      <div className="flex min-h-8 items-center justify-between gap-2">
        <h2 id={id} className="tile-title min-w-0 truncate">
          {title}
        </h2>
        {form ? (
          <button
            type="button"
            className="button-quiet shrink-0"
            aria-label={`${action} ${title}`}
            onClick={() => setOpen(true)}
          >
            {action}
          </button>
        ) : null}
      </div>
      <div className="mt-1.5 text-sm">{children}</div>
      {form ? (
        <Modal open={open} title={dialog} placement={placement} onClose={close}>
          <Suspense fallback={<PageLoading />}>{form(close)}</Suspense>
        </Modal>
      ) : null}
    </section>
  );
}

/** Lines a card shows before "and N more". */
const LINES = 5;

/** A card's list: a name and a mark at the end of each line. */
export function TileLines({
  items,
  empty,
}: {
  items: { key: string; name: string; mark?: ReactNode }[];
  empty: string;
}) {
  if (items.length === 0) return <p className="text-muted">{empty}</p>;
  return (
    <ul className="divide-y divide-line">
      {items.slice(0, LINES).map((item) => (
        <li key={item.key} className="flex min-h-9 items-center gap-2 py-1">
          <span className="row-label">{item.name}</span>
          {item.mark}
        </li>
      ))}
      {items.length > LINES ? (
        <li className="py-1.5 text-xs text-muted">{`And ${items.length - LINES} more`}</li>
      ) : null}
    </ul>
  );
}
