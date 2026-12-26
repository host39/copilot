// Sharing connections and tool servers: what the Access sections send, the user page's grant
// switches (and the locked "everyone" case), the read-only pages of the tool servers shared with a
// regular user, the tools menu's rows, and the requests of the user's own
// credentials and sign-in.

import type {
  ModelGrant,
  ProviderModel,
  ProviderResponse,
  SharedToolServerResponse,
  ToolServerResponse,
  UserResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ApiError, resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import {
  clearOwnCredentials,
  confirmAnySignIn,
  saveProviderAccess,
  saveToolServerAccess,
  saveUserAccess,
  setOwnCredentials,
} from "@web/api/routes/sharing";
import { clearToken, setToken } from "@web/auth/token";
import { serverRows } from "@web/components/Chat/tools";
import path from "@web/routes/path";
import { ProviderAccess } from "@web/routes/settings/provider/access";
import {
  accessChanged,
  providerAccessBody,
  setGrants,
  switchState,
  toAudience,
  toGrants,
  toggleGrant,
  toolServerAccessBody,
  toShare,
  userAccessBody,
} from "@web/routes/settings/sharing";
import { ToolServerAccess } from "@web/routes/settings/tool-server/access";
import { credentialsSchema } from "@web/routes/settings/tool-server/forms";
import { SharedToolServerDetails } from "@web/routes/settings/tool-server/shared";
import { needsSetup } from "@web/routes/settings/tool-server/sign-in";
import ToolServersPage from "@web/routes/settings/tool-servers/page";
import { UserGrants } from "@web/routes/settings/user/grants";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const ADMIN = "0195d6a4-1b2c-7d3e-8f40-123456789abc";
const GRACE = "0195d6a4-1b2c-7d3e-8f40-123456789abd";
const HOPPER = "0195d6a4-1b2c-7d3e-8f40-123456789abe";
const TEAM = "0196f6a4-7c1e-7d2a-9b3c-0000000000a1";
const ALL = "0196f6a4-7c1e-7d2a-9b3c-0000000000a2";
const M1 = "0196f6a4-7c1e-7d2a-9b3c-0000000000b1";
const M2 = "0196f6a4-7c1e-7d2a-9b3c-0000000000b2";
const M3 = "0196f6a4-7c1e-7d2a-9b3c-0000000000b3";
const DOCS = "0196f6a4-7c1e-7d2a-9b3c-0000000000c1";
const OPEN = "0196f6a4-7c1e-7d2a-9b3c-0000000000c2";

function account(id: string, extra: Partial<UserResponse> = {}): UserResponse {
  const names: Record<string, string> = { [ADMIN]: "Ada", [GRACE]: "Grace", [HOPPER]: "Hopper" };
  const name = names[id] ?? "User";
  return {
    id,
    username: name.toLowerCase(),
    displayName: name,
    role: id === ADMIN ? "administrator" : "user",
    disabled: false,
    pending: false,
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  };
}

function provider(
  id: string,
  name: string,
  extra: Partial<ProviderResponse> = {}
): ProviderResponse {
  return {
    id,
    key: name.toLowerCase(),
    name,
    kind: "openai",
    preset: "openai",
    api: "responses",
    baseUrl: "https://llm.example.com/v1",
    hasApiKey: true,
    headerNames: ["X-Team"],
    tags: ["team:a"],
    audience: "selected",
    status: { checkedAt: AT, error: null },
    models: [],
    ...extra,
  };
}

function model(id: string, displayName: string): ProviderModel {
  return { id, remoteId: displayName.toLowerCase(), displayName, available: true };
}

function server(
  id: string,
  name: string,
  extra: Partial<ToolServerResponse> = {}
): ToolServerResponse {
  return {
    id,
    name,
    slug: name.toLowerCase(),
    transport: "http",
    url: "https://mcp.secret.example.com/mcp",
    stdio: null,
    device: null,
    approval: "ask",
    toolModes: {},
    enabled: true,
    credentials: "missing",
    authMode: "headers",
    oauth: null,
    protocolVersion: null,
    tools: null,
    toolsFetchedAt: null,
    reviewRequired: false,
    reviewToken: "shown-list",
    shared: null,
    access: "owner",
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  };
}

function given(id: string, name: string, extra: Partial<SharedToolServerResponse> = {}) {
  return {
    id,
    name,
    slug: name.toLowerCase(),
    transport: "http",
    authMode: "headers",
    credentials: "per_user",
    enabled: true,
    tools: [
      { name: "search", title: "Search Docs", description: "Finds pages.", mode: "auto" },
      { name: "delete_page", title: null, description: "Deletes a page.", mode: "off" },
    ],
    ownCredentials: "missing",
    signIn: null,
    signInExpiresAt: null,
    ...extra,
  } satisfies SharedToolServerResponse;
}

/** The input tag that follows the first `>label<`, as a switch or checkbox renders it. */
function control(html: string, label: string): string {
  const at = html.indexOf(`>${label}<`);
  expect(at).toBeGreaterThan(-1);
  const input = html.slice(at).match(/<input[^>]*>/);
  return input ? input[0] : "";
}

/** The checkbox tag whose label reads `label` (the input comes first in its label). */
function checkbox(html: string, label: string): string {
  const at = html.indexOf(`>${label}<`);
  expect(at).toBeGreaterThan(-1);
  return (html.slice(0, at).match(/<input[^>]*>/g) ?? []).at(-1) ?? "";
}

/** Whether the radio named `name` with `value` renders checked. */
function radio(html: string, value: string): boolean {
  return (html.match(/<input[^>]*>/g) ?? []).some(
    (input) =>
      input.includes('type="radio"') &&
      input.includes(`value="${value}"`) &&
      input.includes('checked=""')
  );
}

type Seed = [readonly unknown[], unknown];

function render(url: string, me: UserResponse, seeds: Seed[], element: React.ReactElement) {
  const client = new QueryClient();
  setToken("token");
  client.setQueryData(["auth", "me", "token"], me);
  for (const [key, value] of seeds) client.setQueryData(key, value);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path="*" element={element} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

type Call = { url: string; method: string; body: unknown };
let calls: Call[] = [];

function serve(...answers: (() => Response)[]): void {
  setTransport({
    server: () => "",
    token: () => "token",
    fetch: async (input, init) => {
      calls.push({
        url: input,
        method: init?.method ?? "GET",
        body: typeof init?.body === "string" ? JSON.parse(init.body) : undefined,
      });
      const answer = answers[Math.min(calls.length - 1, answers.length - 1)];
      return answer();
    },
  });
}

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });

