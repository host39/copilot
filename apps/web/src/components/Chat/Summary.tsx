import type { HistorySummaryResponse } from "@copilot/contracts";
import { Markdown } from "@web/components/Chat/Markdown";
import { ago, plural } from "@web/routes/settings/format";
import { LuArchive } from "react-icons/lu";

/**
 * What stands in for a chat's earlier messages: the summary the model gets instead of them, and
 * the way to read the originals, which stay in the chat.
 */
export function SummaryCard({
  summary,
  count,
  open,
  onToggle,
}: {
  summary: HistorySummaryResponse;
  /** How many messages it covers; `null` while not all of them are read. */
  count: number | null;
  /** The original messages show. */
  open: boolean;
  onToggle: () => void;
}) {
  return (
    <li className="space-y-3">
      <p className="flex items-center gap-3 text-sm text-muted">
        <span aria-hidden className="h-px flex-1 bg-line" />
        <LuArchive aria-hidden />
        Earlier Messages Summarized
        <span aria-hidden className="h-px flex-1 bg-line" />
      </p>
      <section
        aria-label="Summary"
        className="space-y-2 rounded-lg border border-line bg-surface p-3.5"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-sans text-sm font-semibold">
            {count === null
              ? "Summary of Earlier Messages"
              : `Summary of ${plural(count, "Earlier Message")}`}
          </h2>
          <button type="button" className="button-quiet" aria-expanded={open} onClick={onToggle}>
            {open ? "Hide Original Messages" : "Show Original Messages"}
          </button>
        </div>
        <Markdown>{summary.text}</Markdown>
        <p className="text-xs text-muted">
          {`Written by ${summary.model} · ${ago(summary.createdAt)}`}
        </p>
      </section>
    </li>
  );
}
