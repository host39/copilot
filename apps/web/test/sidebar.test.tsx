// The sidebar and chat lists: what its lists hold, the counts, pages of chats, the rows'
// dots, the drawer shell, and the chat list helper.

import type {
  ChatSummaryResponse,
  ProjectResponse,
  SpecialistResponse,
  UserResponse,
} from "@copilot/contracts";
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
import { countBadge, projectLists } from "@web/components/Sidebar/groups";
import { initials, Sidebar } from "@web/components/Sidebar/Sidebar";
import { newChatLink, PROJECT_PARAM } from "@web/routes/home/draft";
import path from "@web/routes/path";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const PROJECT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";

let counter = 0;

function chat(title: string, updatedAt: string, extra: Partial<ChatSummaryResponse> = {}) {
  counter += 1;
  return {
    id: `0196f6a4-7c1e-7d2a-9b3c-${counter.toString().padStart(12, "0")}`,
    projectId: null,
    modelId: null,
    scheduleId: null,
    callerChatId: null,
    title,
    pinned: false,
    unread: false,
    awaitingApproval: false,
    createdAt: updatedAt,
    updatedAt,
    ...extra,
  } satisfies ChatSummaryResponse;
}

afterEach(() => {
  clearToken();
  resetTransport();
});

describe("the sidebar's lists", () => {
  const role = (id: string, tier: SpecialistResponse["tier"], parentId: string | null = null) => ({
    projectId: id,
    tier,
    parentId,
  });

  test("projects are the pinned ones and the latest, assistants and agents those with a role", () => {
    const all = ["a", "b", "c", "d", "e", "f"].map((id) => project(id, { id, pinned: id === "e" }));
    const roles = [role("b", "agent"), role("c", "expert", "b"), role("f", "assistant")];
    const { projects, assistants, agents, more } = projectLists(all, roles, 1);
    expect(projects.map((item) => item.id)).toEqual(["e", "a"]);
    // "c" is a private expert of "b": only that agent's page shows it.
    expect(agents.map((item) => item.id)).toEqual(["b"]);
    expect(assistants.map((item) => item.id)).toEqual(["f"]);
    expect(more).toBe(true);
    expect(projectLists(all, [], 5).more).toBe(false);
  });

  test("a badge counts what an entry asks for, up to 99+", () => {
    const unread = (item: ChatSummaryResponse) => item.unread;
    expect(countBadge([], unread)).toBeNull();
    expect(countBadge([chat("Seen", AT)], unread)).toBeNull();
    expect(countBadge([chat("A", AT, { unread: true }), chat("B", AT)], unread)).toBe("1");
    const many = Array.from({ length: 100 }, () => chat("Run", AT, { unread: true }));
    expect(countBadge(many, unread)).toBe("99+");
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

  test("an untitled chat reads New Chat", () => {
    expect(chatTitle({ title: "  " })).toBe("New Chat");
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

  test("a project's new chat link carries the project", () => {
    expect(newChatLink(PROJECT)).toBe(`/?${PROJECT_PARAM}=${PROJECT}`);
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

const project = (name: string, extra: Partial<ProjectResponse> = {}): ProjectResponse => ({
  id: PROJECT,
  name,
  icon: "",
  instructions: "",
  defaultModelId: null,
  reasoning: null,
  builtinTools: [],
  toolServerIds: [],
  pinned: false,
  createdAt: AT,
  updatedAt: AT,
  ...extra,
});

describe("the sidebar", () => {
  function render(data: [readonly unknown[], unknown][], element = <Sidebar />) {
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

  test("shows projects, pinned chats, recents, dots, and the unread runs", () => {
    const today = new Date().toISOString();
    const html = render([
      [
        keys.projectList({}),
        [
          project("Pinned work", { pinned: true, icon: "📌" }),
          ...["Research", "B", "C", "D", "E", "F"].map((name, index) =>
            project(name, { id: `0196f6a4-7c1e-7d2a-9b3c-4d5e6f70820${index + 1}` })
          ),
        ],
      ],
      [keys.chatList({ pinned: true }), pages([chat("Favorite", today, { pinned: true })])],
      [
        keys.chatList({ scheduled: false, pinned: false }),
        pages(
          [
            chat("Fresh", today, { unread: true }),
            chat("Waiting", today, { awaitingApproval: true }),
            chat("", "2025-01-02T10:00:00Z"),
          ],
          "next-page"
        ),
      ],
      [
        keys.runs,
        { items: [chat("Run", today, { unread: true }), chat("Seen", today)], next: null },
      ],
    ]);
    expect(html).toContain("📌");
    expect(html).toContain("Pinned work");
    expect(html).toContain("Research");
    expect(html).toContain(`aria-label="New Chat in Research"`);
    expect(html).toContain(`href="/?project=${PROJECT}"`);
    // Past the recent projects, All Projects opens the full list.
    expect(html).toContain(`href="${path.projects}"`);
    expect(html).toMatch(/aria-expanded="true".{0,700}<\/svg>Projects/);
    expect(html).toMatch(/aria-expanded="true".{0,700}<\/svg>Recents/);
    expect(html).toContain("Favorite");
    expect(html).toContain("Fresh");
    expect(html).toContain("Needs Approval");
    expect(html).toContain("Unread");
    expect(html).toContain("New Chat</span>");
    expect(html).toContain("Show More");
    expect(html).toMatch(/>1<span class="sr-only"> unread<\/span>/);
    // Every chat row has its `...` menu; the account row holds Settings and Sign out.
    expect(html).toContain("Actions for Fresh");
    expect(html).toContain("Actions for Favorite");
    // A row's menu is not centered with a transform: that makes a stacking context, and the
    // rows below would paint over the open list (hiding Pin under the next chat).
    expect(html).toMatch(/class="absolute inset-y-0 right-1 my-auto[^"]*"><div class="relative/);
    expect(html).not.toMatch(/-translate-y-1\/2[^>]*><div class="relative/);
    expect(html).toContain(">A</span>");
    expect(html).toContain('truncate text-sm font-medium">Ada</span>');
    expect(html).toContain('aria-label="Account" aria-haspopup="menu"');
    // Settings and Sign out live in the account menu, not in the list.
    expect(html).not.toContain("Sign Out");
    // The `+` of the Projects heading and of each project share the rows' action column.
    expect(html).toMatch(
      /absolute top-1\/2 right-1 -translate-y-1\/2"><a[^>]*aria-label="New Project"/
    );
    expect(html).toMatch(
      /aria-label="New Chat in Research" title="New Chat in Research" class="row-action absolute top-1\/2 right-1/
    );
  });

  test("the avatar takes up to two initials", () => {
    expect(initials("Ada Lovelace")).toBe("AL");
    expect(initials("Ada King Lovelace")).toBe("AL");
    expect(initials("owner")).toBe("O");
    expect(initials("  ")).toBe("?");
  });

  test("without chats it says so and hides the pinned section", () => {
    const html = render([
      [keys.chatList({ pinned: true }), pages([])],
      [keys.chatList({ scheduled: false, pinned: false }), pages([])],
    ]);
    expect(html).toContain("No chats yet.");
    expect(html).not.toContain(">Pinned</h2>");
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
    });
    // The sidebar's own toggle folds it (wide windows only; phones keep the drawer).
    const open = render(
      [],
      <ShellContext value={shell(false)}>
        <Sidebar />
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
