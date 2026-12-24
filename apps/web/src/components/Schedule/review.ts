// The review form's rules, by core's (`Review`).

import type { ScheduleReview } from "@copilot/contracts";
import {
  blankValues,
  type Checked,
  checkValues,
  DEFAULT_RULE,
  type ScheduleValues,
} from "@web/routes/schedule/rules";

const TOKENS_MIN = 1_000;
const TOKENS_MAX = 200_000;
const PICKS_MAX = 50;

/** What a review reads, with the budget as typed. */
export type ReviewDraft = { personaIds: string[]; chatIds: string[]; tokens: string };

export const BLANK_REVIEW: ReviewDraft = { personaIds: [], chatIds: [], tokens: "20000" };

/** A new review: weekly. The server brings the prompt. */
export function reviewValues(modelId: string): ScheduleValues {
  return {
    ...blankValues(),
    name: "Weekly Review",
    prompt: "Review",
    modelId,
    rule: { ...DEFAULT_RULE, preset: "weekly" },
  };
}

export function toReview(draft: ReviewDraft): ScheduleReview {
  return {
    personaIds: draft.personaIds,
    chatIds: draft.chatIds,
    tokens: Number(draft.tokens),
  };
}

/** Checks the settings every schedule has, and what the review reads. */
export function checkReview(values: ScheduleValues, draft: ReviewDraft): Checked {
  const checked = checkValues(values);
  const errors: Record<string, string> = checked.ok ? {} : checked.errors;
  const { personaIds, chatIds, tokens } = toReview(draft);
  if (personaIds.length + chatIds.length === 0) {
    errors.review = "Pick at least one assistant, agent, or thread to review.";
  } else if (Math.max(personaIds.length, chatIds.length) > PICKS_MAX) {
    errors.review = `A review reads at most ${PICKS_MAX} assistants and agents and ${PICKS_MAX} chats.`;
  }
  if (!Number.isInteger(tokens) || tokens < TOKENS_MIN || tokens > TOKENS_MAX) {
    errors.tokens = "Choose a budget from 1,000 to 200,000 tokens.";
  }
  if (!checked.ok || Object.keys(errors).length > 0) return { ok: false, errors };
  return checked;
}
