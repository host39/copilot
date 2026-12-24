// Search: the query rules, the marked words of a snippet, links to a match, the request, and the
// command palette.

import type { SearchHitResponse, UserResponse } from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import { search } from "@web/api/routes/search";
import { clearToken, setToken } from "@web/auth/token";
import {
  highlight,
  hitLink,
  messageAnchor,
  queryProblem,
  terms,
} from "@web/routes/search/highlight";
import SearchPage, { ACTIONS, matchActions, moveActive } from "@web/routes/search/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const CHAT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708192";
const MESSAGE = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708193";
const AT = "2026-11-26T10:00:00Z";

afterEach(() => {
  clearToken();
  resetTransport();
});

describe("search rules", () => {
  test("needs text, at most 200 characters", () => {
    expect(queryProblem("  ")).toBe("Enter text to search for.");
    expect(queryProblem("x".repeat(200))).toBeNull();
    expect(queryProblem("🦀".repeat(200))).toBeNull();
    expect(queryProblem("x".repeat(201))).toBe("Search text must be at most 200 characters.");
  });

  test("splits a query into distinct lowercase words, longest first", () => {
    expect(terms("Rust, rust book; C++ Übersicht")).toEqual(["übersicht", "rust", "book", "c"]);
    expect(terms("!!!")).toEqual([]);
  });

  test("marks the start of words, ignoring case, never inside a word", () => {
    expect(highlight("Rusty trust in RUST", ["rust"])).toEqual([
      { text: "Rust", match: true },
      { text: "y trust in ", match: false },
      { text: "RUST", match: true },
    ]);
    expect(highlight("a.b (c)", ["c"])).toEqual([
      { text: "a.b (", match: false },
      { text: "c", match: true },
      { text: ")", match: false },
    ]);
    expect(highlight("plain", [])).toEqual([{ text: "plain", match: false }]);
    expect(highlight("", ["x"])).toEqual([]);
  });

  test("a message match links to that message in its chat", () => {
    const hit: SearchHitResponse = {
      chatId: CHAT,
      chatTitle: "Plans",
      messageId: MESSAGE,
      snippet: "the plan",
    };
    expect(hitLink(hit)).toBe(`/chats/${CHAT}#${messageAnchor(MESSAGE)}`);
    expect(hitLink({ ...hit, messageId: null })).toBe(`/chats/${CHAT}`);
    expect(messageAnchor(MESSAGE)).toBe(`message-${MESSAGE}`);
  });

  test("sends the text and the limit", async () => {
    const urls: string[] = [];
    setTransport({
      server: () => "",
      token: () => "token",
      fetch: async (input) => {
        urls.push(input);
        return new Response(JSON.stringify({ items: [], total: 0 }), {
          headers: { "Content-Type": "application/json" },
        });
      },
    });
    expect(await search("rust book", 50)).toEqual([]);
    expect(urls).toEqual(["/api/search?q=rust+book&limit=50"]);
  });
});

describe("the search screen", () => {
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

  function render(url: string, data: [readonly unknown[], unknown][] = []) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    for (const [key, value] of data) client.setQueryData(key, value);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[url]}>
          <SearchPage />
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  test("lists title and message matches with the words marked, the first one chosen", () => {
    const html = render("/search?q=rust", [
      [
        keys.search("rust"),
        [
          { chatId: CHAT, chatTitle: "Rust notes", messageId: null, snippet: "Rust notes" },
          {
            chatId: CHAT,
            chatTitle: "Rust notes",
            messageId: MESSAGE,
            snippet: "Ownership in Rust <b>is</b> strict",
          },
        ],
      ],
    ]);
    expect(html).toContain('value="rust"');
    expect(html).toContain("<mark");
    expect(html).toContain("Matched the title");
    expect(html).toContain("&lt;b&gt;is&lt;/b&gt;");
    // A combobox over a listbox: the field names the chosen option, the first one at first.
    expect(html).toMatch(/role="combobox"[^>]*aria-activedescendant="[^"]+-0"/);
    expect(html).toMatch(/role="option" aria-selected="true"/);
    expect(html.match(/role="option"/g)?.length).toBe(2);
    // No action is named "rust".
    expect(html).not.toContain(">Actions<");
  });

  test("says when nothing matches; before typing it offers recent chats and every action", () => {
    expect(render("/search?q=zebra", [[keys.search("zebra"), []]])).toContain(
      "No threads match “zebra”."
    );
    const recent = {
      pages: [
        {
          items: [
            {
              id: CHAT,
              personaId: CHAT,
              modelId: null,
              scheduleId: null,
              title: "Trip plans",
              pinned: false,
              unread: false,
              awaitingApproval: false,
              closedAt: null,
              notes: 0,
              createdAt: AT,
              updatedAt: AT,
            },
          ],
          next: null,
        },
      ],
      pageParams: [null],
    };
    const html = render("/search", [[keys.chatList({ scheduled: false, closed: false }), recent]]);
    expect(html).toContain("Recent Threads");
    expect(html).toContain("Trip plans");
    expect(html).toContain("Actions");
    for (const action of ACTIONS) expect(html).toContain(action.label);
    // Shortcut hints sit beside the actions that have one.
    expect(html).toContain("Ctrl+Shift+O");
  });

  test("actions match every typed word; the arrows move through the options and wrap", () => {
    expect(matchActions("").length).toBe(ACTIONS.length);
    expect(matchActions("new").map((action) => action.id)).toEqual(["new-thread", "new-assistant"]);
    expect(matchActions("NEW assi").map((action) => action.id)).toEqual(["new-assistant"]);
    expect(matchActions("zebra")).toEqual([]);
    expect(moveActive("ArrowDown", 0, 3)).toBe(1);
    expect(moveActive("ArrowDown", 2, 3)).toBe(0);
    expect(moveActive("ArrowUp", 0, 3)).toBe(2);
    expect(moveActive("Home", 2, 3)).toBe(0);
    expect(moveActive("End", 0, 3)).toBe(2);
    expect(moveActive("ArrowDown", 0, 0)).toBeNull();
    expect(moveActive("a", 0, 3)).toBeNull();
  });

  test("refuses text that is too long before sending", () => {
    expect(render(`/search?q=${"x".repeat(201)}`)).toContain(
      "Search text must be at most 200 characters."
    );
  });
});