afterEach(() => {
  clearToken();
  resetTransport();
  calls = [];
});

describe("the access section's state", () => {
  test("a choice reads and writes as an audience", () => {
    expect(toShare(null)).toBe("private");
    expect(toShare("everyone")).toBe("everyone");
    expect(toShare("selected")).toBe("selected");
    expect(toAudience("private")).toBeNull();
    expect(toAudience("everyone")).toBe("everyone");
    expect(toAudience("selected")).toBe("selected");
  });

  test("a connection sends each user's models, sorted, without empty or unknown ones", () => {
    const body = providerAccessBody({ [HOPPER]: [M2, M1], [GRACE]: [], [ADMIN]: ["not-a-model"] }, [
      M1,
      M2,
    ]);
    expect(body).toEqual({ grants: [{ userId: HOPPER, modelIds: [M1, M2] }] });
  });

  test("grants toggle per user and a user left with none disappears", () => {
    const start = toGrants([{ userId: GRACE, modelIds: [M1] }]);
    expect(toggleGrant(start, GRACE, M2, true)).toEqual({ [GRACE]: [M1, M2] });
    expect(toggleGrant(start, GRACE, M1, false)).toEqual({});
    expect(toggleGrant(start, HOPPER, M1, true)).toEqual({ [GRACE]: [M1], [HOPPER]: [M1] });
    expect(setGrants(start, GRACE, [M1, M2])).toEqual({ [GRACE]: [M1, M2] });
    expect(setGrants(start, GRACE, [])).toEqual({});
    expect(accessChanged(start, toggleGrant(start, GRACE, M1, true))).toBe(false);
    expect(accessChanged(start, toggleGrant(start, GRACE, M2, true))).toBe(true);
  });

  test("a tool server sends its credentials choice and users only when selected", () => {
    expect(toolServerAccessBody("private", "per_user", [GRACE])).toEqual({
      audience: null,
      credentials: "per_user",
      userIds: [],
    });
    expect(toolServerAccessBody("everyone", "shared", [GRACE])).toEqual({
      audience: "everyone",
      credentials: "shared",
      userIds: [],
    });
    expect(toolServerAccessBody("selected", "per_user", [HOPPER, GRACE])).toEqual({
      audience: "selected",
      credentials: "per_user",
      userIds: [GRACE, HOPPER],
    });
  });

  test("saving puts the body on the item's access route", async () => {
    serve(() => json({ data: { audience: "selected", grants: [] } }));
    await saveProviderAccess(TEAM, { grants: [] });
    serve(() => json({ data: { audience: "selected", credentials: "shared", userIds: [GRACE] } }));
    await saveToolServerAccess(DOCS, {
      audience: "selected",
      credentials: "shared",
      userIds: [GRACE],
    });
    expect(calls).toEqual([
      { url: `/api/providers/${TEAM}/access`, method: "PUT", body: { grants: [] } },
      {
        url: `/api/tool-servers/${DOCS}/access`,
        method: "PUT",
        body: { audience: "selected", credentials: "shared", userIds: [GRACE] },
      },
    ]);
  });
});

