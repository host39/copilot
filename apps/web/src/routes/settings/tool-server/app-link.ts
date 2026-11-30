// The `copilot://` link that hands a tool server sign-in back to the Linux and Android apps
// (docs/design/copilot.md, "Tool Server Sign-In"). A native app starts a sign-in with a random
// link state and remembers it here (pending, 20 minutes). The page the browser returns to offers
// `copilot://oauth/done?server=<id>&state=<link state>#<code>`; the app sends the code only for a
// link that matches a sign-in it is waiting for, once, with its owner's own session. The typed
// code works next to it, and whichever arrives first finishes the sign-in.

import type { ToolServerResponse } from "@copilot/contracts";
import { confirmSignIn } from "@web/api/routes/tool-servers";
import {
  confirmationCode,
  isLinkState,
  isServerId,
} from "@web/routes/settings/tool-server/sign-in";
import { readItem, writeItem } from "@web/storage";

/** The scheme the apps register (Tauri's deep-link plugin, `apps/deb` and `apps/apk`). */
export const APP_SCHEME = "copilot";

/** Everything before the query of a sign-in link. */
const LINK_BASE = `${APP_SCHEME}://oauth/done`;

/** Longest link read: a server id, a link state of at most 128 characters, and a code. */
const LINK_MAX_CHARS = 512;

/**
 * How long the app waits for the link of a sign-in it started: the longest the server keeps one
 * (10 minutes to come back from the sign-in page, then 10 more for the code).
 */
export const PENDING_MS = 20 * 60 * 1000;

/** Sign-ins waiting at once; the oldest go first. */
const PENDING_MAX = 8;

const PENDING_KEY = "copilot.sign-in.pending";

/** What a sign-in link carries. */
export type AppLink = { server: string; state: string; code: string };

/** A sign-in this app started and waits for. */
type Pending = { server: string; state: string; origin: string; expiresAt: number };

/** Why a link was not acted on. */
export type Refusal = "malformed" | "unknown" | "mismatch" | "expired";

export type Claim = { ok: true; link: AppLink } | { ok: false; reason: Refusal };

