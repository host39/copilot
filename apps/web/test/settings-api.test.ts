// The request helpers of the Settings screens: each one's method, path,
// query, and body, and how it reads the answer.

import { afterEach, describe, expect, test } from "@rstest/core";
import { resetTransport, setTransport } from "@web/api/client";
import {
  fetchSessions,
  revokeOtherSessions,
  revokeSession,
  updateProfile,
} from "@web/api/routes/auth";
import { fetchModels } from "@web/api/routes/models";
import { fetchProviders } from "@web/api/routes/providers";
import { fetchSettings, updateSettings } from "@web/api/routes/settings";
import {
  createToolServer,
  deleteToolServer,
  fetchToolServer,
  fetchToolServers,
  reviewToolServer,
  testToolServer,
  updateToolServer,
} from "@web/api/routes/tool-servers";
import {
  approveUser,
  deleteUser,
  enrollUser,
  fetchUsers,
  inviteUser,
  unlockUser,
  updateUser,
} from "@web/api/routes/users";

type Call = { url: string; method: string; body: BodyInit | null | undefined };

let calls: Call[] = [];

function serve(answer: () => Response): void {
  setTransport({
    server: () => "",
    token: () => "token",
    fetch: async (input, init) => {
      calls.push({ url: input, method: init?.method ?? "GET", body: init?.body });
      return answer();
    },
  });
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

const empty = () => new Response(null, { status: 204 });

/** The one request the last call sent. */
function sent(): { url: string; method: string; body: unknown } {
  expect(calls).toHaveLength(1);
  const call = calls[0] as Call;
  return {
    url: call.url,
    method: call.method,
    body: typeof call.body === "string" ? JSON.parse(call.body) : call.body,
  };
}

const AT = "2026-11-26T10:00:00Z";
const ID = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100";
const MODEL = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708101";

const user = {
  id: ID,
  username: "grace",
  displayName: "Grace",
  role: "user",
  disabled: false,
  pending: false,
  createdAt: AT,
  updatedAt: AT,
};

const session = {
  id: ID,
  current: true,
  methods: ["password"],
  assurance: "single",
  createdAt: AT,
  lastUsedAt: AT,
  expiresAt: AT,
  userAgent: "Mozilla/5.0",
};

const provider = {
  id: ID,
  key: "main",
  name: "OpenAI",
  kind: "openai",
  preset: "openai",
  api: "responses",
  baseUrl: "https://api.openai.com/v1",
  hasApiKey: true,
  headerNames: [],
  tags: [],
  audience: "everyone",
  status: { checkedAt: AT, error: null },
  models: [{ id: MODEL, remoteId: "gpt", displayName: "GPT", available: true }],
};

const model = {
  id: MODEL,
  providerId: ID,
  providerName: "OpenAI",
  kind: "openai",
  preset: "openai",
  remoteId: "gpt",
  displayName: "GPT",
  contextWindow: 128_000,
  maxOutputTokens: null,
  capabilities: {
    vision: true,
    pdf: true,
    tools: true,
    audioIn: false,
    audioOut: false,
    imageOut: false,
    imageOnly: false,
    reasoning: false,
    reasoningLevels: [],
    defaultReasoning: null,
  },
  reasoningOffWithTools: false,
  isDefault: true,
};

const server = {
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
  credentials: "missing",
  authMode: "none",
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
};

afterEach(() => {
  calls = [];
  resetTransport();
});

describe("account", () => {
  test("renames the caller", async () => {
    serve(() => json({ data: { ...user, displayName: "Grace H." } }));
    expect((await updateProfile({ displayName: "Grace H." })).displayName).toBe("Grace H.");
    expect(sent()).toEqual({
      url: "/api/auth/me",
      method: "PATCH",
      body: { displayName: "Grace H." },
    });
  });

  test("lists, revokes, and revokes the other sessions", async () => {
    serve(() => json({ items: [session], total: 1 }));
    expect((await fetchSessions())[0]?.current).toBe(true);
    expect(sent().url).toBe("/api/auth/sessions");

    calls = [];
    serve(empty);
    await revokeSession("a/b");
    expect(sent()).toMatchObject({ url: "/api/auth/sessions/a%2Fb", method: "DELETE" });

    calls = [];
    await revokeOtherSessions();
    expect(sent()).toMatchObject({ url: "/api/auth/sessions/revoke-others", method: "POST" });
  });

  test("reads and saves the personal instructions", async () => {
    serve(() =>
      json({
        data: {
          instructions: "Be brief.",
          messageTokens: 50_000,
          memories: true,
          proposeMemories: false,
          search: false,
          documents: false,
          specialists: false,
          plugins: true,
          statistics: false,
        },
      })
    );
    expect(await fetchSettings()).toEqual({
      instructions: "Be brief.",
      messageTokens: 50_000,
      memories: true,
      proposeMemories: false,
      search: false,
      documents: false,
      specialists: false,
      plugins: true,
      statistics: false,
    });
    calls = [];
    await updateSettings({ instructions: "Be brief." });
    expect(sent()).toEqual({
      url: "/api/settings",
      method: "PATCH",
      body: { instructions: "Be brief." },
    });
  });
});

describe("providers", () => {
  test("lists the connections and the models the caller may use", async () => {
    serve(() => json({ items: [provider], total: 1 }));
    expect((await fetchProviders())[0]?.models[0]?.remoteId).toBe("gpt");
    expect(sent().url).toBe("/api/providers");

    calls = [];
    serve(() => json({ items: [model], total: 1 }));
    expect((await fetchModels())[0]?.isDefault).toBe(true);
    expect(sent().url).toBe("/api/models");
  });
});

describe("tool servers", () => {
  test("lists, reads, creates, and updates servers", async () => {
    serve(() => json({ items: [server], total: 1 }));
    expect((await fetchToolServers())[0]?.slug).toBe("docs");
    expect(sent().url).toBe("/api/tool-servers");

    calls = [];
    serve(() => json({ data: server }));
    expect((await fetchToolServer(ID)).name).toBe("Docs");
    expect(sent().url).toBe(`/api/tool-servers/${ID}`);

    calls = [];
    serve(() => json({ data: server }, 201));
    await createToolServer({
      name: "Docs",
      url: "https://mcp.example.com/mcp",
      headers: { "X-Team": "a" },
      approval: "ask",
    });
    expect(sent()).toMatchObject({
      url: "/api/tool-servers",
      method: "POST",
      body: { name: "Docs", headers: { "X-Team": "a" }, approval: "ask" },
    });

    calls = [];
    serve(() => json({ data: server }));
    await updateToolServer(ID, { credentials: null, toolModes: { search: "auto" } });
    expect(sent()).toEqual({
      url: `/api/tool-servers/${ID}`,
      method: "PATCH",
      body: { credentials: null, toolModes: { search: "auto" } },
    });
  });

  test("tests, reviews, and deletes a server", async () => {
    serve(() =>
      json({ data: { server, changes: { added: ["search"], removed: [], changed: [] } } })
    );
    expect((await testToolServer(ID)).changes.added).toEqual(["search"]);
    expect(sent()).toMatchObject({ url: `/api/tool-servers/${ID}/test`, method: "POST" });

    calls = [];
    serve(() => json({ data: server }));
    await reviewToolServer(ID, { reviewToken: server.reviewToken });
    expect(sent()).toEqual({
      url: `/api/tool-servers/${ID}/review`,
      method: "POST",
      body: { reviewToken: "shown-list" },
    });

    calls = [];
    serve(empty);
    await deleteToolServer(ID);
    expect(sent()).toMatchObject({ url: `/api/tool-servers/${ID}`, method: "DELETE" });
  });
});

describe("users", () => {
  test("pages through accounts 100 at a time", async () => {
    serve(() => json({ items: [user], total: 101 }));
    const page = await fetchUsers(100);
    expect(page.total).toBe(101);
    expect(sent().url).toBe("/api/admin/users?offset=100&limit=100");
  });

  test("invites, resets, updates, approves, unlocks, and deletes accounts", async () => {
    const enrollment = { user, enrollment: "secret", expiresAt: AT, passkeysEnded: 0 };
    const invitation = { username: "grace", displayName: "Grace", role: "user" } as const;
    serve(() => json({ data: enrollment }, 201));
    expect((await inviteUser(invitation)).enrollment).toBe("secret");
    expect(sent()).toEqual({
      url: "/api/admin/users/invite",
      method: "POST",
      body: invitation,
    });

    calls = [];
    serve(() => json({ data: enrollment }));
    await enrollUser(ID);
    expect(sent()).toMatchObject({ url: `/api/admin/users/${ID}/enroll`, method: "POST" });

    calls = [];
    serve(() => json({ data: { ...user, disabled: true } }));
    expect((await updateUser(ID, { disabled: true })).disabled).toBe(true);
    expect(sent()).toEqual({
      url: `/api/admin/users/${ID}`,
      method: "PATCH",
      body: { disabled: true },
    });

    calls = [];
    serve(empty);
    await unlockUser(ID);
    expect(sent()).toMatchObject({ url: `/api/admin/users/${ID}/unlock`, method: "POST" });

    calls = [];
    await approveUser(ID);
    expect(sent()).toMatchObject({ url: `/api/admin/users/${ID}/approve`, method: "POST" });

    calls = [];
    await deleteUser(ID);
    expect(sent()).toMatchObject({ url: `/api/admin/users/${ID}`, method: "DELETE" });
  });
});