describe("the Access sections", () => {
  const users: Seed = [
    keys.usersAll,
    [account(ADMIN), account(GRACE), account(HOPPER, { disabled: true })],
  ];
  function connection(extra: Partial<ProviderResponse>, grants: ModelGrant[] = []) {
    const models = [model(M1, "Fast"), model(M2, "Smart")];
    return render(
      "/",
      account(ADMIN),
      [[keys.providerAccess(TEAM), { audience: "selected", grants }], users],
      <ProviderAccess provider={provider(TEAM, "Team", { models, ...extra })} />
    );
  }

  test("a connection for selected users lists its models per user, the granted ones checked", () => {
    const html = connection({}, [{ userId: GRACE, modelIds: [M1] }]);
    expect(html).toContain("1 of 2 models");
    expect(html).toContain("0 of 2 models");
    expect(html).toContain("@ada");
    expect(html).toContain("@grace");
    // A disabled account cannot be granted anything.
    expect(html).not.toContain("@hopper");
    expect(html.match(/type="checkbox"[^>]*checked=""/g)).toHaveLength(1);
    expect(checkbox(html.slice(html.indexOf("Grace")), "Fast")).toContain('checked=""');
    expect(checkbox(html.slice(html.indexOf("Grace")), "Smart")).not.toContain('checked=""');
  });

  test("a connection for everyone has nothing to choose", () => {
    const html = connection({ audience: "everyone" });
    expect(html).toContain("Every user can use every model");
    expect(html).not.toContain("@grace");
    expect(html).not.toContain("Save Access");
  });

  test("a connection without models has nothing to grant yet", () => {
    expect(connection({ models: [] })).toContain("once the server has read them");
  });

  function tools(
    credentials: "per_user" | "shared",
    audience: "everyone" | "selected" | null,
    extra: Partial<ToolServerResponse> = {}
  ) {
    return render(
      "/",
      account(ADMIN),
      [[keys.toolServerAccess(DOCS), { audience, credentials, userIds: [GRACE] }], users],
      <ToolServerAccess server={server(DOCS, "Docs", extra)} />
    );
  }

  test("a token server offers each user's own credentials or the shared ones", () => {
    const html = tools("per_user", "everyone");
    expect(radio(html, "per_user")).toBe(true);
    expect(html).toContain("Each User Enters Their Own");
    expect(html).toContain("Use These Credentials for Everyone");
    expect(radio(tools("shared", "everyone"), "shared")).toBe(true);
  });

  test("a private server shows no credentials choice", () => {
    expect(tools("per_user", null)).not.toContain("Each User Enters Their Own");
  });

  test("an OAuth server explains that every user signs in with their own account", () => {
    const html = tools("per_user", "everyone", { authMode: "oauth" });
    expect(html).toContain("Every user signs in with their own account");
    expect(html).not.toContain("Each User Enters Their Own");
  });

  test("selected users are picked by checkbox", () => {
    const html = tools("per_user", "selected");
    expect(html).toContain("@grace");
    expect(html).not.toContain("@hopper");
  });
});

