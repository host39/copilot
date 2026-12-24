// What a chat has used so far: the numbers in its header and the Chat Usage panel behind them,
// with summarizing its earlier messages now.

import type { HistorySummaryResponse, MessageResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { compactChat, deleteSummary } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { cost } from "@web/components/Chat/details";
import { FormAlert } from "@web/components/Form/FormAlert";
import { useAnchored } from "@web/components/Popover/anchored";
import type { contextUse } from "@web/routes/chat/settings";
import { shortTokens } from "@web/routes/settings/format";
import { useId } from "react";

type Counted = Pick<MessageResponse, "id" | "role" | "details">;

export type ChatUsage = {
  /** The chat has earlier messages that are not read and not counted. */
  partial: boolean;
  messages: number;
  /** How many of them the summary stands in for. */
  summarized: number;
  /** The average time an answer took, in milliseconds. */
  replyMs: number | null;
  /** What the answers cost, `null` when no cost is known. */
  cost: number | null;
  /** Some of the cost is Copilot's estimate, or some answers have no known cost. */
  estimated: boolean;
};

/** How many of `messages` the summary covers: tool results do not count, as they show in calls. */
export function summarizedCount(
  messages: Pick<MessageResponse, "id" | "role">[],
  summary: Pick<HistorySummaryResponse, "throughMessageId"> | null | undefined
): number {
  if (!summary) return 0;
  const through = messages.findIndex((message) => message.id === summary.throughMessageId);
  return messages.slice(0, through + 1).filter((message) => message.role !== "tool").length;
}

export function chatUsage(
  messages: Counted[],
  summary: Pick<HistorySummaryResponse, "throughMessageId"> | null | undefined,
  partial = false
): ChatUsage {
  const answers = messages.filter((message) => message.role === "assistant" && message.details);
  const times = answers.flatMap(({ details }) => details?.totalMs ?? []);
  const costs = answers.flatMap(({ details }) => details?.cost ?? []);
  const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);
  return {
    partial,
    messages: messages.filter((message) => message.role !== "tool").length,
    summarized: summarizedCount(messages, summary),
    replyMs: times.length > 0 ? sum(times) / times.length : null,
    cost: costs.length > 0 ? sum(costs) : null,
    estimated:
      costs.length < answers.length || answers.some(({ details }) => details?.costEstimated),
  };
}

type Meter = ReturnType<typeof contextUse>;

const seconds = (ms: number) => `${(ms / 1_000).toFixed(1)} s`;

/** The header's line ("Context 41K of 200K · 1.9 s Avg Reply"), `null` before the first answer. */
export function usageText(meter: Meter, usage: ChatUsage): string | null {
  const parts = [
    ...(meter ? [`Context ${shortTokens(meter.used)} of ${shortTokens(meter.window)}`] : []),
    ...(usage.replyMs === null ? [] : [`${seconds(usage.replyMs)} Avg Reply`]),
  ];
  return parts.length > 0 ? parts.join(" · ") : null;
}

export type UsageProps = {
  chatId: string;
  meter: Meter;
  usage: ChatUsage;
  summary: HistorySummaryResponse | null;
  /** An answer is being written, so the chat cannot be summarized now. */
  running: boolean;
};

/** The numbers, and Compact Now. */
export function UsagePanel({ chatId, meter, usage, summary, running }: UsageProps) {
  const client = useQueryClient();
  const key = keys.chatSummary(chatId);
  const compact = useMutation({
    mutationFn: () => compactChat(chatId),
    onSuccess: (written) => client.setQueryData(key, written),
  });
  const remove = useMutation({
    mutationFn: () => deleteSummary(chatId),
    onSuccess: () => client.setQueryData(key, null),
  });
  const busy = compact.isPending || remove.isPending;
  const failure = compact.error ?? remove.error;
  const rows = [
    {
      label: usage.partial ? "Messages Shown" : "Messages",
      value:
        usage.summarized > 0
          ? `${usage.messages}, ${usage.summarized} Summarized`
          : String(usage.messages),
    },
    {
      label: "Context",
      value: meter
        ? `${shortTokens(meter.used)} of ${shortTokens(meter.window)} Tokens (${meter.percent}%)`
        : "Not Known Yet",
    },
    {
      label: "Average Reply",
      value: usage.replyMs === null ? "Not Known Yet" : seconds(usage.replyMs),
    },
    {
      label: usage.partial ? "Cost of Messages Shown" : "Total Cost",
      value:
        usage.cost === null
          ? "Not Reported"
          : `${cost(usage.cost)}${usage.estimated ? ", Estimated" : ""}`,
    },
  ];
  return (
    <div className="space-y-3">
      <dl className="divide-y divide-line text-sm">
        {rows.map((row) => (
          <div key={row.label} className="flex justify-between gap-4 py-1.5">
            <dt className="text-muted">{row.label}</dt>
            <dd className="text-right tabular-nums">{row.value}</dd>
          </div>
        ))}
      </dl>
      <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
      <div className="grid grid-cols-2 gap-2">
        <Button
          variant="secondary"
          busy={compact.isPending}
          disabled={busy || running}
          onClick={() => {
            remove.reset();
            compact.mutate();
          }}
        >
          Compact Now
        </Button>
        {summary ? (
          <Button
            variant="secondary"
            busy={remove.isPending}
            disabled={busy || running}
            onClick={() => {
              compact.reset();
              remove.mutate();
            }}
          >
            Delete Summary
          </Button>
        ) : null}
      </div>
      <p className="text-xs text-muted">
        Compacting sends the model a summary in place of earlier messages. They stay here, until
        your Retention settings remove them.
      </p>
    </div>
  );
}

/** The header's usage line, which opens the panel (wider screens; phones use the chat's menu). */
export function UsageButton(props: UsageProps) {
  const text = usageText(props.meter, props.usage);
  return text ? <UsagePopover text={text} {...props} /> : null;
}

/** Its own component: `useAnchored` listens to a panel that is there from the first render. */
function UsagePopover({ text, ...props }: UsageProps & { text: string }) {
  const { button, panel, open, show, hide, popover, attributes, frame } = useAnchored("end");
  const id = useId();
  return (
    <>
      <button
        ref={button}
        type="button"
        popoverTarget={popover ? id : undefined}
        onClick={popover ? undefined : open ? hide : show}
        aria-expanded={open}
        aria-label={`Usage: ${text}`}
        className="hidden min-h-8 shrink-0 items-center rounded-md px-2 text-xs text-muted tabular-nums hover:bg-raised hover:text-fg focus-visible:outline-2 focus-visible:outline-accent aria-expanded:bg-raised sm:flex"
      >
        {text}
      </button>
      <div
        ref={panel}
        id={id}
        {...attributes}
        role="dialog"
        aria-labelledby={`${id}-title`}
        className={`pop-panel sm:w-80 ${frame}`}
      >
        {open ? (
          <div className="space-y-1 p-3.5">
            <h2 id={`${id}-title`} className="text-sm font-semibold">
              Usage
            </h2>
            <UsagePanel {...props} />
          </div>
        ) : null}
      </div>
    </>
  );
}
