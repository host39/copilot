// Where the Copilot server lives. The server URL is the origin (plus an optional path prefix) that
// serves the SPA, `/health`, and the API under `/api`.
//
// - Web builds talk to the server that served the page: the server URL is "" and requests go to
//   relative `/api/...` URLs (the dev server proxies `/api` and `/health` to the API). Setting
//   `PUBLIC_API_URL` at build time names another server instead, for example a worktree's API.
// - Native builds (Tauri) have no server of their own: the app under the page keeps the URL the
//   user entered, and sends every request there itself (see `native.ts`).

import { isTauri } from "@tauri-apps/api/core";

/** API routes live under this prefix of the server URL. */
export const API_PREFIX = "/api";

/** The server the native app is connected to. */
let connected: string | undefined;

/** Whether this bundle runs inside the Tauri shell (Linux, Android). */
export function isNative(): boolean {
  return isTauri();
}

/** Whether this bundle runs in the Android app (the only one with a back button to handle). */
export function isAndroid(): boolean {
  return isNative() && /\bAndroid\b/.test(globalThis.navigator?.userAgent ?? "");
}

/**
 * Checks a server URL and returns it without a trailing slash, or `undefined` when it is not an
 * absolute `http` or `https` URL without credentials, query, or fragment.
 */
export function parseServerUrl(value: string): string | undefined {
  let url: URL;
  try {
    url = new URL(value.trim());
  } catch {
    return undefined;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return undefined;
  if (url.username || url.password || url.search || url.hash) return undefined;
  return `${url.origin}${url.pathname.replace(/\/+$/, "")}`;
}

/** Whether `host` (a URL's hostname) is loopback or a private address: RFC 1918, CGNAT, unique local IPv6. */
export function isPrivateHost(host: string): boolean {
  const name = host.toLowerCase().replace(/^\[|\]$/g, "");
  if (name === "localhost" || name.endsWith(".localhost")) return true;
  if (name === "::1") return true;
  if (/^f[cd][0-9a-f]{0,2}:/.test(name)) return true;
  const octets = name.split(".").map(Number);
  if (
    octets.length !== 4 ||
    !octets.every((octet) => Number.isInteger(octet) && octet >= 0 && octet <= 255)
  ) {
    return false;
  }
  const [a = 0, b = 0] = octets;
  return (
    a === 127 ||
    a === 10 ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 100 && b >= 64 && b <= 127)
  );
}

/**
 * Whether connecting to `url` needs the user's explicit consent first: plain `http` sends the
 * password and token unencrypted, which is only acceptable on loopback and private addresses.
 */
export function needsHttpWarning(url: string): boolean {
  const parsed = new URL(url);
  return parsed.protocol === "http:" && !isPrivateHost(parsed.hostname);
}

/** The server URL fixed at build time: "" (same origin) unless `PUBLIC_API_URL` is set. */
export function buildServerUrl(): string {
  const value = import.meta.env.PUBLIC_API_URL?.trim();
  return value ? (parseServerUrl(value) ?? "") : "";
}

/** The server's URL: in native builds the one the app is connected to, if any. */
export function serverUrl(): string | undefined {
  return isNative() ? connected : buildServerUrl();
}

/** Native builds: what the app said its server is. */
export function setServerUrl(url: string | undefined): void {
  connected = url;
}
