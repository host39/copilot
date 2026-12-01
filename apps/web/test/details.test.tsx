// Answer details and LiteLLM tags: the formats (durations, costs, token counts), the stats line,
// which rows the details show, the tag rule mirror and the three-way choice, where a pop-over
// goes, and how the info button, the details, the request settings, and the tag field render.

import type { AnswerDetails, Usage } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { AnswerInfo } from "@web/components/Chat/AnswerInfo";
import DetailsPanel from "@web/components/Chat/DetailsPanel";
import { cost, duration, segments, stats, tokens } from "@web/components/Chat/details";
import { MessageList } from "@web/components/Chat/MessageList";
import RequestPanel from "@web/components/Chat/RequestPanel";
import { RequestSettings, settingsLabel } from "@web/components/Chat/RequestSettings";
import { COST_HINT, detailsView, isEmpty, NO_DETAILS } from "@web/components/Chat/trace";
import { position } from "@web/components/Popover/anchored";
import { TagEditor } from "@web/components/Tags/TagEditor";
import {
  addTags,
  checkTags,
  TAG_MAX_CHARS,
  TAGS_MAX,
  tagMode,
  tagProblem,
  tagsLine,
  tagsValue,
} from "@web/components/Tags/tags";
import type { ViewMessage } from "@web/routes/chat/stream";
import type { ReactNode } from "react";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const ANSWER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708111";
const USER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708110";

const usage: Usage = {
  inputTokens: 1_198,
  outputTokens: 872,
  reasoningTokens: null,
  cacheReadTokens: 1_148,
  cacheWriteTokens: null,
};

const details: AnswerDetails = {
  requestedModel: "gpt-requested",
  servedModel: "upstream/gpt-requested",
  apiBase: "http://127.0.0.1:4010",
  tags: ["restricted", "team:a"],
  firstTokenMs: 1_234,
  totalMs: 11_100,
  cost: 0.0012,
  litellm: {
    callId: "litellm-req_1",
    modelId: "deployment-1",
    modelApiBase: "https://upstream.example",
    modelGroup: "gpt-requested",
    attemptedFallbacks: 1,
    attemptedRetries: 0,
    fallbackReason: null,
    overheadMs: 1.5,
    durationMs: 830.25,
  },
};

/** A plain server's details: no LiteLLM headers, no cost. */
const plain: AnswerDetails = {
  requestedModel: "gpt-5",
  servedModel: "gpt-5",
  apiBase: "https://api.openai.com",
  tags: null,
  firstTokenMs: 420,
  totalMs: 2_000,
  cost: null,
  litellm: null,
};

function render(node: ReactNode): string {
  return renderToString(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>{node}</MemoryRouter>
    </QueryClientProvider>
  );
}

const labels = (rows: { label: string }[]) => rows.map((row) => row.label);

describe("formats", () => {
  test("durations read short: ms, seconds with two decimals, then minutes", () => {
    expect(duration(0)).toBe("0ms");
    expect(duration(1.5)).toBe("1.5ms");
    expect(duration(3)).toBe("3ms");
    expect(duration(830.25)).toBe("830ms");
    expect(duration(999.6)).toBe("1.00s");
    expect(duration(1_234)).toBe("1.23s");
    expect(duration(11_100)).toBe("11.10s");
    expect(duration(59_990)).toBe("59.99s");
    expect(duration(59_999)).toBe("1m 00s");
    expect(duration(125_300)).toBe("2m 05s");
    expect(duration(-5)).toBe("0ms");
  });

  test("costs keep two significant digits below a dollar, and cents above", () => {
    expect(cost(0.0012)).toBe("$0.0012");
    expect(cost(0.00042)).toBe("$0.00042");
    expect(cost(0.0001)).toBe("$0.0001");
    expect(cost(0.000001234)).toBe("$0.0000012");
    expect(cost(0.01234)).toBe("$0.0123");
    expect(cost(0.1234)).toBe("$0.1234");
    expect(cost(0.5)).toBe("$0.50");
    expect(cost(0.012)).toBe("$0.012");
    expect(cost(0)).toBe("$0.00");
    expect(cost(1.5)).toBe("$1.50");
    expect(cost(1_234.567)).toBe("$1,234.57");
    expect(cost(1e-12)).toBe("<$0.0000000001");
  });

  test("token counts get thousands separators", () => {
    expect(tokens(0)).toBe("0");
    expect(tokens(872)).toBe("872");
    expect(tokens(1_198)).toBe("1,198");
    expect(tokens(1_234_567)).toBe("1,234,567");
  });
});

