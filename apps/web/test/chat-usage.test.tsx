// What a thread used: the numbers of its header, what an answer drew on, the summary in place of
// earlier messages, and an answer's menu.

import type { HistorySummaryResponse, MessageResponse } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { began, MessageList } from "@web/components/Chat/MessageList";
import { usedIn, usedNothing } from "@web/components/Chat/used";
import { joined } from "@web/routes/chat/messages";
import type { ToolCall, ToolResult } from "@web/routes/chat/stream";
import { chatUsage, summarizedCount, usageText } from "@web/routes/chat/usage";
import { type ComponentProps, createElement } from "react";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const CHAT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708301";

function message(
  id: string,
  role: MessageResponse["role"],
  extra: Partial<MessageResponse> = {}
): MessageResponse {
  return {
    id,
    chatId: CHAT,
    role,
    status: "complete",
    finishReason: role === "assistant" ? "stop" : null,
    modelId: null,
    parts: [{ type: "text", text: `Text of ${id}` }],
    usage: null,
    details: null,
    error: null,
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  };
}

const served = (details: object) => details as MessageResponse["details"];

const summary: HistorySummaryResponse = {
  throughMessageId: "t1",
  text: "They planned a trip.",
  model: "gpt",
  tokens: 10,
  sourceTokens: 100,
  inputTokens: null,
  outputTokens: null,
  durationMs: 900,
  createdAt: AT,
};

const conversation = [
  message("q1", "user"),
  message("a1", "assistant", { details: served({ totalMs: 1_000, cost: 0.01 }) }),
  message("t1", "tool"),
  message("q2", "user"),
  message("a2", "assistant", { details: served({ totalMs: 2_800, cost: null }) }),
];

const render = (props: Partial<ComponentProps<typeof MessageList>>) =>
  renderToString(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>
        {createElement(MessageList, { messages: conversation, ...props })}
      </MemoryRouter>
    </QueryClientProvider>
  );

describe("earlier messages", () => {
  const [q1, a1, t1, q2, a2] = conversation as [
    MessageResponse,
    MessageResponse,
    MessageResponse,
    MessageResponse,
    MessageResponse,
  ];
  const part = { items: [q1, a1, t1], earlier: false };

  test("go in front of what is on screen", () => {
    const current = { items: [q2, a2], earlier: true };
    expect(joined(part, "q2", current)).toEqual({ items: conversation, earlier: false });
  });

  test("are dropped when the screen starts somewhere else by now", () => {
    const current = { items: [a2], earlier: true };
    expect(joined(part, "q2", current)).toBe(current);
    expect(joined(part, "q2", undefined)).toBeUndefined();
  });

  test("are offered, also below a summary once its messages show", () => {
    const earlier = { busy: false, load: () => {} };
    const shows = (props: Partial<ComponentProps<typeof MessageList>>) =>
      render({ messages: conversation, ...props }).includes("Show Earlier Messages");
    expect(shows({})).toBe(false);
    expect(shows({ earlier })).toBe(true);
    expect(shows({ earlier, summary })).toBe(false);
    expect(shows({ earlier, summary, target: "message-q1" })).toBe(true);
    expect(render({ messages: conversation, earlier, summary })).toContain(
      "Summary of Earlier Messages"
    );
  });

  test("are not in the numbers, which say so", () => {
    expect(chatUsage(conversation, null, true).partial).toBe(true);
    expect(chatUsage(conversation, null).partial).toBe(false);
  });
});

describe("chat usage", () => {
  test("counts messages without tool results, and averages what is known", () => {
    expect(chatUsage(conversation, summary)).toEqual({
      partial: false,
      messages: 4,
      summarized: 2,
      replyMs: 1_900,
      cost: 0.01,
      // One answer has no known cost.
      estimated: true,
    });
    expect(chatUsage([], null)).toMatchObject({ messages: 0, replyMs: null, cost: null });
    expect(summarizedCount(conversation, { throughMessageId: "gone" })).toBe(0);
  });

  test("the header's line has what is known, and none before the first answer", () => {
    const usage = chatUsage(conversation, null);
    const meter = { used: 41_000, window: 200_000, percent: 21 };
    expect(usageText(meter, usage)).toBe("Context 41K of 200K · 1.9 s Avg Reply");
    expect(usageText(null, usage)).toBe("1.9 s Avg Reply");
    expect(usageText(null, chatUsage([], null))).toBeNull();
  });
});

