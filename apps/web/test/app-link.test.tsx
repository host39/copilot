// The native apps' sign-in link (`copilot://oauth/done`): how it is built and read, the sign-ins
// an app waits for (wrong server, expired, replayed, forged), one confirmation at a time when the
// link and the typed code race, the done page's native branch, and the start request's body.

import type { ToolServerResponse, UserResponse } from "@copilot/contracts";
import { afterEach, beforeEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ApiError, resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import { startSignIn } from "@web/api/routes/tool-servers";
import { clearToken, setToken } from "@web/auth/token";
import { serverUrl, setServerUrl } from "@web/config";
import SignInDonePage from "@web/routes/oauth-done/page";
import { checkOwner, doneView } from "@web/routes/oauth-done/view";
import path from "@web/routes/path";
import {
  appLink,
  claimSignIn,
  confirmOnce,
  finishLink,
  firstOpen,
  forgetSignIn,
  newLinkState,
  PENDING_MS,
  parseAppLink,
  pendingUntil,
  rememberSignIn,
} from "@web/routes/settings/tool-server/app-link";
import ToolServerPage from "@web/routes/settings/tool-server/page";
import { doneMessage, linkStateParam } from "@web/routes/settings/tool-server/sign-in";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const ID = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100";
const OTHER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708101";
const STATE = "bmF0aXZlLWFwcC1zdGF0ZS0x";
const ORIGIN = "http://192.168.1.10:3000";
const CODE = "BCDF-GHJK";
const NOW = Date.parse("2026-11-29T10:00:00Z");

const LINK = `copilot://oauth/done?server=${ID}&state=${STATE}#${CODE}`;

/** A Map-backed storage, as `localStorage` or `sessionStorage`. */
function storage(): Storage {
  const items = new Map<string, string>();
  return {
    get length() {
      return items.size;
    },
    clear: () => items.clear(),
    key: (index: number) => [...items.keys()][index] ?? null,
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => {
      items.set(key, value);
    },
    removeItem: (key: string) => {
      items.delete(key);
    },
  };
}

function install(name: "localStorage" | "sessionStorage"): void {
  Object.defineProperty(globalThis, name, { configurable: true, value: storage() });
}

const signedIn = {
  id: ID,
  name: "Docs",
  oauth: { state: "signed_in" },
} as unknown as ToolServerResponse;

/** A confirmation endpoint that records each code and answers when told to. */
function endpoint() {
  const sent: string[] = [];
  const waiting: { resolve: (server: ToolServerResponse) => void; reject: (e: unknown) => void }[] =
    [];
  const send = (server: string, code: string) => {
    sent.push(`${server} ${code}`);
    return new Promise<ToolServerResponse>((resolve, reject) => {
      waiting.push({ resolve, reject });
    });
  };
  return { sent, waiting, send };
}

beforeEach(() => {
  install("localStorage");
  install("sessionStorage");
});

afterEach(() => {
  clearToken();
  resetTransport();
  Reflect.deleteProperty(globalThis, "localStorage");
  Reflect.deleteProperty(globalThis, "sessionStorage");
});

describe("the link", () => {
  test("carries the server, the app's state, and the code in the fragment", () => {
    expect(appLink(ID, STATE, CODE)).toBe(LINK);
    expect(parseAppLink(LINK)).toEqual({ server: ID, state: STATE, code: CODE });
    // Schemes and hosts compare without case; codes are typed in any case.
    expect(parseAppLink(LINK.replace("copilot://oauth", "Copilot://OAuth"))?.server).toBe(ID);
    expect(parseAppLink(LINK.replace(CODE, "bcdf-ghjk"))?.code).toBe(CODE);
    expect(parseAppLink(`copilot://oauth/done?state=${STATE}&server=${ID}#${CODE}`)).not.toBeNull();
  });

  test("anything else is malformed", () => {
    for (const value of [
      "",
      "copilot://",
      `copilot://oauth/done?server=${ID}&state=${STATE}`,
      `copilot://oauth/done#${CODE}`,
      `copilot://oauth/done#${CODE}?server=${ID}&state=${STATE}`,
      `copilot://evil/done?server=${ID}&state=${STATE}#${CODE}`,
      `copilot://oauth/done/x?server=${ID}&state=${STATE}#${CODE}`,
      `copilot://oauth/done?server=${ID}&state=${STATE}&code=${CODE}#${CODE}`,
      `copilot://oauth/done?server=${ID}&server=${OTHER}&state=${STATE}#${CODE}`,
      `copilot://oauth/done?server=../settings&state=${STATE}#${CODE}`,
      `copilot://oauth/done?server=${ID}&state=short#${CODE}`,
      `copilot://oauth/done?server=${ID}&state=${STATE}%3D#${CODE}`,
      `copilot://oauth/done?server=${ID}&state=${STATE}#<script>`,
      `copilot://oauth/done?server=${ID}&state=${STATE}#%E0%A4%A`,
      `https://oauth/done?server=${ID}&state=${STATE}#${CODE}`,
      `javascript://oauth/done?server=${ID}&state=${STATE}#${CODE}`,
      `${LINK}${"x".repeat(600)}`,
    ]) {
      expect(parseAppLink(value)).toBeNull();
    }
  });

  test("link states are 16 random bytes in base64url, as the server takes them", () => {
    const first = newLinkState();
    expect(first).toMatch(/^[A-Za-z0-9_-]{22}$/);
    expect(newLinkState()).not.toBe(first);
    const max = {
      getRandomValues: <T extends ArrayBufferView>(bytes: T) => {
        new Uint8Array(bytes.buffer).fill(255);
        return bytes;
      },
    } as Pick<Crypto, "getRandomValues">;
    expect(newLinkState(max)).toBe("_____________________w");
    expect(linkStateParam(first)).toBe(first);
    expect(linkStateParam("short")).toBeNull();
    expect(linkStateParam(null)).toBeNull();
  });
});

describe("the sign-ins an app waits for", () => {
  test("a link that matches one is acted on once", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    expect(claimSignIn(LINK, ORIGIN, NOW + 1_000)).toEqual({
      ok: true,
      link: { server: ID, state: STATE, code: CODE },
    });
    // Replayed: the sign-in is used up.
    expect(claimSignIn(LINK, ORIGIN, NOW + 2_000)).toEqual({ ok: false, reason: "unknown" });
  });

  test("a link for a server this app is not waiting for does nothing", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const other = appLink(OTHER, STATE, CODE);
    expect(claimSignIn(other, ORIGIN, NOW)).toEqual({ ok: false, reason: "unknown" });
    // The real one still works.
    expect(claimSignIn(LINK, ORIGIN, NOW).ok).toBe(true);
  });

  test("a forged state or another Copilot server leaves the waiting sign-in alone", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const forged = appLink(ID, "Zm9yZ2VkLWxpbmstc3RhdGUtMQ", CODE);
    expect(claimSignIn(forged, ORIGIN, NOW)).toEqual({ ok: false, reason: "mismatch" });
    expect(claimSignIn(LINK, "https://other.example.com", NOW)).toEqual({
      ok: false,
      reason: "mismatch",
    });
    expect(claimSignIn(LINK, undefined, NOW)).toEqual({ ok: false, reason: "mismatch" });
    expect(claimSignIn(LINK, ORIGIN, NOW).ok).toBe(true);
  });

  test("a sign-in waits 20 minutes; a later link says it came too late, once", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    expect(PENDING_MS).toBe(20 * 60 * 1000);
    const late = NOW + PENDING_MS;
    expect(claimSignIn(LINK, ORIGIN, late)).toEqual({ ok: false, reason: "expired" });
    expect(claimSignIn(LINK, ORIGIN, late)).toEqual({ ok: false, reason: "unknown" });
  });

  test("a malformed link never touches the waiting sign-ins", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    expect(claimSignIn("copilot://oauth/done", ORIGIN, NOW)).toEqual({
      ok: false,
      reason: "malformed",
    });
    expect(claimSignIn(LINK, ORIGIN, NOW).ok).toBe(true);
  });

  test("a new sign-in of a server replaces the old one, and a finished one is forgotten", () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const next = "bmV3ZXItbGluay1zdGF0ZS0y";
    rememberSignIn({ server: ID.toUpperCase(), state: next, origin: ORIGIN }, NOW + 1);
    expect(claimSignIn(LINK, ORIGIN, NOW + 2)).toEqual({ ok: false, reason: "mismatch" });
    rememberSignIn({ server: OTHER, state: STATE, origin: ORIGIN }, NOW + 3);
    forgetSignIn(OTHER, NOW + 4);
    expect(claimSignIn(appLink(OTHER, STATE, CODE), ORIGIN, NOW + 5).ok).toBe(false);
    expect(claimSignIn(appLink(ID, next, CODE), ORIGIN, NOW + 6).ok).toBe(true);
  });

  test("garbage in storage reads as nothing waiting", () => {
    globalThis.localStorage.setItem("copilot.sign-in.pending", "{not json");
    expect(claimSignIn(LINK, ORIGIN, NOW)).toEqual({ ok: false, reason: "unknown" });
    globalThis.localStorage.setItem(
      "copilot.sign-in.pending",
      JSON.stringify([{ server: ID, state: 1 }, null, "x"])
    );
    expect(claimSignIn(LINK, ORIGIN, NOW)).toEqual({ ok: false, reason: "unknown" });
  });
});