describe("the stats line", () => {
  test("has only the parts the answer has, phones keeping the total and the tokens", () => {
    const parts = stats({ usage, details });
    expect(parts.map((part) => part.text)).toEqual([
      "1.23s to first token",
      "11.10s total",
      "1,198 in",
      "872 out",
      "1,148 cached",
      "$0.0012",
    ]);
    expect(parts.filter((part) => part.main).map((part) => part.text)).toEqual([
      "11.10s total",
      "1,198 in",
      "872 out",
    ]);
  });

  test("pieces join on every screen: a part phones leave out carries its separator", () => {
    const pieces = segments(stats({ usage, details }));
    const text = (wide: boolean) =>
      pieces
        .filter((piece) => wide || !piece.wide)
        .map((piece) => piece.text)
        .join("");
    expect(text(true)).toBe(
      "1.23s to first token · 11.10s total · 1,198 in · 872 out · 1,148 cached · $0.0012"
    );
    expect(text(false)).toBe("11.10s total · 1,198 in · 872 out");
    expect(pieces[0]).toEqual({ text: "1.23s to first token · ", wide: true });
    // Only parts phones leave out: the line is empty there.
    const wideOnly = segments([
      { text: "a", main: false },
      { text: "b", main: false },
    ]);
    expect(wideOnly).toEqual([
      { text: "a · ", wide: true },
      { text: "b", wide: true },
    ]);
    expect(segments([])).toEqual([]);
  });

  test("leaves out what is missing: no cost, no cached tokens, an older answer", () => {
    const texts = (served: Parameters<typeof stats>[0]) => stats(served).map((part) => part.text);
    expect(texts({ usage: { ...usage, cacheReadTokens: 0 }, details: plain })).toEqual([
      "420ms to first token",
      "2.00s total",
      "1,198 in",
      "872 out",
    ]);
    expect(texts({ usage, details: null })).toEqual(["1,198 in", "872 out", "1,148 cached"]);
    expect(texts({ usage: null, details: null })).toEqual([]);
  });
});

describe("the details rows", () => {
  test("a LiteLLM answer shows routing, tags, and speed and cost", () => {
    const view = detailsView({ usage, details });
    expect(labels(view.routing)).toEqual([
      "Requested",
      "Served by",
      "Model group",
      "API base",
      "Call ID",
      "Fallbacks",
      "Retries",
      "Overhead",
    ]);
    const served = view.routing.find((row) => row.label === "Served by");
    expect(served).toMatchObject({ value: "upstream/gpt-requested", mono: true, differs: true });
    expect(view.routing.find((row) => row.label === "Call ID")).toMatchObject({
      value: "litellm-req_1",
      copy: true,
    });
    expect(view.routing.find((row) => row.label === "Retries")?.value).toBe("0");
    expect(view.routing.find((row) => row.label === "Overhead")?.value).toBe("1.5ms");
    expect(view.tags).toEqual(["restricted", "team:a"]);
    expect(labels(view.speed)).toEqual([
      "First token",
      "Total",
      "Tokens in",
      "Tokens out",
      "Cached",
      "Gateway time",
      "Cost",
    ]);
    expect(view.speed.find((row) => row.label === "Gateway time")?.value).toBe("830ms");
    expect(view.speed.find((row) => row.label === "Cost")?.value).toBe("$0.0012");
  });

  test("without LiteLLM its rows go, the cost says why it is missing, and tags say none", () => {
    const view = detailsView({
      usage: { ...usage, reasoningTokens: 300, cacheReadTokens: null, cacheWriteTokens: 40 },
      details: plain,
    });
    expect(labels(view.routing)).toEqual(["Requested", "Served by", "API base"]);
    expect(view.routing.find((row) => row.label === "Served by")?.differs).toBe(false);
    expect(view.tags).toEqual([]);
    expect(labels(view.speed)).toEqual([
      "First token",
      "Total",
      "Tokens in",
      "Tokens out",
      "Reasoning tokens",
      "Cost",
    ]);
    expect(view.speed.at(-1)).toEqual({ label: "Cost", value: "Not reported", hint: COST_HINT });
  });

  test("an answer saved before details shows its usage, else nothing", () => {
    const older = detailsView({ usage, details: null });
    expect(older.routing).toEqual([]);
    expect(older.tags).toBeNull();
    expect(labels(older.speed)).toEqual(["Tokens in", "Tokens out", "Cached"]);
    expect(isEmpty(older)).toBe(false);
    expect(isEmpty(detailsView({ usage: null, details: null }))).toBe(true);
  });

  test("the panel renders the sections, the copy button, and the empty note", () => {
    const html = render(
      <DetailsPanel message={{ usage, details }} titleId="t" onClose={() => undefined} />
    );
    expect(html).toContain('id="t"');
    expect(html).toContain("Answer details");
    for (const title of ["Routing", "Tags", "Speed and cost"]) expect(html).toContain(title);
    expect(html).toContain("upstream/gpt-requested");
    expect(html).toContain("differs");
    expect(html).toContain('aria-label="Copy the Call ID"');
    expect(html).toContain('<li class="tag-chip">restricted</li>');
    expect(html).toContain("$0.0012");
    const none = render(
      <DetailsPanel
        message={{ usage: null, details: { ...plain, tags: null } }}
        titleId="t"
        onClose={() => undefined}
      />
    );
    expect(none).toContain("None");
    expect(none).toContain("Not reported");
    expect(none).toContain(COST_HINT);
    const empty = render(
      <DetailsPanel
        message={{ usage: null, details: null }}
        titleId="t"
        onClose={() => undefined}
      />
    );
    expect(empty).toContain(NO_DETAILS);
    expect(empty).not.toContain("Routing");
  });
});

