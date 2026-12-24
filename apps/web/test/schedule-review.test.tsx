// Settings, Review: the form's checks, and what the page shows with and without a review.

import type { ScheduleResponse } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { BLANK_REVIEW, checkReview, reviewValues, toReview } from "@web/components/Schedule/review";
import path from "@web/routes/path";
import { toCron } from "@web/routes/schedule/rules";
import ReviewPage from "@web/routes/settings/review/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const AT = "2026-12-23T10:00:00Z";
const ID = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708400";
const PERSONA = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";

const review: ScheduleResponse = {
  id: ID,
  personaId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200",
  modelId: null,
  sourceChatId: null,
  name: "Weekly Review",
  cron: "0 9 * * 1",
  timezone: "UTC",
  description: "At 09:00, only on Monday",
  prompt: "Review the attached chats and write the report.",
  reasoning: null,
  onAsk: "deny",
  onMissed: "run",
  createdBy: "user",
  enabled: true,
  nextRunAt: AT,
  lastRunAt: null,
  lastStatus: null,
  lastError: null,
  consecutiveFailures: 0,
  disabledReason: null,
  review: { personaIds: [PERSONA], chatIds: [], tokens: 20_000 },
  createdAt: AT,
  updatedAt: AT,
};

function render(schedules: ScheduleResponse[]): string {
  const client = new QueryClient();
  client.setQueryData(keys.scheduleList({}), schedules);
  client.setQueryData(keys.models, []);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path.review]}>
        <ReviewPage />
      </MemoryRouter>
    </QueryClientProvider>
  );
}

describe("the review", () => {
  test("needs a model, something to read, and a budget", () => {
    const values = reviewValues("");
    expect(toCron(values.rule)).toBe("0 9 * * 1");
    const missing = checkReview(values, { ...BLANK_REVIEW, tokens: "12" });
    expect(missing.ok ? [] : Object.keys(missing.errors).sort()).toEqual([
      "modelId",
      "review",
      "tokens",
    ]);
    const draft = { ...BLANK_REVIEW, personaIds: [PERSONA] };
    expect(checkReview(reviewValues(ID), draft).ok).toBe(true);
    expect(toReview(draft)).toEqual(review.review);
  });

  test("is off until someone turns it on, and says who receives the chats", () => {
    const html = render([{ ...review, review: null }]);
    expect(html).toContain("Turn On Review");
    expect(html).toContain("provider receives those threads");
  });

  test("shows the one that is there", () => {
    const html = render([review]);
    expect(html).toContain("At 09:00, only on Monday");
    expect(html).toContain("Open Reports and Settings");
    expect(html).not.toContain("Turn On Review");
  });
});
