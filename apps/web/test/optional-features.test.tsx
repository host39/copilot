// The screens of the optional features: memories, access to other chats, agents and experts,
// plugins, activity, and the switches that turn them on.

import type {
  ChatSummaryResponse,
  Features,
  MemoryResponse,
  PluginListing,
  PluginSourceResponse,
  PluginSummary,
  SettingsResponse,
  SpecialistResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { fetchAccess, resetAccess, saveAccess } from "@web/api/routes/access";
import { keys } from "@web/api/routes/keys";
import { setChatMemory, updateMemory } from "@web/api/routes/memories";
import { clearToken, setToken } from "@web/auth/token";
import AccessForm, { accessModes } from "@web/components/Access/AccessForm";
import ChatMemories, { MemoriesUsed } from "@web/components/Memory/ChatMemories";
import {
  filterMemories,
  MEMORY_MAX_CHARS,
  memoryDraft,
  memorySchema,
  memorySource,
} from "@web/components/Memory/memories";
import { PluginReview } from "@web/components/Plugins/PluginReview";
import { PluginChoices } from "@web/components/Plugins/ProjectPlugins";
import { filterOffers, offers, refLabel, sourceProblems } from "@web/components/Plugins/plugins";
import { agentsFor, roleLabel, roleSchema } from "@web/components/Specialists/specialists";
import { fieldErrors } from "@web/forms";
import { builtFeatures } from "@web/hooks/useFeatures";
import { bySpecialist, filterActivity, resultOf } from "@web/routes/activity/activity";
import { agentSchema } from "@web/routes/project/agent";
import { FeatureList } from "@web/routes/settings/features/page";
import { levelCounts, MemoryRow } from "@web/routes/settings/memory/page";
import { OfferRow } from "@web/routes/settings/plugins/browse";
import { PluginRow } from "@web/routes/settings/plugins/page";
import { SourceRow, sourceSchema } from "@web/routes/settings/plugins/sources";
import type { ReactNode } from "react";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const CHAT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708301";
const PROJECT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708302";
const MEMORY = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708303";
const idle = () => undefined;

const settings: SettingsResponse = {
  instructions: "",
  summarizeChats: true,
  memories: true,
  proposeMemories: false,
  search: true,
  documents: false,
  specialists: false,
  plugins: true,
  statistics: false,
};
const all: Features = {
  memory: true,
  retrieval: true,
  rag: true,
  specialists: true,
  plugins: true,
};

function memory(id: string, extra: Partial<MemoryResponse> = {}): MemoryResponse {
  return {
    id,
    projectId: null,
    chatId: null,
    content: `Memory ${id}`,
    source: "user",
    accepted: true,
    enabled: true,
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  };
}

function render(element: ReactNode, data: [readonly unknown[], unknown][] = []): string {
  const client = new QueryClient();
  setToken("token");
  for (const [key, value] of data) client.setQueryData(key, value);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter>{element}</MemoryRouter>
    </QueryClientProvider>
  );
}

afterEach(() => {
  clearToken();
  resetTransport();
});

describe("the feature switches", () => {
  test("nothing shows before the server answered", () => {
    expect(builtFeatures(undefined)).toEqual({
      memory: false,
      retrieval: false,
      rag: false,
      specialists: false,
      plugins: false,
    });
    expect(builtFeatures(all)).toEqual(all);
  });

  test("a feature the server has off is locked and reads as off", () => {
    const list = (features: Features) =>
      render(
        <FeatureList
          settings={settings}
          features={features}
          services={{ text: null, pictures: null }}
          busy={false}
          onChange={idle}
        />
      );
    expect(list(all)).not.toContain("Turned Off by the Operator");
    const html = list({ ...all, plugins: false });
    expect(html.match(/Turned Off by the Operator/g)).toHaveLength(1);
    expect(html).toContain("Summarize Long Chats");
    expect(list({ ...all, rag: false })).toContain("Turned Off by the Operator");
  });
});

