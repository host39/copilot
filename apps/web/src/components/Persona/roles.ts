// What an assistant or agent is: how screens name and order them, and what the role form checks
// (core's rules, `PersonaRole`).

import type { PersonaKind, PersonaResponse } from "@copilot/contracts";
import { z } from "zod";

/** Core's `PURPOSE_MAX_CHARS`. */
export const PURPOSE_MAX_CHARS = 300;

export const KIND_LABELS: Record<PersonaKind, string> = {
  assistant: "Assistant",
  agent: "Agent",
};

/** The role as the form holds it; `parentId` is empty for an agent every assistant may ask. */
export type Role = { kind: PersonaKind; privileged: boolean; parentId: string; purpose: string };

export function newRole(kind: PersonaKind): Role {
  return { kind, privileged: false, parentId: "", purpose: "" };
}

export function roleOf(persona: PersonaResponse): Role {
  const { kind, privileged, parentId, purpose } = persona;
  return { kind, privileged, parentId: parentId ?? "", purpose };
}

export const roleSchema = z
  .object({
    kind: z.enum(["assistant", "agent"]),
    privileged: z.boolean(),
    parentId: z.string(),
    purpose: z
      .string()
      .trim()
      .refine((value) => !/\p{Cc}/u.test(value), "Purpose must be a single line.")
      .refine(
        (value) => [...value].length <= PURPOSE_MAX_CHARS,
        `Purpose must be at most ${PURPOSE_MAX_CHARS} characters.`
      ),
  })
  .transform(({ kind, privileged, parentId, purpose }) => ({
    kind,
    privileged: kind === "assistant" && privileged,
    parentId: kind === "agent" && parentId ? parentId : null,
    purpose,
  }));

/** The assistants, those with privileges first, then the pinned ones. */
export function assistantsOf(all: PersonaResponse[]): PersonaResponse[] {
  const rank = (item: PersonaResponse) => (item.privileged ? 0 : item.pinned ? 1 : 2);
  return all
    .filter((item) => item.kind === "assistant")
    .sort((left, right) => rank(left) - rank(right));
}

/** The agents every assistant may ask, the pinned ones first. */
export function sharedAgents(all: PersonaResponse[]): PersonaResponse[] {
  return all
    .filter((item) => item.kind === "agent" && item.parentId === null)
    .sort((left, right) => Number(right.pinned) - Number(left.pinned));
}

/** The agents of one assistant's own. */
export function agentsOf(all: PersonaResponse[], assistantId: string): PersonaResponse[] {
  return all.filter((item) => item.parentId === assistantId);
}

/** Every assistant with its own agents after it, then the shared agents. */
export function everyone(all: PersonaResponse[]): PersonaResponse[] {
  return [
    ...assistantsOf(all).flatMap((item) => [item, ...agentsOf(all, item.id)]),
    ...sharedAgents(all),
  ];
}

/** Who answers when nobody is chosen: the oldest assistant with privileges, as the server picks. */
export function firstAssistant(all: PersonaResponse[]): PersonaResponse | null {
  const [first] = all
    .filter((item) => item.privileged)
    .sort((left, right) => left.createdAt.localeCompare(right.createdAt));
  return first ?? null;
}

/** "Privileged Assistant", "Assistant", "Agent", or "Agent of Fitness". */
export function roleLabel(persona: PersonaResponse, all: PersonaResponse[]): string {
  if (persona.privileged) return "Privileged Assistant";
  const parent = all.find((item) => item.id === persona.parentId);
  return parent ? `Agent of ${parent.name}` : KIND_LABELS[persona.kind];
}
