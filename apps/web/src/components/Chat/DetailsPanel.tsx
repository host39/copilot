// The content of an answer's details pop-over, loaded the first time one opens (or the pointer
// rests on its button), so the conversation's code stays small.

import type { Served } from "@web/components/Chat/details";
import { detailsView, isEmpty, NO_DETAILS, type Row } from "@web/components/Chat/trace";
import { type ReactNode, useState } from "react";
import { LuCheck, LuCopy, LuX } from "react-icons/lu";

/** Copies a value (the call id), confirming for a moment. */
function CopyValue({ label, value }: { label: string; value: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      onClick={() => {
        void navigator.clipboard?.writeText(value).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1_500);
        });
      }}
      aria-label={copied ? `Copied the ${label}` : `Copy the ${label}`}
      title={copied ? "Copied" : "Copy"}
      className="flex size-6 shrink-0 items-center justify-center rounded-md text-muted hover:bg-raised hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:size-10"
    >
      {copied ? (
        <LuCheck aria-hidden className="size-3.5" />
      ) : (
        <LuCopy aria-hidden className="size-3.5" />
      )}
    </button>
  );
}

/** One label and value; ids and models in a monospace font. */
function Item({ row }: { row: Row }) {
  return (
    <>
      <dt className="text-muted">{row.label}</dt>
      <dd className="flex min-w-0 items-center gap-1">
        <span className="min-w-0">
          <span
            className={`${row.mono ? "font-mono text-xs" : ""} ${row.differs ? "text-warn" : ""} ${row.hint ? "text-muted" : ""} break-all`}
          >
            {row.value}
          </span>
          {row.differs ? (
            <span className="ml-1 text-xs text-warn">
              (differs<span className="sr-only"> from the requested model</span>)
            </span>
          ) : null}
          {row.hint ? <span className="block text-xs text-muted">{row.hint}</span> : null}
        </span>
        {row.copy ? <CopyValue label={row.label} value={row.value} /> : null}
      </dd>
    </>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-1.5">
      <h3 className="text-xs font-medium text-muted uppercase">{title}</h3>
      {children}
    </section>
  );
}

function Rows({ rows }: { rows: Row[] }) {
  return (
    <dl className="grid grid-cols-[7.5rem_1fr] gap-y-1 text-sm">
      {rows.map((row) => (
        <Item key={row.label} row={row} />
      ))}
    </dl>
  );
}

/**
 * How one answer was served, as a trace: Routing (the model asked for and the one that answered,
 * LiteLLM's model group, the API base, the call id, fallbacks, retries, and overhead), Tags (the
 * ones sent), and Speed and cost (timings, token counts, the gateway's time, and the cost).
 */
export default function DetailsPanel({
  message,
  titleId,
  onClose,
}: {
  message: Served;
  /** The heading's id, which names the pop-over. */
  titleId: string;
  onClose: () => void;
}) {
  const view = detailsView(message);
  return (
    <div className="space-y-3 p-3">
      <div className="flex items-center justify-between gap-2">
        <h2 id={titleId} className="text-sm font-semibold">
          Answer details
        </h2>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          title="Close"
          className="quiet-button"
        >
          <LuX aria-hidden />
        </button>
      </div>
      {isEmpty(view) ? <p className="text-sm text-muted">{NO_DETAILS}</p> : null}
      {view.routing.length > 0 ? (
        <Group title="Routing">
          <Rows rows={view.routing} />
        </Group>
      ) : null}
      {view.tags !== null ? (
        <Group title="Tags">
          {view.tags.length > 0 ? (
            <ul aria-label="Tags sent" className="flex flex-wrap gap-1">
              {view.tags.map((tag) => (
                <li key={tag} className="tag-chip">
                  {tag}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-sm text-muted">None</p>
          )}
        </Group>
      ) : null}
      {view.speed.length > 0 ? (
        <Group title="Speed and cost">
          <Rows rows={view.speed} />
        </Group>
      ) : null}
    </div>
  );
}