describe("the link and the typed code", () => {
  test("the link alone finishes the sign-in with the owner's session", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    const finishing = finishLink(LINK, ORIGIN, confirm.send, NOW);
    expect(confirm.sent).toEqual([`${ID} ${CODE}`]);
    confirm.waiting[0]?.resolve(signedIn);
    expect(await finishing).toEqual({ kind: "signed-in", server: signedIn });
    // The same link again does nothing.
    expect(await finishLink(LINK, ORIGIN, confirm.send, NOW)).toEqual({
      kind: "ignored",
      reason: "unknown",
    });
    expect(confirm.sent).toHaveLength(1);
  });

  test("the typed code alone finishes it, and a link that arrives later is ignored", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    const typed = confirmOnce(ID, "bcdf ghjk", confirm.send);
    confirm.waiting[0]?.resolve(signedIn);
    expect(await typed).toBe(signedIn);
    expect(await finishLink(LINK, ORIGIN, confirm.send, NOW)).toEqual({
      kind: "ignored",
      reason: "unknown",
    });
    expect(confirm.sent).toEqual([`${ID} bcdf ghjk`]);
  });

  test("a confirmation with nothing waiting (the web app) writes nothing", async () => {
    const confirm = endpoint();
    const typed = confirmOnce(ID, CODE, confirm.send);
    confirm.waiting[0]?.resolve(signedIn);
    expect(await typed).toBe(signedIn);
    expect(globalThis.localStorage.getItem("copilot.sign-in.pending")).toBeNull();
  });

  test("when both arrive at once, one code is sent and both see the result", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    const linked = finishLink(LINK, ORIGIN, confirm.send, NOW);
    const typed = confirmOnce(ID, CODE, confirm.send);
    confirm.waiting[0]?.resolve(signedIn);
    expect(await linked).toEqual({ kind: "signed-in", server: signedIn });
    expect(await typed).toBe(signedIn);
    expect(confirm.sent).toEqual([`${ID} ${CODE}`]);
  });

  test("a mistyped code sent first does not keep the link from finishing", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    const typed = confirmOnce(ID, "BCDF-GHJL", confirm.send);
    const linked = finishLink(LINK, ORIGIN, confirm.send, NOW);
    const wrong = new ApiError(400, {
      error: "That code does not match the one the browser showed.",
      code: "VALIDATION_ERROR",
      field: "code",
    });
    confirm.waiting[0]?.reject(wrong);
    await expect(typed).rejects.toBe(wrong);
    await Promise.resolve();
    await Promise.resolve();
    expect(confirm.sent).toEqual([`${ID} BCDF-GHJL`, `${ID} ${CODE}`]);
    confirm.waiting[1]?.resolve(signedIn);
    expect(await linked).toEqual({ kind: "signed-in", server: signedIn });
  });

  test("a refused link reports the server's error for the server's page", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    const linked = finishLink(LINK, ORIGIN, confirm.send, NOW);
    const gone = new ApiError(400, {
      error: "No sign-in of this server is waiting for a code. Start it again with Sign in.",
      code: "VALIDATION_ERROR",
      field: "code",
    });
    confirm.waiting[0]?.reject(gone);
    expect(await linked).toEqual({ kind: "failed", server: ID, error: gone });
  });

  test("a link that came too late asks for the code on the server's page", async () => {
    rememberSignIn({ server: ID, state: STATE, origin: ORIGIN }, NOW);
    const confirm = endpoint();
    expect(await finishLink(LINK, ORIGIN, confirm.send, NOW + PENDING_MS + 1)).toEqual({
      kind: "expired",
      server: ID,
    });
    expect(confirm.sent).toEqual([]);
  });
});

