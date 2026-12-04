// What the page a tool server sign-in returns to (`/oauth/done`) shows, from its URL, the
// browser's Copilot session, and what the server said: the web branch's own confirmation, or the
// native branch's ownership check.

import { ApiError } from "@web/api/client";
import { fetchAnyToolServer } from "@web/api/routes/sharing";
import type { SignInResult } from "@web/routes/settings/tool-server/sign-in";

/**
 * Whether the account this browser is signed in to owns the sign-in's tool server: `other` when
 * the server says it has no such tool server for it, `unknown` when the check itself failed.
 */
export type Owner = "owner" | "other" | "unknown";

/**
 * Asks the server whether this browser's account owns tool server `id`. `GET /tool-servers/{id}`
 * answers 404 to anyone but the owner, as the confirmation does, and spends none of the code's
 * tries.
 */
export async function checkOwner(
  id: string,
  fetch: (id: string) => Promise<unknown> = fetchAnyToolServer
): Promise<Owner> {
  try {
    await fetch(id);
    return "owner";
  } catch (error) {
    return error instanceof ApiError && error.status === 404 ? "other" : "unknown";
  }
}

/** What the page knows. */
export type DoneInput = {
  /** The tool server, when the URL names one. */
  id: string | null;
  /** The confirmation code in the fragment, after `result=confirm`. */
  code: string | null;
  /** The `copilot://` link of a native sign-in (`link=` in the URL). */
  app: string | null;
  /** The URL's `result`. */
  raw: string | null;
  /** Whether this browser is signed in to Copilot. */
  signedIn: boolean;
  /** The native branch's ownership check, while it runs `undefined`. */
  owner: Owner | undefined;
  /** How the web branch's own confirmation ended, while it runs `undefined`. */
  ended: SignInResult | undefined;
};

/** What the page shows. */
export type DoneView = {
  /** What `doneMessage` describes. */
  result: string | null;
  /** The heading while the page waits for the server, or `null`. */
  busy: string | null;
  /** The link to offer the app (Open Copilot and the one automatic try), or `null`. */
  app: string | null;
  /** The code to show and copy, or `null`. */
  code: string | null;
  /** Whether the page offers Open the tool server (the web app only). */
  server: boolean;
};

/**
 * Decides what the page shows.
 *
 * - **Web**: a signed-in browser sends the code itself and shows how that ended (a 404 is a
 *   sign-in another account started: `other-account`, without the code). Without a session, the
 *   page shows the code.
 * - **Native** (`link=`): the page never sends the code; it offers it to the app and shows it.
 *   Whoever starts a sign-in chooses `link`, so it only says how to deliver the code and never
 *   skips the ownership signal: a signed-in browser first checks that its account owns the tool
 *   server, shows nothing to copy or open meanwhile, and treats a 404 as `other-account`. A check
 *   that failed otherwise leaves the page as for a browser without a session.
 */
export function doneView(input: DoneInput): DoneView {
  const { id, code, app } = input;
  const result = doneResult(input);
  const busy = waitingFor(input, result);
  const settled = busy === null;
  return {
    result,
    busy,
    app: settled && result === "app" ? app : null,
    code: settled && (result === "app" || result === "confirm") ? code : null,
    server: id !== null && app === null && result !== "other-account",
  };
}

/** The result the page describes: the native branch's, or the web branch's. */
function doneResult({ app, signedIn, owner, ended, code, raw }: DoneInput): string | null {
  if (app !== null) return signedIn && owner === "other" ? "other-account" : "app";
  return ended ?? (code ? "confirm" : raw);
}

/** The heading while the page waits for the server's answer, or `null`. */
function waitingFor(input: DoneInput, result: string | null): string | null {
  const { app, signedIn, owner, id } = input;
  if (app !== null) return signedIn && owner === undefined ? "Checking the sign-in" : null;
  return result === "confirm" && signedIn && id !== null ? "Finishing the sign-in" : null;
}
