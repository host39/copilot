// The counts of the sidebar's entries.

import type { ChatSummaryResponse } from "@copilot/contracts";

/** An entry's badge: how many chats `counts`, "99+" past 99, nothing at zero. */
export function countBadge(
  chats: ChatSummaryResponse[],
  counts: (chat: ChatSummaryResponse) => boolean
): string | null {
  const count = chats.filter(counts).length;
  if (count === 0) return null;
  return count > 99 ? "99+" : String(count);
}
