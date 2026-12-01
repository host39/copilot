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
  /** Marked: the served model differs from the requested one. */
  differs?: boolean;
  /** A short line under the value ("Not reported" says why). */
  hint?: string;
};

/** The details pop-over's content: each section's rows, empty sections left out. */
export type DetailsView = {
  /** The model asked for and the one that answered, and LiteLLM's routing. */
  routing: Row[];
  /** The tags the request sent (`[]` for none); `null` without details (older answers). */
  tags: string[] | null;
  /** Timings, token counts, and the cost. */
  speed: Row[];
};

/** Says where a reported cost comes from when there is none. */
export const COST_HINT = "LiteLLM reports cost when pricing is set for the model.";

/** What the pop-over says when an answer has neither details nor usage. */
export const NO_DETAILS = "No details were recorded for this answer.";

/**
 * The rows of an answer's details, rows without a value left out: LiteLLM's rows only when the
 * answer went through a LiteLLM proxy (`litellm`), and only the usage of an answer saved before
 * details were recorded. The cost row says "Not reported" rather than disappear.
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
  const served = details?.servedModel ?? null;
  row(routing, requested, { label: "Requested", mono: true });
  row(routing, served, {
    label: "Served by",
    mono: true,
    differs: requested !== null && served !== null && served !== requested,
  });
  row(routing, litellm?.modelGroup, { label: "Model group", mono: true });
  row(routing, details?.apiBase, { label: "API base", mono: true });
  row(routing, litellm?.callId, { label: "Call ID", mono: true, copy: true });
  row(routing, number(litellm?.attemptedFallbacks, tokens), { label: "Fallbacks" });
  row(routing, number(litellm?.attemptedRetries, tokens), { label: "Retries" });
  row(routing, litellm?.fallbackReason, { label: "Fallback reason" });
  row(routing, number(litellm?.overheadMs, duration), { label: "Overhead" });

  row(speed, number(details?.firstTokenMs, duration), { label: "First token" });
  row(speed, number(details?.totalMs, duration), { label: "Total" });
  row(speed, number(usage?.inputTokens, tokens), { label: "Tokens in" });
  row(speed, number(usage?.outputTokens, tokens), { label: "Tokens out" });
  row(speed, number(usage?.cacheReadTokens, tokens), { label: "Cached" });
  row(speed, number(usage?.reasoningTokens, tokens), { label: "Reasoning tokens" });
  row(speed, number(litellm?.durationMs, duration), { label: "Gateway time" });
  if (details) {
    speed.push(
      details.cost === null
        ? { label: "Cost", value: "Not reported", hint: COST_HINT }
        : { label: "Cost", value: cost(details.cost) }
    );
  }

  return { routing, tags: details ? (details.tags ?? []) : null, speed };
}

/** Whether the details have nothing to show ([`NO_DETAILS`]). */
export function isEmpty(view: DetailsView): boolean {
  return view.routing.length === 0 && view.tags === null && view.speed.length === 0;
}
