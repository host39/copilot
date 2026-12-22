// What the sidebar's lists hold: which projects and agents show, and the counts of its entries.

import type { ChatSummaryResponse, ProjectResponse, SpecialistResponse } from "@copilot/contracts";

/**
 * The projects the sidebar shows (every pinned one, then the `recent` latest) and the agents. The
 * list comes most recently updated first. An agent's private experts show on the agent's page only.
 * `more` says projects were left out.
 */
export function projectLists(
  all: ProjectResponse[],
  specialists: Pick<SpecialistResponse, "projectId" | "parentId">[],
  recent: number
): { projects: ProjectResponse[]; agents: ProjectResponse[]; more: boolean } {
  const roles = new Map(specialists.map((item) => [item.projectId, item]));
  const plain = all.filter((project) => !roles.has(project.id));
  const others = plain.filter((project) => !project.pinned);
  return {
    projects: [...plain.filter((project) => project.pinned), ...others.slice(0, recent)],
    agents: all.filter((project) => roles.get(project.id)?.parentId === null),
    more: others.length > recent,
  };
}

/** An entry's badge: how many chats `counts`, "99+" past 99, nothing at zero. */
export function countBadge(
  chats: ChatSummaryResponse[],
  counts: (chat: ChatSummaryResponse) => boolean
): string | null {
  const count = chats.filter(counts).length;
  if (count === 0) return null;
  return count > 99 ? "99+" : String(count);
}
