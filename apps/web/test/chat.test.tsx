// The walking skeleton's chat: the streamed reply, the chat API helpers, and the two screens.

import type {
  ChatResponse,
  ChatStreamEvent,
  MessageResponse,
  ModelResponse,
  PersonaResponse,
  UserResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { createChat, fetchMessages, sendMessage } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { clearToken, setToken } from "@web/auth/token";
import { MessageList, messageText } from "@web/components/Chat/MessageList";
import { greeting } from "@web/routes/assistant/greeting";
import NewThreadPage from "@web/routes/assistant/new";
import AssistantPage from "@web/routes/assistant/page";
import { mainChange, mainView } from "@web/routes/chat/main";
import ChatPage from "@web/routes/chat/page";
import { apply, emptyRun, view } from "@web/routes/chat/stream";
import path, { link } from "@web/routes/path";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const CHAT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708192";
const REPLY = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708193";
const MODEL = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708101";
const AT = "2026-11-26T10:00:00Z";

type Call = { url: string; method: string; headers: Headers; body: BodyInit | null | undefined };
let calls: Call[] = [];

function serve(answer: (call: Call) => Response): void {
  setToken("token");
  setTransport({
    server: () => "",
    fetch: async (input, init) => {
      const call = {
        url: input,
        method: init?.method ?? "GET",
        headers: new Headers(init?.headers),
        body: init?.body,
      };
      calls.push(call);
      return answer(call);
    },
  });
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function events(values: ChatStreamEvent[]): Response {
  const body = values.map((value) => `data: ${JSON.stringify(value)}\n\n`).join("");
  return new Response(body, { headers: { "Content-Type": "text/event-stream" } });
}

/** A turn that answers "Hello!" in two deltas. */
const turn: ChatStreamEvent[] = [
  { type: "message.started", seq: 1, messageId: REPLY, role: "assistant", windowStartId: null },
  { type: "part.started", seq: 2, messageId: REPLY, index: 0, kind: "text" },
  { type: "text.delta", seq: 3, messageId: REPLY, index: 0, text: "Hel" },
  { type: "text.delta", seq: 4, messageId: REPLY, index: 0, text: "lo!" },
  {
    type: "message.finished",
    seq: 5,
    messageId: REPLY,
    status: "complete",
    finishReason: "stop",
    refusal: null,
    usage: null,
    details: null,
  },
  { type: "done", seq: 6 },
];

function message(
  id: string,
  role: MessageResponse["role"],
  text: string,
  extra: Partial<MessageResponse> = {}
): MessageResponse {
  return {
    id,
    chatId: CHAT,
    role,
    status: "complete",
    finishReason: role === "assistant" ? "stop" : null,
    modelId: null,
    parts: [{ type: "text", text }],
    usage: null,
    details: null,
    error: null,
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  };
}

function model(id: string, displayName: string): ModelResponse {
  const capabilities = {
    vision: false,
    pdf: false,
    tools: true,
    audioIn: false,
    audioOut: false,
    imageOut: false,
    imageOnly: false,
    reasoning: false,
    reasoningLevels: [],
    defaultReasoning: null,
  };
  return {
    id,
    providerId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100",
    providerName: "Mock",
    kind: "openai",
    preset: "custom",
    remoteId: displayName.toLowerCase(),
    displayName,
    contextWindow: null,
    maxOutputTokens: null,
    capabilities,
    reasoningOffWithTools: false,
    isDefault: false,
  };
}

const admin: UserResponse = {
  id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
  username: "ada",
  displayName: "Ada",
  role: "administrator",
  disabled: false,
  pending: false,
  createdAt: AT,
  updatedAt: AT,
};

/** Renders one screen at `url` with query data already loaded. */
function render(url: string, data: [readonly unknown[], unknown][]): string {
  const client = new QueryClient();
  setToken("token");
  client.setQueryData(["auth", "me", "token"], admin);
  for (const [key, value] of data) client.setQueryData(key, value);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path={path.persona} element={<AssistantPage />} />
          <Route path={path.newThread} element={<NewThreadPage />} />
          <Route path={path.chat} element={<ChatPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

afterEach(() => {
  calls = [];
  clearToken();
  resetTransport();
});

describe("the chat API", () => {
  test("lists the picker's models", async () => {
    serve(() => json({ items: [model(MODEL, "GPT")], total: 1 }));
    const models = await fetchModels();
    expect(models.map((item) => item.displayName)).toEqual(["GPT"]);
    expect(calls[0]?.url).toBe("/api/models");
  });

  test("creates a chat with its model", async () => {
    serve(() =>
      json(
        {
          data: {
            id: CHAT,
            personaId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200",
            modelId: MODEL,
            scheduleId: null,
            forkedFromId: null,
            callerChatId: null,
            title: "",
            instructions: "",
            reasoning: null,
            builtinTools: null,
            toolOverrides: [],
            approvedTools: [],
            tags: null,
            pinned: false,
            voiceReplies: false,
            lastReadAt: AT,
            closedAt: null,
            createdAt: AT,
            updatedAt: AT,
          },
        },
        201
      )
    );
    const chat = await createChat({ modelId: MODEL });
    expect(chat.id).toBe(CHAT);
    expect(calls[0]?.method).toBe("POST");
    expect(calls[0]?.body).toBe(JSON.stringify({ modelId: MODEL }));
  });

  test("streams a turn's events in order", async () => {
    serve(() => events(turn));
    const seen: ChatStreamEvent[] = [];
    await sendMessage(CHAT, { text: "Say hello", fileIds: [] }, (event) => seen.push(event));
    expect(seen.map((event) => event.seq)).toEqual([1, 2, 3, 4, 5, 6]);
    expect(calls[0]?.url).toBe(`/api/chats/${CHAT}/messages`);
    expect(calls[0]?.headers.get("Accept")).toBe("text/event-stream");
    expect(calls[0]?.body).toBe('{"text":"Say hello","fileIds":[]}');
  });

  test("reads the saved messages", async () => {
    serve(() =>
      json({
        items: [message("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708111", "user", "Hi")],
        earlier: true,
      })
    );
    const saved = await fetchMessages(CHAT, { before: LUNA });
    expect(calls[0]?.url).toBe(`/api/chats/${CHAT}/messages?before=${LUNA}`);
    expect(saved.items[0]?.parts).toEqual([{ type: "text", text: "Hi" }]);
    expect(saved.earlier).toBe(true);
  });
});

const LUNA = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708901";
const OTHER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708102";
const persona = (id: string, name: string, extra: Partial<PersonaResponse> = {}) => ({
  id,
  name,
  icon: "",
  instructions: "",
  defaultModelId: null,
  reasoning: null,
  builtinTools: [],
  toolServerIds: [],
  pinned: false,
  kind: "assistant",
  privileged: true,
  parentId: null,
  purpose: "",
  createdAt: AT,
  updatedAt: AT,
  ...extra,
});

/** The main thread of an assistant: it has the assistant's id. */
const mainThread = (id: string, title: string): ChatResponse => ({
  id,
  personaId: id,
  modelId: null,
  scheduleId: null,
  forkedFromId: null,
  callerChatId: null,
  title,
  instructions: "",
  reasoning: null,
  builtinTools: null,
  toolOverrides: [],
  approvedTools: [],
  tags: null,
  pinned: false,
  voiceReplies: false,
  lastReadAt: null,
  closedAt: null,
  createdAt: AT,
  updatedAt: AT,
});

describe("the chat screens", () => {
  test("model output is shown as text, never as HTML", () => {
    const live = view(
      [
        turn[0],
        { type: "text.delta", seq: 2, messageId: REPLY, index: 0, text: "<b>live</b>" },
      ].reduce<ReturnType<typeof apply>>(
        (run, event) => apply(run, event as ChatStreamEvent),
        emptyRun
      )
    );
    const html = renderToString(
      <MessageList
        messages={[
          message(
            "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708112",
            "assistant",
            "<img src=x onerror=alert(1)>"
          ),
          ...live,
        ]}
        writing={new Set([REPLY])}
      />
    );
    expect(html.replaceAll("<!-- -->", "")).toContain("&lt;b&gt;live&lt;/b&gt;");
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<b>");
    expect(html).toContain("&lt;img");
  });

  test("a message's text joins its text parts", () => {
    expect(
      messageText([
        { type: "text", text: "One" },
        { type: "reasoning", text: "hidden" },
        { type: "text", text: "Two" },
      ])
    ).toBe("One\n\nTwo");
  });

  const open = (data: [readonly unknown[], unknown][] = []) =>
    render(link.persona(LUNA), [
      [keys.models, [model(MODEL, "GPT"), model(OTHER, "Other")]],
      [keys.persona(LUNA), persona(LUNA, "Luna")],
      [keys.chat(LUNA), mainThread(LUNA, "Luna")],
      [keys.chatMessages(LUNA), { items: [], earlier: false }],
      ...data,
    ]);

  test("an assistant opens on its main thread, with the first enabled model", () => {
    const html = open();
    expect(html).toContain("<title>Copilot | Luna</title>");
    expect(html).toMatch(/<h1[^>]*>Good (Morning|Afternoon|Evening)/);
    expect(html).toContain('placeholder="Message Luna"');
    expect(html).toContain("Threads");
    // Nothing to go back to, and its settings are the assistant's.
    expect(html).not.toContain("Talking about");
    expect(html).not.toContain("Request settings");
    // The model picker sits in the composer's bottom row, before Send.
    const box = html.slice(html.indexOf('class="composer-box"'));
    expect(box).toContain("Model: </span>");
    expect(box).toContain(">GPT</span>");
    expect(box.indexOf(">GPT</span>")).toBeLessThan(box.indexOf('aria-label="Send"'));
  });

  test("a thread the assistant started can be undone until it is used, and a card opens one", () => {
    const thread = { id: CHAT, title: "Lisbon Trip", pinned: false, unread: false };
    const used = "2026-11-26T11:00:00Z";
    const turn = (toolName: string, answer: object) => {
      const callId = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708400";
      const content = [{ type: "text", text: JSON.stringify(answer) }];
      const base = { status: "complete", usage: null, details: null, createdAt: AT, updatedAt: AT };
      const call = { type: "toolCall", callId, serverId: null, toolName, arguments: {} };
      const result = { type: "toolResult", callId, status: "ok", content, truncated: false };
      return [
        { ...base, id: CHAT, role: "assistant", parts: [call] },
        { ...base, id: REPLY, role: "tool", parts: [result] },
      ];
    };
    const main = (items: object[], updatedAt: string, closed: object = {}) =>
      open([
        [keys.personaList, [{ ...persona(LUNA, "Luna"), privileged: true }]],
        [
          keys.chatList({ personaId: LUNA, main: false, scheduled: false, delegated: false }),
          {
            pages: [{ items: [{ ...thread, createdAt: AT, updatedAt, ...closed }], next: null }],
            pageParams: [null],
          },
        ],
        [keys.chatMessages(LUNA), { items, earlier: false }],
      ]);
    const started = turn("start_thread", { starts: "Lisbon Trip" });
    expect(main(started, AT)).toContain(">Undo</button>");
    expect(main(started, AT)).toContain(`href="/chats/${CHAT}"`);
    expect(main(started, used)).not.toContain(">Undo</button>");
    expect(main([], AT)).not.toContain(">Undo</button>");

    const done = main(started, AT, { closedAt: used, notes: 1 });
    expect(done).toContain("&quot;Lisbon Trip&quot; was closed.");
    expect(done).toContain("· 1 note");
    expect(done).toContain(">Restore</button>");

    const card = turn("show_thread", { thread: { id: OTHER, name: "Kitchen" } });
    expect(main(card, used)).toContain(`href="/chats/${OTHER}"`);
  });

  test("a new thread is with who the address names", () => {
    const html = render(link.newThread(LUNA), [
      [keys.models, [model(MODEL, "GPT")]],
      [keys.persona(LUNA), persona(LUNA, "Luna")],
    ]);
    expect(html).toContain('placeholder="Message Luna"');
    // Until it is known who answers, there is nowhere to write to.
    expect(render(link.newThread(LUNA), [])).not.toContain('class="composer-box"');
  });

  test("the greeting follows the time of day and names the user", () => {
    const at = (hour: number) => new Date(2026, 10, 30, hour, 30);
    expect(greeting(at(4), "Ada")).toBe("Good Evening, Ada");
    expect(greeting(at(5), "Ada")).toBe("Good Morning, Ada");
    expect(greeting(at(12), "Ada")).toBe("Good Afternoon, Ada");
    expect(greeting(at(18), "Ada")).toBe("Good Evening, Ada");
    expect(greeting(at(9), "  ")).toBe("Good Morning");
  });

  test("the main thread changes its assistant, and answers with what that has", () => {
    const thread = { id: LUNA, personaId: LUNA, modelId: null, reasoning: null } as ChatResponse;
    const models = [model(MODEL, "GPT"), { ...model(OTHER, "Other"), isDefault: true }];
    const set = { defaultModelId: MODEL, reasoning: "low" as const, toolServerIds: ["s1"] };
    expect(mainView(thread, set, models)).toMatchObject({ modelId: MODEL, reasoning: "low" });
    const none = { defaultModelId: null, reasoning: null };
    expect(mainView(thread, none, models).modelId).toBe(OTHER);
    expect(mainChange(set, { modelId: OTHER, reasoning: null })).toEqual({
      defaultModelId: OTHER,
      reasoning: null,
    });
    const toolOverrides = [
      { serverId: "s1", enabled: false },
      { serverId: "s2", enabled: true },
    ];
    expect(mainChange(set, { toolOverrides, builtinTools: null })).toEqual({
      toolServerIds: ["s2"],
    });
    expect(mainChange(set, { voiceReplies: true })).toEqual({});
  });

  test("without models it points administrators to the provider settings", () => {
    const html = open([[keys.models, []]]);
    expect(html).toContain("No models yet");
    expect(html).toContain(`href="${path.providers}"`);
  });

  test("a chat shows its title, saved messages, and errors", () => {
    const html = render(`/chats/${CHAT}`, [
      [
        ["chats", CHAT],
        {
          id: CHAT,
          personaId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200",
          modelId: MODEL,
          scheduleId: null,
          forkedFromId: null,
          callerChatId: null,
          title: "Say hello",
          instructions: "",
          reasoning: null,
          builtinTools: null,
          toolOverrides: [],
          approvedTools: [],
          tags: null,
          pinned: false,
          voiceReplies: false,
          lastReadAt: AT,
          closedAt: null,
          createdAt: AT,
          updatedAt: AT,
        },
      ],
      [
        ["chats", CHAT, "messages"],
        {
          earlier: false,
          items: [
            message("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708111", "user", "Say hello"),
            message("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708112", "assistant", "Hello!"),
            message("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708113", "assistant", "", {
              status: "error",
              parts: [],
              error: "The provider ended the answer with an error.",
            }),
          ],
        },
      ],
    ]);
    expect(html).toContain("Say hello");
    expect(html).toContain("Hello!");
    expect(html).toContain("The provider ended the answer with an error.");
  });
});