describe("memories", () => {
  const list = [
    memory("mine"),
    memory("project", { projectId: PROJECT }),
    memory("accepted", { source: "model" }),
    memory("proposed", { source: "model", accepted: false }),
  ];
  const ids = (level: string, source: "any" | "you" | "model" | "proposed", text = "") =>
    filterMemories(list, { text, level, source }).map((item) => item.id);

  test("filters by words, level, and source, proposals first", () => {
    expect(ids("any", "any")).toEqual(["proposed", "mine", "project", "accepted"]);
    expect(ids("user", "you")).toEqual(["mine"]);
    expect(ids(PROJECT, "any")).toEqual(["project"]);
    expect(ids("any", "model")).toEqual(["accepted"]);
    expect(ids("any", "proposed")).toEqual(["proposed"]);
    expect(ids("any", "any", "ACC memory")).toEqual(["accepted"]);
  });

  test("the source reads in words", () => {
    expect(list.map((item) => memorySource(item).label)).toEqual([
      "You",
      "You",
      "Model, Accepted",
      "Proposed",
    ]);
  });

  test("a draft from an answer is one line, cut at a word", () => {
    expect(memoryDraft("  One\n\ntwo ")).toBe("One two");
    const draft = memoryDraft("word ".repeat(200));
    expect(draft.length).toBeLessThanOrEqual(MEMORY_MAX_CHARS);
    expect(draft.endsWith("word")).toBe(true);
    expect(memoryDraft("x".repeat(600))).toHaveLength(MEMORY_MAX_CHARS);
  });

  test("the form follows core's limits, counted in characters", () => {
    const parse = (content: string) => memorySchema.safeParse({ content, projectId: "" }).success;
    expect(parse(" ")).toBe(false);
    expect(parse("🙂".repeat(MEMORY_MAX_CHARS))).toBe(true);
    expect(parse("x".repeat(MEMORY_MAX_CHARS + 1))).toBe(false);
  });

  test("a proposal offers Accept and Dismiss, a memory its switch", () => {
    const row = (item: MemoryResponse) =>
      render(
        <MemoryRow
          memory={item}
          usedIn="All Chats"
          busy={false}
          onChange={idle}
          onEdit={idle}
          onDelete={idle}
        />
      );
    const proposal = row(memory("a", { source: "model", accepted: false }));
    expect(proposal).toContain("Accept");
    expect(proposal).toContain("Dismiss");
    expect(proposal).not.toContain('role="switch"');
    expect(row(memory("a"))).not.toContain("Dismiss");
  });

  test("levels count what they hold", () => {
    expect(levelCounts(list, [])).toEqual([{ label: "All Chats", count: 3 }]);
  });

  test("an answer lists the memories it used, and says when one is gone", () => {
    const used = [{ memory: memory(MEMORY, { content: "Likes tea." }), enabled: true }];
    const data: [readonly unknown[], unknown][] = [[keys.chatMemories(CHAT), used]];
    const html = render(<MemoriesUsed chatId={CHAT} ids={[MEMORY, "gone"]} />, data);
    expect(html).toContain("Likes tea.");
    expect(html).toContain("Turn Off Here");
    expect(html).toContain("1 memory was deleted since.");
    expect(render(<ChatMemories chatId={CHAT} />, data)).toContain("Likes tea.");
    expect(render(<ChatMemories chatId={CHAT} />, [[keys.chatMemories(CHAT), []]])).toContain(
      "No memories apply to this chat."
    );
  });
});

describe("access to other chats", () => {
  test("This Project is only offered inside one", () => {
    expect(accessModes(true)).toContain("project");
    expect(accessModes(false)).not.toContain("project");
  });

  test("the form shows the choice, and warns while search is off for the user", () => {
    const form = (search: boolean) =>
      render(<AccessForm owner={{ chatId: CHAT }} inProject={false} />, [
        [keys.chatAccess(CHAT), { mode: "account", chatIds: [] }],
        [keys.settings, { ...settings, search }],
      ]);
    expect(form(true)).toMatch(/checked="" value="account"|value="account" checked=""/);
    expect(form(true)).not.toContain("Search is off for you");
    expect(form(false)).toContain("Search is off for you");
  });
});