describe("the user page's switches", () => {
  const everyone = provider(ALL, "Company", {
    audience: "everyone",
    models: [model(M3, "Company Chat")],
  });
  const selected = provider(TEAM, "Team", { models: [model(M1, "Fast"), model(M2, "Smart")] });

  const seeds = (modelIds: string[], toolServerIds: string[]): Seed[] => [
    [keys.providers, [everyone, selected]],
    [
      keys.toolServers,
      [
        server(DOCS, "Docs", { shared: { audience: "selected", credentials: "per_user" } }),
        server(OPEN, "Open", { shared: { audience: "everyone", credentials: "shared" } }),
        server("0196f6a4-7c1e-7d2a-9b3c-0000000000c3", "Mine"),
      ],
    ],
    [keys.userAccess(GRACE), { modelIds, toolServerIds }],
  ];

  const page = (modelIds: string[], toolServerIds: string[]) =>
    render(
      "/",
      account(ADMIN),
      seeds(modelIds, toolServerIds),
      <UserGrants user={account(GRACE)} />
    );

  test("lists every connection and shared tool server, never a private one", () => {
    const html = page([], []);
    expect(html).toContain("Model Access");
    expect(html).toContain("Tool Server Access");
    for (const label of ["Company", "Team", "Fast", "Smart", "Docs", "Open"]) {
      expect(html).toContain(label);
    }
    expect(html).not.toContain(">Mine<");
  });

  test("a switch follows the user's grants", () => {
    const html = page([M1], [DOCS]);
    expect(control(html, "Fast")).toContain('aria-checked="true"');
    expect(control(html, "Smart")).toContain('aria-checked="false"');
    expect(control(html, "Fast")).not.toContain('disabled=""');
    expect(control(html, "Docs")).toContain('aria-checked="true"');
  });

  test("what is shared with everyone is on and locked", () => {
    const html = page([], []);
    for (const label of ["Company Chat", "Open"]) {
      expect(control(html, label)).toContain('aria-checked="true"');
      expect(control(html, label)).toContain('disabled=""');
    }
    expect(html).toContain("Shared with everyone");
    expect(control(html, "Smart")).toContain('aria-checked="false"');
  });

  test("the body keeps only grants of items shared with selected users", () => {
    expect(userAccessBody(new Set([M1, M3, DOCS, OPEN, "stale"]), [M1, M2], [DOCS])).toEqual({
      modelIds: [M1],
      toolServerIds: [DOCS],
    });
    expect(switchState("everyone", false)).toEqual({ on: true, locked: true });
    expect(switchState("selected", true)).toEqual({ on: true, locked: false });
    expect(switchState("selected", false)).toEqual({ on: false, locked: false });
  });

  test("saving replaces the user's grants", async () => {
    serve(() => json({ data: { modelIds: [M1], toolServerIds: [] } }));
    await saveUserAccess(GRACE, { modelIds: [M1], toolServerIds: [] });
    expect(calls).toEqual([
      {
        url: `/api/users/${GRACE}/access`,
        method: "PUT",
        body: { modelIds: [M1], toolServerIds: [] },
      },
    ]);
  });
});

