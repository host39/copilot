// Parses sample payloads of the settings, provider, model, file, persona, tool server, and
// schedule routes with the Zod schemas. The response samples have the shapes the Rust tests in
// `packages/contracts/src/` pin, with timestamps as chrono writes them.

import {
  createToolServerRequestSchema,
  fileBodySchema,
  modelListBodySchema,
  personaDetailsBodySchema,
  providerListBodySchema,
  reviewToolServerRequestSchema,
  scheduleBodySchema,
  settingsBodySchema,
  toolServerBodySchema,
  updatePersonaRequestSchema,
  updateToolServerRequestSchema,
} from "@contracts/index";
import { describe, expect, test } from "@rstest/core";

const ID = "019abf6c-2f6e-7a51-8c3e-6d1e2f3a4b5c";
const AT = "2026-11-26T12:00:00Z";
const AT_NANOS = "2026-11-26T12:00:00.123456789Z";

const capabilities = {
  vision: true,
  pdf: false,
  tools: true,
  audioIn: false,
  audioOut: false,
  imageOut: false,
  imageOnly: false,
  reasoning: true,
  reasoningLevels: ["low", "medium", "high"],
  defaultReasoning: null,
};

describe("responses", () => {
  test("settings", () => {
    expect(
      settingsBodySchema.parse({
        data: {
          instructions: "",
          messageTokens: 50_000,
          memories: true,
          proposeMemories: false,
          search: false,
          documents: false,
          specialists: false,
          plugins: true,
          statistics: false,
        },
      }).data.instructions
    ).toBe("");
  });

  test("a connection names its headers and says whether it has a key", () => {
    const provider = {
      id: ID,
      key: "gateway",
      name: "Gateway",
      kind: "openai",
      preset: "custom",
      api: "chat_completions",
      baseUrl: "https://llm.example.com/v1",
      hasApiKey: true,
      headerNames: ["CF-Access-Client-Id"],
      tags: ["restricted"],
      audience: "selected",
      status: { checkedAt: AT_NANOS, error: "The provider rejected its API key." },
      models: [{ id: ID, remoteId: "model-large", displayName: "Model Large", available: false }],
    };
    const { items } = providerListBodySchema.parse({ items: [provider], total: 1 });
    expect(items[0]).toEqual(provider);
    expect(() =>
      providerListBodySchema.parse({ items: [{ ...provider, api: "completions" }], total: 1 })
    ).toThrow();
  });

  test("a model without known limits", () => {
    const body = modelListBodySchema.parse({
      items: [
        {
          id: ID,
          providerId: ID,
          providerName: "Anthropic",
          kind: "anthropic",
          preset: "anthropic",
          remoteId: "claude-model",
          displayName: "Claude",
          contextWindow: 200000,
          maxOutputTokens: null,
          capabilities,
          reasoningOffWithTools: false,
          isDefault: true,
        },
      ],
      total: 1,
    });
    expect(body.items[0]?.maxOutputTokens).toBeNull();
    expect(body.items[0]?.isDefault).toBe(true);
  });

  test("file with one owner", () => {
    const { data } = fileBodySchema.parse({
      data: {
        id: ID,
        personaId: null,
        chatId: ID,
        name: "notes.md",
        mediaType: "text/markdown",
        sizeBytes: 1200,
        tokenEstimate: 300,
        pageCount: null,
        document: null,
        included: true,
        createdAt: AT,
      },
    });
    expect(data.chatId).toBe(ID);
  });

  test("persona details carry the capacity bar", () => {
    const { data } = personaDetailsBodySchema.parse({
      data: {
        id: ID,
        name: "Research",
        icon: "",
        instructions: "",
        defaultModelId: null,
        reasoning: null,
        builtinTools: ["schedules"],
        toolServerIds: [ID],
        pinned: false,
        kind: "agent",
        privileged: false,
        parentId: null,
        purpose: "",
        createdAt: AT,
        updatedAt: AT,
        capacity: { used: 9000, window: 10000, level: "warn" },
      },
    });
    expect(data.capacity.level).toBe("warn");
  });

  test("accepting tools requires the displayed review token", () => {
    expect(reviewToolServerRequestSchema.safeParse({}).success).toBe(false);
    expect(reviewToolServerRequestSchema.safeParse({ reviewToken: "" }).success).toBe(false);
  });

  test("tool server before its first test", () => {
    const { data } = toolServerBodySchema.parse({
      data: {
        id: ID,
        name: "Docs",
        slug: "docs",
        transport: "http",
        url: "https://mcp.example.com/mcp",
        stdio: null,
        device: null,
        approval: "ask",
        toolModes: { search_docs: "off" },
        enabled: true,
        credentials: "missing",
        authMode: "oauth",
        oauth: {
          state: "needs_sign_in",
          clientId: null,
          clientSecret: "missing",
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
        createdAt: AT,
        updatedAt: AT,
      },
    });
    expect(data.toolModes.search_docs).toBe("off");
    expect(data.oauth?.state).toBe("needs_sign_in");
  });

  test("stdio tool server: the program without its environment's values", () => {
    const { data } = toolServerBodySchema.parse({
      data: {
        id: ID,
        name: "Files",
        slug: "files",
        transport: "stdio",
        url: null,
        stdio: {
          command: "/usr/local/bin/files-mcp",
          args: ["--root", "/srv/data dir"],
          envNames: ["API_KEY"],
          env: "set",
          cwd: ID,
        },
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
      },
    });
    expect(data.url).toBeNull();
    expect(data.stdio?.args).toEqual(["--root", "/srv/data dir"]);
    const request = createToolServerRequestSchema.parse({
      name: "Files",
      transport: "stdio",
      stdio: { command: "/usr/local/bin/files-mcp" },
    });
    expect(request.stdio?.args).toEqual([]);
    expect(request.stdio?.env).toEqual({});
  });

  test("schedule paused by the scheduler", () => {
    const { data } = scheduleBodySchema.parse({
      data: {
        id: ID,
        personaId: ID,
        modelId: null,
        sourceChatId: null,
        name: "Morning news",
        cron: "0 7 * * 1-5",
        timezone: "Europe/Berlin",
        description: "Weekdays at 07:00",
        prompt: "Summarize the news.",
        reasoning: null,
        onAsk: "deny",
        onMissed: "run",
        createdBy: "assistant",
        enabled: false,
        nextRunAt: null,
        lastRunAt: AT,
        lastStatus: "awaiting_approval",
        lastError: null,
        consecutiveFailures: 0,
        disabledReason: "Model removed",
        review: null,
        createdAt: AT,
        updatedAt: AT,
      },
    });
    expect(data.lastStatus).toBe("awaiting_approval");
  });

  test("rejects values the server never sends", () => {
    const result = settingsBodySchema.safeParse({ data: {} });
    expect(result.success).toBe(false);
    const status = scheduleBodySchema.shape.data.shape.lastStatus.safeParse("awaitingApproval");
    expect(status.success).toBe(false);
  });
});

describe("requests", () => {
  test("PATCH keeps null apart from an absent field", () => {
    expect(updatePersonaRequestSchema.parse({ defaultModelId: null })).toEqual({
      defaultModelId: null,
    });
    expect(updatePersonaRequestSchema.parse({})).toEqual({});
    expect(updateToolServerRequestSchema.parse({ credentials: null }).credentials).toBeNull();
  });

  test("tool server headers default to none", () => {
    const request = createToolServerRequestSchema.parse({
      name: "Docs",
      url: "https://mcp.example.com/mcp",
    });
    expect(request.headers).toEqual({});
  });
});