describe("the requests", () => {
  function serve(body: unknown) {
    const calls: string[] = [];
    setTransport({
      fetch: async (input, init) => {
        const text = typeof init?.body === "string" ? ` ${init.body}` : "";
        calls.push(`${init?.method ?? "GET"} ${String(input)}${text}`);
        return new Response(JSON.stringify(body), {
          headers: { "content-type": "application/json" },
        });
      },
    });
    return calls;
  }

  test("access is read, saved, and reset for a chat or a project", async () => {
    const access = { mode: "none" as const, chatIds: [] };
    const calls = serve({ data: access });
    expect(await fetchAccess({ chatId: CHAT })).toEqual(access);
    await saveAccess({ projectId: PROJECT }, access);
    await resetAccess({ chatId: CHAT });
    expect(calls).toEqual([
      `GET /api/chats/${CHAT}/access`,
      `PUT /api/projects/${PROJECT}/access {"mode":"none","chatIds":[]}`,
      `DELETE /api/chats/${CHAT}/access`,
    ]);
  });

  test("a proposal is accepted, and a memory turned off for one chat", async () => {
    const saved = memory(MEMORY);
    let calls = serve({ data: saved });
    expect(await updateMemory(MEMORY, { accept: true })).toEqual(saved);
    expect(calls).toEqual([`PATCH /api/memories/${MEMORY} {"accept":true}`]);
    calls = serve({ items: [{ memory: saved, enabled: false }], total: 1 });
    expect((await setChatMemory(CHAT, MEMORY, false))[0]?.enabled).toBe(false);
    expect(calls).toEqual([`PUT /api/chats/${CHAT}/memories/${MEMORY} {"enabled":false}`]);
  });
});

function specialist(
  projectId: string,
  tier: SpecialistResponse["tier"],
  parentId: string | null = null
): SpecialistResponse {
  return {
    projectId,
    name: projectId,
    tier,
    parentId,
    purpose: "Helps.",
    createdAt: AT,
    updatedAt: AT,
  };
}

describe("agents and experts", () => {
  const team = [
    specialist("Shared", "expert"),
    specialist("Food", "expert", "Fitness"),
    specialist("Fitness", "agent"),
  ];

  test("a role needs a purpose, and only an expert has an agent", () => {
    const empty = roleSchema.safeParse({ tier: "agent", parentId: "", purpose: " " });
    expect(empty.success).toBe(false);
    if (!empty.success) expect(fieldErrors(empty.error).purpose).toBe("Say what it is for.");
    expect(roleSchema.parse({ tier: "agent", parentId: PROJECT, purpose: "Runs" })).toEqual({
      tier: "agent",
      purpose: "Runs",
    });
    expect(roleSchema.parse({ tier: "expert", parentId: PROJECT, purpose: "Runs" })).toEqual({
      tier: "expert",
      purpose: "Runs",
      parentId: PROJECT,
    });
  });

  test("an assistant needs no purpose, and has no agent", () => {
    expect(roleSchema.parse({ tier: "assistant", parentId: PROJECT, purpose: " " })).toEqual({
      tier: "assistant",
      purpose: "",
    });
  });

  test("a new agent is a project and its role", () => {
    const made = agentSchema.parse({
      name: "Fitness",
      icon: "",
      instructions: "",
      defaultModelId: "",
      tier: "agent",
      parentId: "",
      purpose: "Tracks runs.",
    });
    expect(made.name).toBe("Fitness");
    expect(made.role).toEqual({ tier: "agent", purpose: "Tracks runs." });
    expect(made).not.toHaveProperty("defaultModelId");
  });

  test("labels name an expert's agent, and lists put it under its agent", () => {
    expect(team.map((item) => roleLabel(item, team))).toEqual([
      "Expert",
      "Expert of Fitness",
      "Agent",
    ]);
    const luna = specialist("Luna", "assistant");
    expect(roleLabel(luna, team)).toBe("Assistant");
    // Activity shows handed-over work, which an assistant never gets.
    expect(bySpecialist([luna, ...team]).map((item) => item.name)).toEqual([
      "Fitness",
      "Food",
      "Shared",
    ]);
    expect(agentsFor(team, "Fitness")).toEqual([]);
    expect(agentsFor(team)).toHaveLength(1);
  });

  test("activity filters by who and by what became of it", () => {
    const task = (id: string, projectId: string, unread: boolean, awaitingApproval = false) =>
      ({ id, projectId, unread, awaitingApproval }) as ChatSummaryResponse;
    const tasks = [
      task("a", "Food", true),
      task("b", "Food", false),
      task("c", "Fitness", true, true),
    ];
    expect(tasks.map(resultOf)).toEqual(["unread", "read", "waiting"]);
    const ids = (who: string, result: "any" | "unread") =>
      filterActivity(tasks, { who, result }).map((item) => item.id);
    expect(ids("any", "any")).toEqual(["a", "b", "c"]);
    expect(ids("Food", "unread")).toEqual(["a"]);
  });
});