describe("the conversation", () => {
  const answer = (extra: Partial<ViewMessage> = {}): ViewMessage => ({
    id: ANSWER,
    role: "assistant",
    status: "complete",
    finishReason: "stop",
    parts: [{ type: "text", text: "Hello." }],
    usage,
    details,
    error: null,
    ...extra,
  });
  const question: ViewMessage = {
    id: USER,
    role: "user",
    status: "complete",
    finishReason: null,
    parts: [{ type: "text", text: "Hi" }],
    usage: null,
    details: null,
    error: null,
  };

  test("a written answer has its details button and stats line, a writing one has neither", () => {
    const html = render(<MessageList messages={[question, answer()]} />);
    expect(html).toContain('aria-label="Answer details"');
    expect(html).toContain('aria-expanded="false"');
    // Phones leave out the first token, the cached tokens, and the cost.
    expect(html).toContain('<span class="hidden sm:inline">1.23s to first token · </span>');
    expect(html).toContain("11.10s total");
    expect(html).toContain('<span class="hidden sm:inline"> · $0.0012</span>');
    const writing = render(
      <MessageList
        messages={[question, answer({ status: "streaming", details: null })]}
        writing={new Set([ANSWER])}
        running
      />
    );
    expect(writing).not.toContain("Answer details");
    expect(writing).not.toContain("to first token");
  });

  test("an older answer without details still offers the button", () => {
    const html = render(
      <MessageList messages={[question, answer({ details: null, usage: null })]} />
    );
    expect(html).toContain('aria-label="Answer details"');
  });

  test("the info button starts closed and names its pop-over", () => {
    const html = render(<AnswerInfo message={{ usage, details }} shortcut={false} />);
    expect(html).toContain('aria-label="Answer details"');
    expect(html).toContain('role="dialog"');
    // The details load only when they open.
    expect(html).not.toContain("Routing");
  });
});