describe("what an answer used", () => {
  const call = (callId: string, toolName: string, serverId: string | null = null): ToolCall => ({
    type: "toolCall",
    callId,
    serverId,
    toolName,
    arguments: {},
    complete: true,
    approval: "auto",
    denyReason: null,
  });
  const result = (callId: string, value: unknown): [string, ToolResult] => [
    callId,
    {
      type: "toolResult",
      callId,
      status: "ok",
      content: [{ type: "text", text: typeof value === "string" ? value : JSON.stringify(value) }],
      truncated: false,
    } as ToolResult,
  ];

  test("files and chats from the built-in tools, memories from the details, each once", () => {
    const answer = message("a", "assistant", {
      parts: [
        call("1", "search_files"),
        call("2", "search_chats"),
        call("3", "ask_specialist"),
        call("4", "search_files", "server"),
        call("5", "search_files"),
      ],
      details: served({ memories: ["m1", "m1"] }),
    });
    const results = new Map([
      result("1", { passages: [{ file: "a.pdf" }, { file: "a.pdf" }] }),
      result("2", { messages: [{ chat: "", chat_id: "c1" }] }),
      result("3", { specialist: "Fitness", chat_id: "c2" }),
      result("4", { passages: [{ file: "other.pdf" }] }),
      result("5", '{"passages": [{"fi'),
    ]);
    expect(usedIn([answer], results)).toEqual({
      memories: ["m1"],
      files: ["a.pdf"],
      chats: [
        { id: "c1", title: "New Thread" },
        { id: "c2", title: "Fitness" },
      ],
    });
    const source = {
      reference: "1a2b3c4d:1",
      fileId: CHAT,
      part: 1,
      page: 1,
      heading: null,
      scanned: false,
    };
    const details = answer.details && {
      ...answer.details,
      sources: [{ ...source, name: "a.pdf" }],
    };
    expect(usedIn([{ ...answer, details }], results).files).toEqual([]);
    expect(usedNothing(usedIn([message("b", "assistant")], results))).toBe(true);
  });
});

describe("the conversation", () => {
  test("the summary stands in for the messages it covers", () => {
    const html = render({ summary });
    expect(html).toContain("They planned a trip.");
    expect(html).toContain("Summary of 2 Earlier Messages");
    expect(html).toContain("Show Original Messages");
    expect(html).not.toContain("Text of q1");
    expect(html).toContain("Text of q2");
  });

  test("a search result inside a summary opens the original messages", () => {
    expect(render({ summary, target: "message-a1" })).toContain("Text of q1");
  });

  test("answers that end a turn have a menu", () => {
    expect(render({ menu: { fork: () => undefined } })).toContain("More Actions");
    expect(render({})).not.toContain("More Actions");
  });

  const actions = {
    edit: async () => true,
    regenerate: () => undefined,
    retry: () => undefined,
    continue: () => undefined,
    decide: async () => true,
  };
  const count = (html: string, label: string) => html.split(`aria-label="${label}"`).length - 1;

  test("only the last question of a main thread can be sent again", () => {
    const thread = render({ actions });
    expect(count(thread, "Edit")).toBe(2);
    expect(count(thread, "Regenerate")).toBe(2);
    const main = render({ actions, main: true });
    expect(count(main, "Edit")).toBe(1);
    expect(count(main, "Regenerate")).toBe(1);
  });

  test("a thread shows between the messages it began between", () => {
    const at = (minute: number) => `2026-11-26T10:0${minute}:00Z`;
    const thread = (key: string, minute: number) => ({ key, at: at(minute), node: key });
    const shown = [{ createdAt: at(1) }, { createdAt: at(3) }, { createdAt: at(5) }, {}];
    const all = [thread("old", 0), thread("a", 2), thread("b", 4), thread("c", 6)];
    const keys = (index: number, hidden = 0) =>
      began(shown, index, hidden, all).map((item) => item.key);
    expect([0, 1, 2, 3].map((index) => keys(index))).toEqual([["a"], ["b"], ["c"], []]);
    // What a summary stands in for takes its threads along.
    expect(keys(0, 1)).toEqual([]);
    expect(keys(1, 1)).toEqual(["b"]);
  });
});