describe("plugins", () => {
  const repository = { url: "https://github.com/example/plugins", ref: "v1" };
  const listing = (key: string, extra: Partial<PluginListing> = {}): PluginListing => ({
    key,
    type: "skill",
    name: key,
    description: "Writes notes.",
    version: "1.0.0",
    location: `${key}.md`,
    module: null,
    ...extra,
  });
  const source = (id: string): PluginSourceResponse => ({
    id,
    kind: "marketplace",
    link: { url: "https://example.com/list.json" },
    name: "Example",
    catalogs: [
      {
        repository,
        name: "Plugins",
        plugins: [listing("Notes"), listing("Search", { type: "mcp", description: "The web." })],
        errors: ["bad.md is missing."],
      },
    ],
    error: null,
    createdAt: AT,
    updatedAt: AT,
  });
  const installed: PluginSummary = {
    id: "plugin",
    repository,
    plugin: listing("Notes"),
    toolServerId: null,
    enabled: true,
    createdAt: AT,
    updatedAt: AT,
  };
  const list = offers([source("one"), source("two")], [installed]);

  test("a repository two sources list counts once, with what is installed", () => {
    expect(list.map((offer) => offer.plugin.key)).toEqual(["Notes", "Search"]);
    expect(list.map((offer) => offer.installed?.id)).toEqual(["plugin", undefined]);
  });

  test("offers filter by type and every word", () => {
    const names = (text: string, type: "any" | "mcp") =>
      filterOffers(list, text, type).map((offer) => offer.plugin.name);
    expect(names("", "mcp")).toEqual(["Search"]);
    expect(names("plugins NOTES", "any")).toEqual(["Notes"]);
    expect(names("notes web", "any")).toEqual([]);
  });

  test("links read short, and problems name their repository", () => {
    expect(refLabel(repository)).toBe("example/plugins at v1");
    expect(refLabel({ url: "https://example.com/list.json" })).toBe("example.com/list.json");
    expect(sourceProblems({ ...source("one"), error: "Not reachable." })).toEqual([
      "Not reachable.",
      "Plugins: bad.md is missing.",
    ]);
  });

  test("a source needs an https link; a branch and a name are optional", () => {
    const parse = (url: string, ref = "", name = "") =>
      sourceSchema.safeParse({ kind: "repository", url, ref, name });
    expect(parse("http://example.com").success).toBe(false);
    expect(parse("https://example.com").data).toEqual({
      kind: "repository",
      link: { url: "https://example.com" },
    });
    expect(parse("https://example.com", "main", "Mine").data).toEqual({
      kind: "repository",
      link: { url: "https://example.com", ref: "main" },
      name: "Mine",
    });
  });

  test("the review shows the whole text as plain text", () => {
    const html = render(
      <PluginReview
        review={{ repository, plugin: listing("Notes"), content: "# Do <b>this</b>", digest: "d" }}
        confirm="Install"
        onConfirm={async () => installed}
        onDone={idle}
        onCancel={idle}
      />
    );
    expect(html).toContain("# Do &lt;b&gt;this&lt;/b&gt;");
    expect(html).toContain("Install");
  });

  test("rows: an offer is reviewed, an MCP plugin links its tool server, a source its problems", () => {
    const offer = (index: number) => {
      const item = list[index];
      if (!item) throw new Error("no offer");
      return render(<OfferRow offer={item} busy={false} disabled={false} onReview={idle} />);
    };
    expect(offer(0)).toContain("Installed");
    expect(offer(1)).toContain('aria-label="Review Search"');
    const row = (plugin: PluginSummary) =>
      render(
        <PluginRow
          plugin={plugin}
          busy={false}
          onEnable={idle}
          onRead={idle}
          onUpgrade={idle}
          onRemove={idle}
        />
      );
    expect(row(installed)).toContain('role="switch"');
    expect(row({ ...installed, toolServerId: PROJECT })).toContain("Open Tool Server");
    expect(
      render(
        <SourceRow
          source={source("one")}
          busy={false}
          onRefresh={idle}
          onRename={idle}
          onRemove={idle}
        />
      )
    ).toContain("1 Problem");
  });

  test("a project follows a plugin's own switch or chooses", () => {
    const choices = (choice: boolean | null) =>
      render(
        <PluginChoices
          items={[{ plugin: installed, choice, enabled: true }]}
          busy={false}
          onChoose={idle}
        />
      );
    expect(choices(null)).toContain("Default (On)");
    expect(choices(false)).toMatch(/value="off" selected=""/);
  });
});
