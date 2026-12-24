// The rules of the Activity page: what became of a handed-over task, and which ones a filter keeps.

import type { ChatSummaryResponse } from "@copilot/contracts";
import type { BadgeTone } from "@web/components/Badge/Badge";

export type Result = "waiting" | "unread" | "read";

export const RESULTS: Record<Result, { label: string; tone: BadgeTone }> = {
  waiting: { label: "Needs Approval", tone: "warn" },
  unread: { label: "New", tone: "accent" },
  read: { label: "Seen", tone: "neutral" },
};

export function resultOf(chat: Pick<ChatSummaryResponse, "awaitingApproval" | "unread">): Result {
  if (chat.awaitingApproval) return "waiting";
  return chat.unread ? "unread" : "read";
}

/** `any`, or an assistant's or agent's id; `any`, or a result. */
export type ActivityFilter = { who: string; result: Result | "any" };

export function filterActivity(
  chats: ChatSummaryResponse[],
  { who, result }: ActivityFilter
): ChatSummaryResponse[] {
  return chats.filter(
    (chat) =>
      (who === "any" || chat.personaId === who) && (result === "any" || resultOf(chat) === result)
  );
}
