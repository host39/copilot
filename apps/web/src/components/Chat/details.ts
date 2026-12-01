// How an answer was served, in words: the formats (durations, costs, token counts). The rows of its
// details pop-over are in `trace.ts`, which loads with the pop-over. Pure functions, so tests check every rule without a browser.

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

/** What the details read from a message. */
export type Served = { usage: Usage | null; details: AnswerDetails | null };
