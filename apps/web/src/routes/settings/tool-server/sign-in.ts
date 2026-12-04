// OAuth sign-in to a tool server: what its state reads as, opening the sign-in page, the code
// that finishes a sign-in that came back, and what the page a sign-in returns to
// (`/oauth/done`) says.

import type { SharedToolServerResponse, SignInState, ToolServerResponse } from "@copilot/contracts";
import type { BadgeTone } from "@web/components/Badge/Badge";

/** How often a native app checks whether the sign-in in the system browser finished. */
export const SIGN_IN_POLL_MS = 3_000;

/** A confirmation code as the server makes them: two groups of four letters. */
const CODE = /^[A-Z]{4}-[A-Z]{4}$/;

/** The uuid shape of a server id, so only an id ever becomes a link or a request. */
const SERVER_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Whether `value` looks like a tool server's id. */
export function isServerId(value: string): boolean {
  return SERVER_ID.test(value);
}

/** A native app's link state as the server takes them: 22 to 128 base64url characters. */
const LINK_STATE = /^[A-Za-z0-9_-]{22,128}$/;

/** Whether `value` looks like a native app's link state. */
export function isLinkState(value: string): boolean {
  return LINK_STATE.test(value);
}

/** The `link` parameter of `/oauth/done` (a native sign-in), or `null` when absent or not one. */
export function linkStateParam(value: string | null): string | null {
  return value !== null && isLinkState(value) ? value : null;
}

/**
 * The confirmation code in the fragment of `/oauth/done` or of an app link (`#ABCD-EFGH`), which
 * only the browser that came back from the sign-in page has; `null` when there is none or it is
 * not one.
 */
export function confirmationCode(hash: string): string | null {
  let code: string;
  try {
    code = decodeURIComponent(hash.replace(/^#/, "")).toUpperCase();
  } catch {
    // Broken percent-encoding: no code.
    return null;
  }
  return CODE.test(code) ? code : null;
}

/**
 * What a server's sign-in looks like now, to tell when a sign-in started from this page has
 * finished: the state and the access token's expiry change with every sign-in that sets one.
 */
export function signInMark(server: ToolServerResponse): string {
  return `${server.oauth?.state ?? "none"} ${server.oauth?.expiresAt ?? ""}`;
}

/** `signInMark` for a server shared with the caller: their own sign-in. */
export function sharedMark(server: SharedToolServerResponse): string {
  return `${server.signIn ?? "none"} ${server.signInExpiresAt ?? ""}`;
}

/**
 * Whether a server shared with the caller still needs something from them before its tools work:
 * their own token or headers, or their own sign-in.
 */
export function needsSetup(
  server: Pick<SharedToolServerResponse, "authMode" | "credentials" | "ownCredentials" | "signIn">
): boolean {
  if (server.authMode === "oauth") return server.signIn !== "signed_in";
  return (
    server.authMode === "headers" &&
    server.credentials === "per_user" &&
    server.ownCredentials !== "set"
  );
}

/** The badge of a sign-in state. */
export function signInBadge(state: SignInState): { label: string; tone: BadgeTone } {
  switch (state) {
    case "signed_in":
      return { label: "Signed in", tone: "ok" };
    case "expired":
      return { label: "Expired: sign in again", tone: "warn" };
    default:
      return { label: "Needs sign-in", tone: "warn" };
  }
}

/** Whether an OAuth server has no usable sign-in. */
export function needsSignIn(server: ToolServerResponse): boolean {
  return server.authMode === "oauth" && server.oauth?.state !== "signed_in";
}

/**
 * Opens the authorization page. The web app leaves for it (the sign-in comes back to this
 * server's `/oauth/done`); in the native apps the navigation guard hands any outside address to
 * the system browser, and the app stays where it is.
 */
export function openSignIn(url: string, target: Pick<Location, "assign"> = window.location): void {
  target.assign(url);
}

/**
 * The results `/api/oauth/callback` sends the browser to `/oauth/done` with (`confirm` with a
 * code in the fragment); `signed-in` and `other-account` are what the page makes of `confirm`,
 * and `app` is `confirm` for a sign-in a native app started, which the page hands back to it.
 */
export type SignInResult =
  | "app"
  | "confirm"
  | "signed-in"
  | "other-account"
  | "denied"
  | "expired"
  | "failed";

/** What `/oauth/done` says for a `result`; anything unknown reads as failed. */
export function doneMessage(result: string | null): { title: string; body: string } {
  switch (result) {
    case "app":
      return {
        title: "Back to the Copilot app",
        body: "Copilot should open and finish signing in by itself. If it does not open, press Open Copilot, or enter this code where the app asks for it. Enter it only in your own Copilot: if someone sent you the link that brought you here, close this page.",
      };
    case "confirm":
      return {
        title: "Finish signing in",
        body: "Enter this code on the tool server's page in Copilot (in the app, where it asks for the code from the browser). Enter it only in your own Copilot: if someone sent you the link that brought you here, close this page.",
      };
    case "signed-in":
      return {
        title: "Signed in",
        body: "The tool server is signed in. You can close this window and go back to Copilot.",
      };
    case "other-account":
      return {
        title: "Sign-in not finished",
        body: "This sign-in was started from another Copilot account, so it was not used. If someone sent you the link, close this page; do not pass anything on.",
      };
    case "denied":
      return {
        title: "Sign-in cancelled",
        body: "Access was not granted at the sign-in page. Start again from the tool server's settings to try once more.",
      };
    case "expired":
      return {
        title: "Sign-in expired",
        body: "This sign-in took longer than 10 minutes or was already used. Start it again from the tool server's settings.",
      };
    default:
      return {
        title: "Sign-in failed",
        body: "The sign-in did not finish. Start it again from the tool server's settings; if it keeps failing, check the server's address.",
      };
  }
}