/** A new link state: 16 random bytes in base64url (22 characters). */
export function newLinkState(random: Pick<Crypto, "getRandomValues"> = crypto): string {
  const bytes = random.getRandomValues(new Uint8Array(16));
  const text = btoa(String.fromCharCode(...bytes));
  return text.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** The link the done page offers to the app that started the sign-in. */
export function appLink(server: string, state: string, code: string): string {
  const query = new URLSearchParams({ server, state });
  return `${LINK_BASE}?${query.toString()}#${encodeURIComponent(code)}`;
}

/** Prefix of the done page's note that it already tried the link of a sign-in (`firstOpen`). */
const OPENED_KEY = "copilot.sign-in.opened.";

/**
 * Whether the done page has not yet tried to open the app for the sign-in with `state` in this
 * tab, noting that it now does. A reload or Back then shows the page without trying again: a
 * browser that cannot open the link (no app registered for it) must not keep leaving the page.
 * Without session storage it never tries; Open Copilot still works.
 */
export function firstOpen(state: string): boolean {
  try {
    const key = `${OPENED_KEY}${state}`;
    if (globalThis.sessionStorage.getItem(key) !== null) return false;
    globalThis.sessionStorage.setItem(key, "1");
    return true;
  } catch {
    return false;
  }
}

/**
 * Reads a sign-in link: exactly `copilot://oauth/done?server=<id>&state=<link state>#<code>`
 * (scheme and host in any case, each parameter once, nothing else); `null` for anything else.
 */
export function parseAppLink(value: string): AppLink | null {
  if (value.length > LINK_MAX_CHARS) return null;
  const hash = value.indexOf("#");
  const question = value.indexOf("?");
  if (hash < 0 || question < 0 || question > hash) return null;
  if (value.slice(0, question).toLowerCase() !== LINK_BASE) return null;
  const params = new URLSearchParams(value.slice(question + 1, hash));
  const names = [...params.keys()];
  if (names.length !== 2 || names.sort().join(",") !== "server,state") return null;
  const server = params.get("server") ?? "";
  const state = params.get("state") ?? "";
  const code = confirmationCode(value.slice(hash));
  if (!isServerId(server) || !isLinkState(state) || code === null) return null;
  return { server: server.toLowerCase(), state, code };
}

/** Every well-formed stored sign-in, expired or not. */
function stored(): Pending[] {
  let value: unknown;
  try {
    value = JSON.parse(readItem(PENDING_KEY) ?? "[]");
  } catch {
    return [];
  }
  if (!Array.isArray(value)) return [];
  return value.filter(
    (entry): entry is Pending =>
      typeof entry === "object" &&
      entry !== null &&
      typeof entry.server === "string" &&
      typeof entry.state === "string" &&
      typeof entry.origin === "string" &&
      typeof entry.expiresAt === "number"
  );
}

/** The stored sign-ins still waiting at `now`. */
function pending(now: number): Pending[] {
  return stored().filter((entry) => entry.expiresAt > now);
}

function save(entries: Pending[]): void {
  writeItem(PENDING_KEY, JSON.stringify(entries.slice(-PENDING_MAX)));
}

/**
 * Remembers a sign-in this app started for `server` on the Copilot server at `origin`, replacing
 * an earlier one of the same server (the server keeps one sign-in per tool server too).
 */
export function rememberSignIn(
  started: { server: string; state: string; origin: string },
  now = Date.now()
): void {
  const server = started.server.toLowerCase();
  const others = pending(now).filter((entry) => entry.server !== server);
  save([...others, { ...started, server, expiresAt: now + PENDING_MS }]);
}

/**
 * Until when this app waits for a sign-in of `server` that it started on the Copilot server at
 * `origin` (`rememberSignIn`), or `undefined` when it waits for none. The sign-in panel keeps the
 * code field that long, also after the app was ended or the page left, since the code the
 * browser shows works until then.
 */
export function pendingUntil(
  server: string,
  origin: string | undefined,
  now = Date.now()
): number | undefined {
  const id = server.toLowerCase();
  return pending(now).find((entry) => entry.server === id && entry.origin === origin)?.expiresAt;
}

/** Forgets the sign-in of `server`: it finished, so a later link for it is ignored. */
export function forgetSignIn(server: string, now = Date.now()): void {
  const id = server.toLowerCase();
  const all = stored();
  const kept = all.filter((entry) => entry.server !== id && entry.expiresAt > now);
  // The web app, which never stores one, writes nothing.
  if (kept.length !== all.length) save(kept);
}

/**
 * Checks a link against the sign-ins this app waits for and, when it matches one, uses that one
 * up (a second delivery of the link is then `unknown`). `origin` is the Copilot server the app is
 * connected to now. A link with another state or for another Copilot server leaves the waiting
 * sign-in alone, so a forged link cannot cancel the real one; an expired one is forgotten.
 */
export function claimSignIn(value: string, origin: string | undefined, now = Date.now()): Claim {
  const link = parseAppLink(value);
  if (link === null) return { ok: false, reason: "malformed" };
  const all = stored();
  const live = all.filter((entry) => entry.expiresAt > now);
  const entry = live.find((candidate) => candidate.server === link.server);
  if (entry === undefined) {
    const expired = all.some(
      (candidate) => candidate.server === link.server && candidate.state === link.state
    );
    if (expired) save(live);
    return { ok: false, reason: expired ? "expired" : "unknown" };
  }
  if (entry.state !== link.state || entry.origin !== origin) {
    return { ok: false, reason: "mismatch" };
  }
  save(live.filter((candidate) => candidate !== entry));
  return { ok: true, link };
}

/** Codes being sent, by server: one request per server at a time. */
const confirming = new Map<string, Promise<ToolServerResponse>>();

/**
 * Sends a sign-in's code, whether it came from the link or was typed. A code that arrives while
 * another is being sent for the same server waits for that one: when it signed the server in,
 * its answer is this one's too and nothing more is sent (the server would refuse the second code,
 * its sign-in being used up); when it failed, this code is sent. A finished sign-in is forgotten,
 * so a link that arrives later is ignored.
 */
export async function confirmOnce(
  server: string,
  code: string,
  send: (server: string, code: string) => Promise<ToolServerResponse> = confirmSignIn
): Promise<ToolServerResponse> {
  const id = server.toLowerCase();
  const running = confirming.get(id);
  if (running) {
    try {
      return await running;
    } catch {
      // That code failed; this one may still be right.
    }
  }
  const attempt = send(server, code);
  confirming.set(id, attempt);
  try {
    const saved = await attempt;
    forgetSignIn(id);
    return saved;
  } finally {
    if (confirming.get(id) === attempt) confirming.delete(id);
  }
}

/** What became of a link the app received. */
export type LinkOutcome =
  | { kind: "signed-in"; server: ToolServerResponse }
  | { kind: "failed"; server: string; error: unknown }
  | { kind: "expired"; server: string }
  | { kind: "ignored"; reason: Refusal };

/**
 * Acts on a link the app received: claims the sign-in it answers (`claimSignIn`) and sends its
 * code (`confirmOnce`). A link that matches no sign-in this app waits for is ignored without a
 * request, so it never spends one of the code's tries; one that came too late says so, as the
 * typed code may still work.
 */
export async function finishLink(
  url: string,
  origin: string | undefined,
  send?: (server: string, code: string) => Promise<ToolServerResponse>,
  now = Date.now()
): Promise<LinkOutcome> {
  const claim = claimSignIn(url, origin, now);
  if (!claim.ok) {
    const link = claim.reason === "expired" ? parseAppLink(url) : null;
    return link
      ? { kind: "expired", server: link.server }
      : { kind: "ignored", reason: claim.reason };
  }
  const { server, code } = claim.link;
  try {
    return { kind: "signed-in", server: await confirmOnce(server, code, send) };
  } catch (error) {
    return { kind: "failed", server, error };
  }
}

/** What a sign-in link's handling tells the server's page (`location.state`). */
export type LinkedState = { linked: "signed-in" } | { linked: "problem"; message: string };
