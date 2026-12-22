// The content of an answer's details pop-over, loaded the first time one opens (or the pointer
// rests on its button), so the conversation's code stays small.

import { copyText } from "@web/clipboard";
import type { Served } from "@web/components/Chat/details";
import { detailsView, isEmpty, NO_DETAILS, type Row } from "@web/components/Chat/trace";
import { MemoriesUsed } from "@web/components/Memory/ChatMemories";
import { type ReactNode, useState } from "react";
import { LuCheck, LuCopy, LuX } from "react-icons/lu";

/** Copies a value (the call id), confirming for a moment. */
function CopyValue({ label, value }: { label: string; value: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      onClick={() => {
        void copyText(value).then((done) => {
          if (!done) return;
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
            className={`${row.mono ? "font-mono text-xs" : ""} ${row.hint ? "text-muted" : ""} break-all`}
          >
            {row.value}
          </span>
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
 * How one answer was served, as a trace: Routing (the model asked for and the one LiteLLM routed to), Tags (the ones sent), Speed and Cost (timings, token counts, the
 * gateway's time, and the cost), and last the call id.
 */
export default function DetailsPanel({
  message,
  titleId,
  onClose,
  chatId,
}: {
  message: Served;
  /** The chat, while memory is on: the memories the answer was given show with Turn Off Here. */
  chatId?: string;
  /** The heading's id, which names the pop-over. */
  titleId: string;
  onClose: () => void;
}) {
  const view = detailsView(message);
  const memories = message.details?.memories ?? [];
  return (
    <div className="space-y-3 p-3">
      <div className="flex items-center justify-between gap-2">
        <h2 id={titleId} className="text-sm font-semibold">
          Answer Details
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
            <ul aria-label="Tags Sent" className="flex flex-wrap gap-1">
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
        <Group title="Speed and Cost">
          <Rows rows={view.speed} />
        </Group>
      ) : null}
      {BUILD_MEMORY && chatId && memories.length > 0 ? (
        <Group title="Memories Used">
          <MemoriesUsed chatId={chatId} ids={memories} />
        </Group>
      ) : null}
      {view.callId ? (
        <div className="border-t border-line pt-3">
          <Rows rows={[view.callId]} />
        </div>
      ) : null}
    </div>
  );
}
