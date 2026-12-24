// The sidebar and chat lists: what its lists hold, the counts, pages of chats, the rows'
// dots, the drawer shell, and the chat list helper.

import type { ChatSummaryResponse, PersonaResponse, UserResponse } from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { fetchChats } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { clearToken, setToken } from "@web/auth/token";
import { ChatDots, chatTitle } from "@web/components/Chats/ChatRow";
import { flatten } from "@web/components/Chats/pages";
import { AppShell } from "@web/components/Layout/AppShell";
import { MenuButton, type Shell, ShellContext } from "@web/components/Layout/Shell";
import { countBadge, marks } from "@web/components/Sidebar/groups";
import { initials, Sidebar } from "@web/components/Sidebar/Sidebar";
import path, { link } from "@web/routes/path";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const PERSONA = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";

let counter = 0;

function chat(title: string, updatedAt: string, extra: Partial<ChatSummaryResponse> = {}) {
  counter += 1;
  return {
    id: `0196f6a4-7c1e-7d2a-9b3c-${counter.toString().padStart(12, "0")}`,
    personaId: PERSONA,
    modelId: null,
    scheduleId: null,
    callerChatId: null,
    title,
    pinned: false,
    unread: false,
    awaitingApproval: false,
    closedAt: null,
    notes: 0,
    createdAt: updatedAt,
    updatedAt,
    ...extra,
  } satisfies ChatSummaryResponse;
}

afterEach(() => {
  clearToken();
  resetTransport();
});

describe("the sidebar's counts", () => {
  test("a badge counts what an entry asks for, up to 99+", () => {
    const unread = (item: ChatSummaryResponse) => item.unread;
    expect(countBadge([], unread)).toBeNull();
    expect(countBadge([chat("Seen", AT)], unread)).toBeNull();
    expect(countBadge([chat("A", AT, { unread: true }), chat("B", AT)], unread)).toBe("1");
    const many = Array.from({ length: 100 }, () => chat("Run", AT, { unread: true }));
    expect(countBadge(many, unread)).toBe("99+");
  });

  test("an assistant is marked by its own threads", () => {
    const threads = [chat("A", AT, { unread: true }), chat("B", AT, { personaId: "other" })];
    expect(marks(threads, PERSONA)).toEqual({ unread: true, awaitingApproval: false });
    expect(marks(threads, "other")).toEqual({ unread: false, awaitingApproval: false });
  });
});

describe("chat lists", () => {
  test("pages flatten without repeating a chat that moved up between them", () => {
    const first = chat("First", AT);
    const second = chat("Second", AT);
    expect(
      flatten([
        { items: [first, second], next: "c1" },
        { items: [second, chat("Third", AT)], next: null },
      ]).map((item) => item.title)
    ).toEqual(["First", "Second", "Third"]);
    expect(flatten(undefined)).toEqual([]);
  });

  test("an untitled thread reads New Thread", () => {
    expect(chatTitle({ title: "  " })).toBe("New Thread");
    expect(chatTitle({ title: "Plans" })).toBe("Plans");
  });

  test("approval outranks unread, and each dot has a name", () => {
    const approval = renderToString(<ChatDots chat={{ unread: true, awaitingApproval: true }} />);
    expect(approval).toContain("Needs Approval");
    expect(approval).not.toContain("Unread");
    expect(renderToString(<ChatDots chat={{ unread: true, awaitingApproval: false }} />)).toContain(
      "Unread"
    );
    expect(renderToString(<ChatDots chat={{ unread: false, awaitingApproval: false }} />)).toBe("");
  });

  test("fetches a page with its filters and cursor", async () => {
    const urls: string[] = [];
    setTransport({
      server: () => "",
      token: () => "token",
      fetch: async (input) => {
        urls.push(input);
        return new Response(JSON.stringify({ items: [], next: null }), {
          headers: { "Content-Type": "application/json" },
        });
      },
    });
    expect(await fetchChats({ scheduled: false, pinned: false, cursor: "abc", limit: 25 })).toEqual(
      { items: [], next: null }
    );
    expect(urls).toEqual(["/api/chats?scheduled=false&pinned=false&cursor=abc&limit=25"]);
  });
});

const user: UserResponse = {
  id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
  username: "ada",
  displayName: "Ada",
  role: "user",
  disabled: false,
  pending: false,
  createdAt: AT,
  updatedAt: AT,
};

const persona = (name: string, extra: Partial<PersonaResponse> = {}): PersonaResponse => ({
  id: PERSONA,
  name,
  icon: "",
  instructions: "",
  defaultModelId: null,
  reasoning: null,
  builtinTools: [],
  toolServerIds: [],
  pinned: false,
  kind: "assistant",
  privileged: false,
  parentId: null,
  purpose: "",
  createdAt: AT,
  updatedAt: AT,
  ...extra,
});

