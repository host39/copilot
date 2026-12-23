// Settings, Usage: what the numbers say.

import type { AnswerTotals, StatisticsResponse } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { Numbers, summary } from "@web/routes/settings/usage/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const CHAT = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708301";
const totals: AnswerTotals = {
  answers: 120,
  failed: 3,
  averageMs: 4_200,
  slowestMs: 61_000,
  inputTokens: 900_000,
  outputTokens: 80_000,
  cost: 1.25,
};
const none = { ...totals, answers: 0, failed: 0, averageMs: null, cost: 0 };
const empty: StatisticsResponse = {
  all: none,
  models: [],
  projects: [],
  specialists: [],
  tools: [],
  fullChats: [],
};

function render(statistics: StatisticsResponse): string {
  return renderToString(
    <MemoryRouter>
      <Numbers statistics={statistics} />
    </MemoryRouter>
  );
}

describe("usage numbers", () => {
  test("a line leaves out what is not known", () => {
    expect(summary(totals)).toBe(
      "120 answers, 3 failed · 4.20s on average, 1m 01s at most · 980K tokens · $1.25"
    );
    expect(summary({ ...none, answers: 1, inputTokens: 0, outputTokens: 5 })).toBe(
      "1 answer · 5 tokens"
    );
  });

  test("only what has numbers shows", () => {
    expect(render(empty)).toContain("No answers in this time.");
    const html = render({
      ...empty,
      all: totals,
      projects: [{ name: null, totals }],
      fullChats: [{ id: CHAT, title: "Backup Plan", tokens: 118_000, contextWindow: 128_000 }],
    });
    expect(html).toContain("No Project");
    expect(html).toContain(`href="/chats/${CHAT}"`);
    expect(html).toContain("118K of 128K tokens");
    expect(html).not.toContain("Agents and Experts");
  });
});