describe("LiteLLM tags", () => {
  test("one tag follows core's rule with its messages", () => {
    expect(tagProblem("restricted")).toBeNull();
    expect(tagProblem("a-b_c.d:e/f")).toBeNull();
    expect(tagProblem("")).toBe("Tags may not be empty.");
    expect(tagProblem("t".repeat(TAG_MAX_CHARS))).toBeNull();
    expect(tagProblem("t".repeat(TAG_MAX_CHARS + 1))).toBe(
      "Tags may be at most 64 characters long."
    );
    for (const odd of ["a,b", "a b", "ä", "a;b", "a\nb"]) {
      expect(tagProblem(odd)).toBe(
        `The tag "${odd}" may contain only ASCII letters, digits, and - _ . : /.`
      );
    }
  });

  test("a list is trimmed, kept once in order (case counts), and at most 16 long", () => {
    expect(checkTags([" restricted ", "team:core", "Restricted", "restricted"])).toEqual({
      tags: ["restricted", "team:core", "Restricted"],
      problem: null,
    });
    expect(checkTags(["ok", "  "]).problem).toBe("Tags may not be empty.");
    const many = Array.from({ length: TAGS_MAX + 1 }, (_, index) => `t${index}`);
    expect(checkTags(many).problem).toBe("Enter at most 16 tags.");
    expect(checkTags([...many.slice(0, TAGS_MAX), "t0"]).tags).toHaveLength(TAGS_MAX);
  });

  test("typing adds tags at commas and skips empty pieces", () => {
    expect(addTags([], "restricted")).toEqual({ tags: ["restricted"], problem: null });
    expect(addTags(["a"], " b, c ,, a")).toEqual({ tags: ["a", "b", "c"], problem: null });
    expect(addTags(["a"], ",")).toEqual({ tags: ["a"], problem: null });
    expect(addTags(["a"], "no spaces").problem).toBe(
      'The tag "no spaces" may contain only ASCII letters, digits, and - _ . : /.'
    );
  });

  test("the three-way choice maps to the API's tags and back", () => {
    expect(tagMode(null)).toBe("connection");
    expect(tagMode(undefined)).toBe("connection");
    expect(tagMode([])).toBe("none");
    expect(tagMode(["restricted"])).toBe("own");
    expect(tagsValue("connection", ["kept"])).toBeNull();
    expect(tagsValue("none", ["kept"])).toEqual([]);
    expect(tagsValue("own", ["restricted", "team:a"])).toEqual(["restricted", "team:a"]);
    // Own tags without any send none, as `[]` does.
    expect(tagsValue("own", [])).toEqual([]);
    for (const tags of [null, [], ["a", "b"]]) {
      expect(tagsValue(tagMode(tags), tags ?? [])).toEqual(tags);
    }
    expect(tagsLine(["restricted", "team-a"])).toBe("restricted, team-a");
    expect(tagsLine([])).toBe("none set");
    expect(tagsLine(undefined)).toBe("none set");
  });

  test("the settings button names the chat's choice and marks its own tags", () => {
    expect(settingsLabel(null)).toBe("Request settings");
    expect(settingsLabel([])).toBe("Request settings (no tags sent)");
    expect(settingsLabel(["a"])).toBe("Request settings (1 chat tag)");
    expect(settingsLabel(["a", "b"])).toBe("Request settings (2 chat tags)");
    const own = render(
      <RequestSettings tags={["a", "b"]} providerId={null} onChange={() => undefined} />
    );
    expect(own).toContain('aria-label="Request settings (2 chat tags)"');
    expect(own).toMatch(/<span aria-hidden="true"[^>]*>2<\/span>/);
    const plainButton = render(
      <RequestSettings tags={null} providerId={null} onChange={() => undefined} />
    );
    expect(plainButton).toContain('aria-label="Request settings"');
    expect(plainButton).not.toContain("rounded-full");
  });

  test("the request settings offer the connection's tags, the chat's own, or none", () => {
    const html = render(
      <RequestPanel
        tags={["restricted"]}
        providerId={null}
        onChange={() => undefined}
        onClose={() => undefined}
      />
    );
    expect(html).toContain("Use the connection&#x27;s tags");
    expect(html).toContain("Use these tags");
    expect(html).toContain("Send no tags");
    expect(html).toContain('checked="" value="own"');
    expect(html).toContain('<li class="tag-chip">restricted');
  });

  test("the tag field shows chips with their remove buttons, and the server's message", () => {
    const html = render(
      <TagEditor
        label="Default tags"
        value={["restricted", "team:a"]}
        onChange={() => undefined}
        error="Enter at most 16 tags."
      />
    );
    expect(html).toContain("Default tags");
    expect(html).toContain('aria-label="Remove restricted"');
    expect(html).toContain('aria-label="Remove team:a"');
    expect(html).toContain('role="alert"');
    expect(html).toContain("Enter at most 16 tags.");
    expect(html).toContain('enterKeyHint="done"');
  });
});

describe("where a pop-over goes", () => {
  const viewport = { width: 1_440, height: 900 };
  const button = { top: 700, bottom: 732, left: 300, right: 332 };

  test("above its button when it fits, so it never covers the composer below", () => {
    expect(position(button, { width: 352, height: 400 }, viewport)).toEqual({
      top: 296,
      left: 300,
      maxHeight: null,
    });
  });

  test("below when only there is room, else on the roomier side with a height cap", () => {
    const high = { top: 60, bottom: 92, left: 300, right: 332 };
    expect(position(high, { width: 352, height: 400 }, viewport)).toEqual({
      top: 96,
      left: 300,
      maxHeight: null,
    });
    expect(position(button, { width: 352, height: 1_000 }, viewport)).toEqual({
      top: 8,
      left: 300,
      maxHeight: 688,
    });
    expect(position(high, { width: 352, height: 1_000 }, viewport)).toEqual({
      top: 96,
      left: 300,
      maxHeight: 796,
    });
  });

  test("covers only its band: the conversation above the composer", () => {
    const band = { top: 45, bottom: 770 };
    // Neither side fits: the roomier side above, capped, never down over the composer.
    expect(position(button, { width: 352, height: 700 }, viewport, "start", band)).toEqual({
      top: 53,
      left: 300,
      maxHeight: 643,
    });
    const middle = { top: 400, bottom: 432, left: 300, right: 332 };
    expect(position(middle, { width: 352, height: 300 }, viewport, "start", band).top).toBe(96);
    expect(position(middle, { width: 352, height: 360 }, viewport, "start", band)).toEqual({
      top: 53,
      left: 300,
      maxHeight: 343,
    });
  });

  test("stays inside the window and lines up with either edge", () => {
    const right = { top: 700, bottom: 732, left: 1_420, right: 1_436 };
    expect(position(right, { width: 352, height: 100 }, viewport).left).toBe(1_080);
    expect(position(button, { width: 352, height: 100 }, viewport, "end").left).toBe(8);
  });
});
