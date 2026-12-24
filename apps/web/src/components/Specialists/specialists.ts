// A project's role: what the forms check (core's rules), and how lists name it.

import type { SpecialistRequest, SpecialistResponse, SpecialistTier } from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSpecialists } from "@web/api/routes/specialists";
import { z } from "zod";

/** Core's `SPECIALIST_PURPOSE_MAX_CHARS`. */
export const PURPOSE_MAX_CHARS = 300;

export const TIER_LABELS: Record<SpecialistTier, string> = {
  assistant: "Assistant",
  agent: "Agent",
  expert: "Expert",
};

/** The role as the forms hold it; `parentId` is empty for an expert everyone may ask. */
export type Role = { tier: SpecialistTier; parentId: string; purpose: string };

export const NEW_ROLE: Role = { tier: "agent", parentId: "", purpose: "" };

export const roleSchema = z
  .object({
    tier: z.enum(["assistant", "agent", "expert"]),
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
  // Nobody asks an assistant, so it needs no line to be picked by.
  .refine(({ tier, purpose }) => tier === "assistant" || purpose !== "", {
    path: ["purpose"],
    message: "Say what it is for.",
  })
  .transform(
    ({ tier, parentId, purpose }): SpecialistRequest => ({
      tier,
      purpose: tier === "assistant" ? "" : purpose,
      ...(tier === "expert" && parentId ? { parentId } : {}),
    })
  );

/** The agents that could have `projectId` as their private expert. */
export function agentsFor(all: SpecialistResponse[], projectId?: string): SpecialistResponse[] {
  return all.filter((item) => item.tier === "agent" && item.projectId !== projectId);
}

/** "Agent", "Expert", or "Expert of Fitness". */
export function roleLabel(role: SpecialistResponse, all: SpecialistResponse[]): string {
  const parent = all.find((item) => item.projectId === role.parentId);
  return parent ? `${TIER_LABELS[role.tier]} of ${parent.name}` : TIER_LABELS[role.tier];
}

export function useSpecialists(enabled = true) {
  return useQuery({
    queryKey: keys.specialists,
    queryFn: ({ signal }) => fetchSpecialists(signal),
    enabled,
  });
}

/** Refreshes the roles and the projects that carry them. */
export function useSpecialistsChanged() {
  const client = useQueryClient();
  return () => {
    void client.invalidateQueries({ queryKey: keys.specialists });
    void client.invalidateQueries({ queryKey: keys.projects });
  };
}
