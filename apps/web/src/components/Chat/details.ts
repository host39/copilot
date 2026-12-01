// How an answer was served, in words: the formats (durations, costs, token counts) and the stats
// line under each finished answer. The rows of its details pop-over are in `trace.ts`, which loads
// with the pop-over. Pure functions, so tests check every rule without a browser.

import type { AnswerDetails, Usage } from "@copilot/contracts";

const counts = new Intl.NumberFormat("en-US");
const dollars = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});

/** A token count with thousands separators: `1,198`. */
export function tokens(count: number): string {
  return counts.format(Math.round(count));
}

/**
 * A duration as short as it reads well: `1.5ms` under 10 milliseconds, `830ms` under a second,
 * `11.10s` under a minute, then `2m 05s`.
 */
export function duration(ms: number): string {
  const value = Math.max(0, ms);
  if (value < 10) return `${Number(value.toFixed(1))}ms`;
  if (Math.round(value) < 1_000) return `${Math.round(value)}ms`;
  if (value < 59_995) return `${(value / 1_000).toFixed(2)}s`;
  const seconds = Math.round(value / 1_000);
  return `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, "0")}s`;
}

/** The smallest cost [`cost`] writes with digits; less reads as `<$0.0000000001`. */
const COST_MIN = 1e-10;

/**
 * A cost in US dollars with enough precision for tiny ones: cents from a dollar up (`$1.50`), and
 * below that at least four decimals and two significant digits (`$0.0012`, `$0.00042`), without
 * trailing zeros past the cents (`$0.50`).
 */
export function cost(usd: number): string {
  const sign = usd < 0 ? "-" : "";
  const amount = Math.abs(usd);
  if (amount === 0) return "$0.00";
  if (amount < COST_MIN) return `${sign}<$${COST_MIN.toFixed(10)}`;
  if (amount >= 1) return `${sign}$${dollars.format(amount)}`;
  const decimals = Math.min(10, Math.max(4, 1 - Math.floor(Math.log10(amount))));
  const text = amount.toFixed(decimals).replace(/(\.\d\d\d*?)0+$/, "$1");
  return `${sign}$${text}`;
}

/** What the stats line and the details read from a message. */
export type Served = { usage: Usage | null; details: AnswerDetails | null };

/** One part of the stats line; `main` parts stay on phones, the others give way. */
export type Stat = { text: string; main: boolean };

/**
 * The stats line under a finished answer, only the parts it has: "1.23s to first token",
 * "11.10s total", "1,198 in", "872 out", "1,148 cached" (when any were), and the cost. Phones keep
 * the total and the token counts.
 */
export function stats({ usage, details }: Served): Stat[] {
  const parts: Stat[] = [];
  const add = (
    value: number | null | undefined,
    text: (value: number) => string,
    main: boolean
  ) => {
    if (value !== null && value !== undefined) parts.push({ text: text(value), main });
  };
  add(details?.firstTokenMs, (value) => `${duration(value)} to first token`, false);
  add(details?.totalMs, (value) => `${duration(value)} total`, true);
  add(usage?.inputTokens, (value) => `${tokens(value)} in`, true);
  add(usage?.outputTokens, (value) => `${tokens(value)} out`, true);
  add(usage?.cacheReadTokens || null, (value) => `${tokens(value)} cached`, false);
  add(details?.cost, cost, false);
  return parts;
}

/** A piece of the stats line's text; `wide` pieces show from small tablets up only. */
export type Segment = { text: string; wide: boolean };

/**
 * The stats line as pieces of text, each part with the ` · ` that joins it to the others, so the
 * phone's line (the `main` parts) and the full line both read joined: a part that phones leave
 * out carries its separator with it.
 */
export function segments(parts: readonly Stat[]): Segment[] {
  let main = false;
  return parts.map((part, index) => {
    const later = index < parts.length - 1;
    if (part.main) {
      const text = main ? ` · ${part.text}` : part.text;
      main = true;
      return { text, wide: false };
    }
    return { text: main ? ` · ${part.text}` : `${part.text}${later ? " · " : ""}`, wide: true };
  });
}