describe("the sidebar", () => {
  function render(
    data: [readonly unknown[], unknown][],
    element = <Sidebar pathname={link.persona(PERSONA)} />
  ) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    for (const [key, value] of data) client.setQueryData(key, value);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/"]}>{element}</MemoryRouter>
      </QueryClientProvider>
    );
  }

  const pages = (items: ChatSummaryResponse[], next: string | null = null) => ({
    pages: [{ items, next }],
    pageParams: [null],
  });

  test("shows assistants, shared agents, their dots, and the unread runs", () => {
    const today = new Date().toISOString();
    const html = render([
      [
        keys.personaList,
        [
          persona("Research", { icon: "📌" }),
          persona("Runner", { id: `${PERSONA.slice(0, -1)}1`, kind: "agent" }),
          persona("Private", { id: `${PERSONA.slice(0, -1)}2`, kind: "agent", parentId: PERSONA }),
        ],
      ],
      [
        keys.capabilities,
        {
          features: {
            memory: false,
            retrieval: false,
            rag: false,
            specialists: true,
            plugins: false,
          },
        },
      ],
      [
        keys.chatList({ delegated: false, closed: false }),
        pages([
          chat("Fresh", today, { unread: true }),
          chat("Waiting", today, {
            personaId: `${PERSONA.slice(0, -1)}1`,
            awaitingApproval: true,
          }),
        ]),
      ],
      [
        keys.runs,
        { items: [chat("Run", today, { unread: true }), chat("Seen", today)], next: null },
      ],
    ]);
    expect(html).toContain("📌");
    expect(html).toContain("Research");
    expect(html).toContain(`aria-label="New Thread with Research"`);
    expect(html).toContain(`href="${link.newThread(PERSONA)}"`);
    expect(html).toContain("Runner");
    // An assistant's own agents show on its page only.
    expect(html).not.toContain("Private");
    expect(html).toMatch(/aria-expanded="true".{0,700}<\/svg>Assistants/);
    // Whom the page is about is marked; threads are lists of their own.
    expect(html).toMatch(/aria-current="page" class="nav-item/);
    expect(html).not.toContain("Fresh");
    expect(html).toContain("Needs Approval");
    expect(html).toContain("Unread");
    expect(html).toMatch(/>1<span class="sr-only"> unread<\/span>/);
    expect(html).toContain(">A</span>");
    expect(html).toContain('truncate text-sm font-medium">Ada</span>');
    expect(html).toContain('aria-label="Account" aria-haspopup="menu"');
    // Settings and Sign out live in the account menu, not in the list.
    expect(html).not.toContain("Sign Out");
    // The `+` of a heading and of each row share the rows' action column.
    expect(html).toMatch(
      /absolute top-1\/2 right-1 -translate-y-1\/2"><a[^>]*aria-label="New Assistant"/
    );
    expect(html).toMatch(
      /aria-label="New Thread with Research" title="New Thread with Research" class="row-action absolute top-1\/2 right-1/
    );
  });

  test("the avatar takes up to two initials", () => {
    expect(initials("Ada Lovelace")).toBe("AL");
    expect(initials("Ada King Lovelace")).toBe("AL");
    expect(initials("owner")).toBe("O");
    expect(initials("  ")).toBe("?");
  });

  test("the shell has a drawer and a menu button on phones", () => {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    const html = renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/"]}>
          <Routes>
            <Route
              path="*"
              element={
                <AppShell pages={<Route path={path.home} element={<p>Home</p>} />} dialogs={null} />
              }
            />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
    expect(html).toContain('<dialog id="drawer"');
    expect(html).toContain('aria-label="Open Menu"');
    // Wide windows show the sidebar unless this device folded it away.
    expect(html).toMatch(/<aside id="sidebar" class="[^"]*lg:block/);
    expect(html).toContain("Home");
  });

  test("a page's own menu button needs the shell", () => {
    expect(renderToString(<MenuButton />)).toBe("");
  });

  test("wide windows fold the sidebar with its toggle and bring it back from the top bar", () => {
    const shell = (collapsed: boolean): Shell => ({
      openMenu: () => undefined,
      setOwnHeader: () => undefined,
      collapsed,
      toggleSidebar: () => undefined,
      openShortcuts: () => undefined,
      personaId: null,
    });
    // The sidebar's own toggle folds it (wide windows only; phones keep the drawer).
    const open = render(
      [],
      <ShellContext value={shell(false)}>
        <Sidebar pathname={link.persona(PERSONA)} />
      </ShellContext>
    );
    expect(open).toMatch(/aria-label="Close Sidebar"[^>]*aria-controls="sidebar"/);
    expect(open).toMatch(/aria-expanded="true" class="icon-button hidden lg:flex"/);
    // While it is open the top bar has only the phones' drawer button.
    const bar = renderToString(
      <ShellContext value={shell(false)}>
        <MenuButton />
      </ShellContext>
    );
    expect(bar).toContain('aria-label="Open Menu"');
    expect(bar).not.toContain("Open Sidebar");
    // Folded, the top bar brings it back on wide windows.
    const folded = renderToString(
      <ShellContext value={shell(true)}>
        <MenuButton />
      </ShellContext>
    );
    expect(folded).toMatch(
      /aria-label="Open Sidebar" title="Open Sidebar \(Ctrl\+B\)" aria-controls="sidebar" aria-expanded="false" class="icon-button hidden lg:flex"/
    );
  });
});