describe("the done page", () => {
  const page = (entry: string) =>
    renderToString(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={[entry]}>
          <Routes>
            <Route path={path.oauthDone} element={<SignInDonePage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  const native = `${path.oauthDone}?result=confirm&server=${ID}&link=${STATE}#${CODE}`;

  test("hands a native sign-in back to the app and always shows the code to copy", () => {
    const html = page(native);
    expect(html).toContain("Back to the Copilot App");
    expect(html).toContain("Open Copilot");
    expect(html).toContain(`href="copilot://oauth/done?server=${ID}&amp;state=${STATE}#${CODE}"`);
    expect(html).toContain(CODE);
    expect(html).toContain("Copy Code");
    // Not the web app in the system browser.
    expect(html).not.toContain("Open the Tool Server");
  });

  test("a signed-in browser shows no code and no link until its account owns the server", () => {
    setToken("token");
    const html = page(native);
    expect(html).toContain("Checking the sign-in");
    expect(html).not.toContain("Finishing the sign-in");
    expect(html).not.toContain("Open Copilot");
    expect(html).not.toContain("copilot://");
    expect(html).not.toContain(CODE);
  });

  test("the native branch asks who owns the server without sending the code", async () => {
    const asked: string[] = [];
    setTransport({
      server: () => "",
      token: () => "token",
      fetch: async (input, init) => {
        asked.push(`${init?.method ?? "GET"} ${String(input)}`);
        return new Response(JSON.stringify({ error: "No such tool server.", code: "NOT_FOUND" }), {
          status: 404,
          headers: { "Content-Type": "application/json" },
        });
      },
    });
    expect(await checkOwner(ID)).toBe("other");
    expect(asked).toEqual([`GET /api/tool-servers/${ID}`]);
    expect(await checkOwner(ID, async () => signedIn)).toBe("owner");
    expect(
      await checkOwner(ID, () =>
        Promise.reject(new ApiError(500, { error: "Broken.", code: "INTERNAL" }))
      )
    ).toBe("unknown");
    expect(await checkOwner(ID, () => Promise.reject(new TypeError("offline")))).toBe("unknown");
  });

  test("another user's native sign-in in a signed-in browser shows no code and no link", () => {
    const app = appLink(ID, STATE, CODE);
    const base = { id: ID, code: CODE, app, raw: "confirm", ended: undefined };
    // Bob started the sign-in with a link state of his choosing and sent the URL to Alice, whose
    // browser is signed in to the same Copilot: the server has no such tool server for her.
    const other = doneView({ ...base, signedIn: true, owner: "other" });
    expect(other).toEqual({
      result: "other-account",
      busy: null,
      app: null,
      code: null,
      server: false,
    });
    expect(doneMessage(other.result).title).toBe("Sign-in not finished");
    // While the check runs, nothing to copy or open.
    expect(doneView({ ...base, signedIn: true, owner: undefined })).toMatchObject({
      busy: "Checking the sign-in",
      app: null,
      code: null,
    });
    // The owner's own browser, a check that failed, and a browser without a session: the
    // native branch, which never sends the code itself.
    for (const view of [
      doneView({ ...base, signedIn: true, owner: "owner" }),
      doneView({ ...base, signedIn: true, owner: "unknown" }),
      doneView({ ...base, signedIn: false, owner: undefined }),
    ]) {
      expect(view).toEqual({ result: "app", busy: null, app, code: CODE, server: false });
    }
  });

  test("the web branch keeps its own confirmation", () => {
    const base = { id: ID, code: CODE, app: null, raw: "confirm", owner: undefined };
    expect(doneView({ ...base, signedIn: true, ended: undefined })).toMatchObject({
      busy: "Finishing the sign-in",
      code: null,
    });
    expect(doneView({ ...base, signedIn: true, ended: "other-account" })).toMatchObject({
      result: "other-account",
      code: null,
      server: false,
    });
    expect(doneView({ ...base, signedIn: false, ended: undefined })).toMatchObject({
      result: "confirm",
      code: CODE,
      server: true,
    });
  });

  test("a web sign-in, or a link value that is not one, keeps the web page", () => {
    for (const entry of [
      `${path.oauthDone}?result=confirm&server=${ID}#${CODE}`,
      `${path.oauthDone}?result=confirm&server=${ID}&link=short#${CODE}`,
      `${path.oauthDone}?result=confirm&server=${ID}&link=${STATE}%22%3E#${CODE}`,
    ]) {
      const html = page(entry);
      expect(html).not.toContain("Open Copilot");
      expect(html).not.toContain("copilot://");
      expect(html).toContain("Finish Signing In");
      expect(html).toContain("Copy Code");
      expect(html).toContain("Open the Tool Server");
    }
  });

  test("a native sign-in that did not come back has no link", () => {
    for (const result of ["denied", "expired", "failed"]) {
      const html = page(`${path.oauthDone}?result=${result}&server=${ID}&link=${STATE}`);
      expect(html).not.toContain("Open Copilot");
      expect(html).not.toContain("Copy Code");
    }
  });

  test("tries to open the app once per sign-in in a tab", () => {
    expect(firstOpen(STATE)).toBe(true);
    expect(firstOpen(STATE)).toBe(false);
    expect(firstOpen("bmV3ZXItbGluay1zdGF0ZS0y")).toBe(true);
    Reflect.deleteProperty(globalThis, "sessionStorage");
    expect(firstOpen("dGhpcmQtbGluay1zdGF0ZS0z")).toBe(false);
  });
});

describe("the sign-in panel in the apps", () => {
  const user: UserResponse = {
    id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
    username: "ada",
    displayName: "Ada",
    role: "user",
    disabled: false,
    pending: false,
    createdAt: "2026-11-26T10:00:00Z",
    updatedAt: "2026-11-26T10:00:00Z",
  };
  const oauthServer = {
    id: ID,
    name: "Docs",
    slug: "docs",
    transport: "http",
    url: "https://mcp.example.com/mcp",
    stdio: null,
    device: null,
    approval: "ask",
    toolModes: {},
    enabled: true,
    credentials: "none",
    authMode: "oauth",
    oauth: {
      state: "needs_sign_in",
      clientId: null,
      clientSecret: "none",
      expiresAt: null,
      redirectUri: null,
    },
    protocolVersion: null,
    tools: null,
    toolsFetchedAt: null,
    reviewRequired: false,
    reviewToken: "shown-list",
    shared: null,
    access: "owner",
    createdAt: "2026-11-26T10:00:00Z",
    updatedAt: "2026-11-26T10:00:00Z",
  } as unknown as ToolServerResponse;

  /** The server's page, opened afresh: as after the app was ended or the page left. */
  const panel = () => {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    client.setQueryData(keys.toolServer(ID), oauthServer);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[`/settings/tools/${ID}`]}>
          <Routes>
            <Route path={path.toolServer} element={<ToolServerPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  };

  beforeEach(() => {
    Object.defineProperty(globalThis, "isTauri", { value: true, configurable: true });
    setServerUrl(ORIGIN);
  });

  afterEach(() => {
    Reflect.deleteProperty(globalThis, "isTauri");
  });

  test("a stored sign-in keeps the code field on a page opened again", () => {
    const origin = serverUrl();
    expect(origin).toBeDefined();
    expect(panel()).not.toContain('name="code"');
    rememberSignIn({ server: ID, state: STATE, origin: origin ?? "" });
    const html = panel();
    expect(html).toContain("Code From the Browser");
    expect(html).toContain('name="code"');
    expect(html).toContain("Finish Sign-In");
  });

  test("the field lasts as long as the stored sign-in, for this server and Copilot server", () => {
    const origin = serverUrl() ?? "";
    rememberSignIn({ server: ID, state: STATE, origin }, NOW);
    expect(pendingUntil(ID, origin, NOW)).toBe(NOW + PENDING_MS);
    expect(pendingUntil(ID.toUpperCase(), origin, NOW + PENDING_MS - 1)).toBe(NOW + PENDING_MS);
    expect(pendingUntil(ID, origin, NOW + PENDING_MS)).toBeUndefined();
    expect(pendingUntil(OTHER, origin, NOW)).toBeUndefined();
    expect(pendingUntil(ID, "http://192.168.1.11:3000", NOW)).toBeUndefined();
    expect(pendingUntil(ID, undefined, NOW)).toBeUndefined();
    // Stored 20 minutes ago: the page no longer asks.
    expect(panel()).not.toContain('name="code"');
    rememberSignIn({ server: OTHER, state: STATE, origin });
    expect(panel()).not.toContain('name="code"');
    rememberSignIn({ server: ID, state: STATE, origin: "http://192.168.1.11:3000" });
    expect(panel()).not.toContain('name="code"');
  });

  test("a finished sign-in takes the field with it", () => {
    rememberSignIn({ server: ID, state: STATE, origin: serverUrl() ?? "" });
    expect(panel()).toContain('name="code"');
    forgetSignIn(ID);
    expect(panel()).not.toContain('name="code"');
  });
});

describe("starting a sign-in", () => {
  test("the apps send their link state; the web app sends no body", async () => {
    const bodies: (BodyInit | null | undefined)[] = [];
    const types: (string | null)[] = [];
    setTransport({
      server: () => "",
      token: () => "token",
      fetch: async (_input, init) => {
        bodies.push(init?.body);
        types.push(new Headers(init?.headers).get("Content-Type"));
        return new Response(
          JSON.stringify({
            data: {
              authorizationUrl: "https://auth.example.com/authorize",
              expiresAt: "2026-11-29T10:10:00Z",
            },
          }),
          { headers: { "Content-Type": "application/json" } }
        );
      },
    });
    await startSignIn(ID, STATE);
    await startSignIn(ID);
    expect(bodies[0]).toBe(JSON.stringify({ linkState: STATE }));
    expect(types[0]).toBe("application/json");
    expect(bodies[1]).toBeUndefined();
    expect(types[1]).toBeNull();
  });
});