describe("what a regular user sees", () => {
  const grace = account(GRACE);
  test("shared tool servers list with what still needs the user", () => {
    const html = render(
      path.toolServers,
      grace,
      [
        [keys.toolServers, []],
        [
          keys.sharedToolServers,
          [
            given(DOCS, "Docs"),
            given(OPEN, "Open", { ownCredentials: "set" }),
            given("0196f6a4-7c1e-7d2a-9b3c-0000000000c4", "Wiki", {
              authMode: "oauth",
              signIn: "needs_sign_in",
            }),
          ],
        ],
      ],
      <ToolServersPage />
    );
    expect(html).toContain("Shared with You");
    expect(html).toContain(`href="/settings/tools/${DOCS}"`);
    expect(html).toContain("Needs your credentials");
    expect(html).toContain("Needs Sign-In");
    expect(html).not.toContain("add-tool-server-secret");
  });

  const open = (data: SharedToolServerResponse) =>
    render(
      `/settings/tools/${data.id}`,
      grace,
      [[keys.sharedToolServer(data.id), data]],
      <SharedToolServerDetails id={data.id} />
    );

  test("a server page shows its tools and modes read-only", () => {
    const html = open(given(DOCS, "Docs"));
    expect(html).toContain("Search Docs");
    expect(html).toContain("delete_page");
    expect(html).toContain("Deletes a page.");
    expect(html).toContain(">Auto<");
    expect(html).toContain(">Off<");
    for (const control of [
      'type="radio"',
      "Delete Tool Server",
      "Save Client",
      "Remove Key",
      'name="url"',
      "secret",
      "Access</h3>",
    ]) {
      expect(html).not.toContain(control);
    }
  });

  test("a per-user token server asks for the user's own token and headers", () => {
    const html = open(given(DOCS, "Docs"));
    expect(html).toContain("Your Credentials");
    expect(html).toContain('name="bearer"');
    expect(html).toContain("Save My Credentials");
    expect(html).toContain("None yet");
    expect(html).not.toContain("Remove My Credentials");
    const stored = open(given(DOCS, "Docs", { ownCredentials: "set" }));
    expect(stored).toContain("Replace My Credentials");
    expect(stored).toContain("Remove My Credentials");
    // Only that the token is stored, never what it is.
    expect(stored).toContain(">Stored<");
  });

  test("a server with the administrator's credentials has nothing to enter", () => {
    const html = open(given(DOCS, "Docs", { credentials: "shared" }));
    expect(html).toContain("There is nothing to enter");
    expect(html).not.toContain("<input");
  });

  test("an OAuth server offers the user's own sign-in and no client settings", () => {
    const html = open(given(DOCS, "Docs", { authMode: "oauth", signIn: "signed_in" }));
    expect(html).toContain("Your Sign-In");
    expect(html).toContain("Sign In Again");
    expect(html).toContain("Sign Out");
    expect(html).toContain("Signed In");
    expect(html).not.toContain('name="clientId"');
    expect(html).not.toContain("Redirect URI");
    expect(open(given(DOCS, "Docs", { authMode: "oauth", signIn: "needs_sign_in" }))).not.toContain(
      "Sign Out"
    );
  });

  test("needsSetup follows the server's way of authenticating", () => {
    expect(needsSetup(given(DOCS, "Docs"))).toBe(true);
    expect(needsSetup(given(DOCS, "Docs", { ownCredentials: "set" }))).toBe(false);
    expect(needsSetup(given(DOCS, "Docs", { credentials: "shared" }))).toBe(false);
    expect(needsSetup(given(DOCS, "Docs", { authMode: "none" }))).toBe(false);
    expect(needsSetup(given(DOCS, "Docs", { authMode: "oauth", signIn: "expired" }))).toBe(true);
    expect(needsSetup(given(DOCS, "Docs", { authMode: "oauth", signIn: "signed_in" }))).toBe(false);
  });
});

