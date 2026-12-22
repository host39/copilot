// The rows of an answer's details pop-over, a trace like LiteLLM's playground shows: which rows show
// for what the answer recorded. It loads with the pop-over (`DetailsPanel`), not with the
// conversation. Pure functions, so tests check every rule without a browser.

import { cost, duration, type Served, tokens } from "@web/components/Chat/details";

/** One row of the details: a label and its value. */
export type Row = {
  label: string;
  value: string;
  /** Ids and model names, in a monospace font. */
  mono?: boolean;
  /** Offers a copy button (the call id). */
  copy?: boolean;
  /** A short line under the value ("Not Reported" says why). */
  hint?: string;
};

/** The details pop-over's content: each section's rows, empty sections left out. */
export type DetailsView = {
  /** The model asked for, the one that answered, and the one LiteLLM routed to. */
  routing: Row[];
  /** The tags the request sent (`[]` for none); `null` without details (older answers). */
  tags: string[] | null;
  /** Timings, token counts, and the cost. */
  speed: Row[];
  /** LiteLLM's id of the call, last, with a copy button. */
  callId: Row | null;
};

/** Says where a cost comes from when there is none. */
export const COST_HINT = "Costs show when the providers file has prices for the model.";

/** Marks a cost worked out from the providers file's prices, not reported by a gateway. */
export const ESTIMATE_HINT = "Estimated from the prices in the providers file.";

/** What the pop-over says when an answer has neither details nor usage. */
export const NO_DETAILS = "No details were recorded for this answer.";

/**
 * The rows of an answer's details, rows without a value left out: LiteLLM's rows (routed to, gateway
 * time, call id) only when the answer went through a LiteLLM proxy (`litellm`), and only the usage
 * of an answer saved before details were recorded. The cost row says "Not Reported" rather than
 * disappear.
 */
export function detailsView({ usage, details }: Served): DetailsView {
  const routing: Row[] = [];
  const speed: Row[] = [];
  const row = (list: Row[], value: string | null | undefined, item: Omit<Row, "value">) => {
    if (value !== null && value !== undefined && value !== "") list.push({ ...item, value });
  };
  const number = (value: number | null | undefined, format: (value: number) => string) =>
    value === null || value === undefined ? null : format(value);
  const litellm = details?.litellm ?? null;

  const requested = details?.requestedModel ?? null;
  row(routing, requested, { label: "Requested", mono: true });
  row(routing, litellm?.routedTo, { label: "Routed To", mono: true });
  const callId = litellm?.callId;

  row(speed, number(details?.firstTokenMs, duration), { label: "First Token" });
  row(speed, number(details?.totalMs, duration), { label: "Total" });
  row(speed, number(usage?.inputTokens, tokens), { label: "Tokens In" });
  row(speed, number(usage?.outputTokens, tokens), { label: "Tokens Out" });
  row(speed, number(usage?.cacheReadTokens, tokens), { label: "Cached" });
  row(speed, number(litellm?.durationMs, duration), { label: "Gateway Time" });
  if (details) {
    speed.push(
      details.cost === null
        ? { label: "Cost", value: "Not Reported", hint: COST_HINT }
        : {
            label: "Cost",
            value: cost(details.cost),
            ...(details.costEstimated ? { hint: ESTIMATE_HINT } : {}),
          }
    );
  }

  return {
    routing,
    tags: details ? (details.tags ?? []) : null,
    speed,
    callId: callId ? { label: "Call ID", value: callId, mono: true, copy: true } : null,
  };
}

/** Whether the details have nothing to show ([`NO_DETAILS`]). */
export function isEmpty(view: DetailsView): boolean {
  return (
    view.routing.length === 0 &&
    view.tags === null &&
    view.speed.length === 0 &&
    view.callId === null
  );
}
