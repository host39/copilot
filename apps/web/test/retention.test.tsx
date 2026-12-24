// Settings, Retention: the rules, when the user is asked, and what the page says.

import { type RetentionResponse, retentionRulesSchema } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RetentionForm } from "@web/routes/settings/retention/page";
import {
  isStricter,
  NO_RULES,
  removes,
  standing,
  toDraft,
  toRules,
} from "@web/routes/settings/retention/rules";
import { renderToString } from "react-dom/server";

const NOW = Date.parse("2026-12-10T10:00:00Z");
const off: RetentionResponse = { rules: NO_RULES, startsAt: null, lastRun: null };

describe("retention", () => {
  test("asks only before rules that remove more", () => {
    const saved = { ...NO_RULES, chatDays: 90 };
    expect(isStricter(saved, NO_RULES)).toBe(true);
    expect(isStricter({ ...saved, chatDays: 60 }, saved)).toBe(true);
    expect(isStricter({ ...saved, limitMb: 500 }, saved)).toBe(true);
    expect(isStricter(saved, saved)).toBe(false);
    expect(isStricter({ ...saved, chatDays: 120 }, saved)).toBe(false);
    expect(isStricter(NO_RULES, saved)).toBe(false);
  });

  test("reads the fields and refuses what is no number in range", () => {
    const rules = { chatDays: 365, messageDays: null, limitMb: 1000 };
    expect(toRules(toDraft(rules))).toEqual(rules);
    const valid = (chatDays: string) =>
      retentionRulesSchema.safeParse(toRules({ ...toDraft(NO_RULES), chatDays })).success;
    expect(["30", "3650"].map(valid)).toEqual([true, true]);
    expect(["", "29", "3651", "40.5"].map(valid)).toEqual([false, false, false, false]);
  });

  test("says what would go and what went", () => {
    const usedBytes = 0;
    expect(removes({ chats: 0, messages: 0, usedBytes })).toContain("remove nothing");
    expect(removes({ chats: 1, messages: 12, usedBytes })).toBe(
      "Today, these rules would remove 1 thread and 12 summarized messages."
    );
    expect(standing(off, NOW)).toBe("Nothing is removed.");
    const waits = { ...off, startsAt: "2026-12-12T10:00:00Z" };
    expect(standing(waits, NOW)).toContain("Nothing is removed before");
    const lastRun = { at: "2026-12-09T10:00:00Z", chats: 2, messages: 1 };
    expect(standing({ ...off, startsAt: "2026-12-01T10:00:00Z", lastRun }, NOW)).toContain(
      "removed 2 threads and 1 summarized message."
    );
  });

  test("shows a number only for a rule that is on", () => {
    const render = (retention: RetentionResponse) =>
      renderToString(
        <QueryClientProvider client={new QueryClient()}>
          <RetentionForm retention={retention} onSaved={() => undefined} />
        </QueryClientProvider>
      );
    expect(render(off)).not.toContain('type="number"');
    const on = render({ ...off, rules: { ...NO_RULES, limitMb: 500 } });
    expect(on.match(/type="number"/g)).toHaveLength(1);
    expect(on).toContain('value="500"');
  });
});