describe("the user's own credentials and sign-in", () => {
  test("the form sends the token and headers as the user's own", async () => {
    const body = credentialsSchema.parse({
      bearer: " tok-123 ",
      rows: [{ id: 1, name: "X-Team", value: "core" }],
    });
    serve(() => json({ data: given(DOCS, "Docs", { ownCredentials: "set" }) }));
    const saved = await setOwnCredentials(DOCS, body);
    expect(saved.ownCredentials).toBe("set");
    expect(calls).toEqual([
      {
        url: `/api/shared/tool-servers/${DOCS}/credentials`,
        method: "PUT",
        body: { bearer: "tok-123", headers: { "X-Team": "core" } },
      },
    ]);
  });

  test("clearing deletes them and expects no body", async () => {
    serve(() => new Response(null, { status: 204 }));
    await clearOwnCredentials(DOCS);
    expect(calls).toEqual([
      { url: `/api/shared/tool-servers/${DOCS}/credentials`, method: "DELETE", body: undefined },
    ]);
  });

  test("a code goes to the server's own route, and to the shared one when that says 403", async () => {
    serve(
      () => json({ error: { code: "FORBIDDEN", message: "No." } }, 403),
      () => json({ data: given(DOCS, "Docs", { authMode: "oauth", signIn: "signed_in" }) })
    );
    const saved = await confirmAnySignIn(DOCS, "ABCD-EFGH");
    expect("signIn" in saved && saved.signIn).toBe("signed_in");
    expect(calls.map((call) => [call.method, call.url])).toEqual([
      ["POST", `/api/tool-servers/${DOCS}/oauth/confirm`],
      ["POST", `/api/shared/tool-servers/${DOCS}/oauth/confirm`],
    ]);
    expect(calls[1]?.body).toEqual({ code: "ABCD-EFGH" });
  });

  test("any other refusal passes through", async () => {
    serve(() => json({ error: { code: "NOT_FOUND", message: "No." } }, 404));
    await expect(confirmAnySignIn(DOCS, "ABCD-EFGH")).rejects.toBeInstanceOf(ApiError);
    expect(calls).toHaveLength(1);
  });
});

describe("the tools menu's rows", () => {
  test("shared servers join the list, marked, and a per-user one without credentials says so", () => {
    const rows = serverRows(
      [server(OPEN, "Mine")],
      null,
      [],
      [
        given(DOCS, "Docs"),
        given(OPEN, "Wiki", { ownCredentials: "set" }),
        given(DOCS, "Off", { enabled: false }),
      ]
    );
    expect(rows).toEqual([
      { id: OPEN, name: "Mine", on: false, fromPersona: false, review: false },
      {
        id: DOCS,
        name: "Docs",
        on: false,
        fromPersona: false,
        review: false,
        shared: true,
        setup: true,
      },
      { id: OPEN, name: "Wiki", on: false, fromPersona: false, review: false, shared: true },
    ]);
  });

  test("an administrator's list marks other shared servers without asking for setup", () => {
    const rows = serverRows(
      [server(DOCS, "Docs", { shared: { audience: "everyone", credentials: "per_user" } })],
      null,
      []
    );
    expect(rows[0]).toMatchObject({ shared: true });
    expect(rows[0]).not.toHaveProperty("setup");
  });

  test("a shared server follows the persona and the chat like any other", () => {
    const rows = serverRows(
      undefined,
      { toolServerIds: [DOCS], builtinTools: [] },
      [{ serverId: OPEN, enabled: true }],
      [given(DOCS, "Docs"), given(OPEN, "Wiki")]
    );
    expect(rows.map((row) => [row.on, row.fromPersona])).toEqual([
      [true, true],
      [true, false],
    ]);
  });
});
