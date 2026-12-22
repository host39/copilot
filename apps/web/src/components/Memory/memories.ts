// What the memory screens share: core's limits, the source in words, the filters, and refreshing.

import type { MemoryResponse } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import type { BadgeTone } from "@web/components/Badge/Badge";
import { z } from "zod";

/** Core's `MEMORY_MAX_CHARS`. */
export const MEMORY_MAX_CHARS = 500;
/** Core's `MEMORIES_MAX`: for every chat, and for each project. */
export const MEMORIES_MAX = 50;

export const memorySchema = z.object({
  content: z
    .string()
    .trim()
    .min(1, "Write what to remember.")
    .refine(
      (value) => [...value].length <= MEMORY_MAX_CHARS,
      `A memory has at most ${MEMORY_MAX_CHARS} characters.`
    ),
  /** Empty for every chat. */
  projectId: z.string(),
});

/** Text to start a memory from: one line, cut at a word to core's limit. */
export function memoryDraft(text: string): string {
  const line = text.replace(/\s+/g, " ").trim();
  const chars = [...line];
  if (chars.length <= MEMORY_MAX_CHARS) return line;
  const cut = chars.slice(0, MEMORY_MAX_CHARS).join("");
  const space = cut.lastIndexOf(" ");
  return space > 0 ? cut.slice(0, space) : cut;
}

/** Who wrote a memory, in words. */
export function memorySource(memory: Pick<MemoryResponse, "source" | "accepted">): {
  label: string;
  tone: BadgeTone;
} {
  if (memory.source === "user") return { label: "You", tone: "neutral" };
  return memory.accepted
    ? { label: "Model, Accepted", tone: "neutral" }
    : { label: "Proposed", tone: "warn" };
}

export type SourceFilter = "any" | "you" | "model" | "proposed";
export type MemoryFilter = {
  /** Words the memory must have, in any order. */
  text: string;
  /** `any`, `user` for the memories of every chat, or a project's id. */
  level: string;
  source: SourceFilter;
};

/** The memories a filter keeps; proposals come first, since they wait for the user. */
export function filterMemories(memories: MemoryResponse[], filter: MemoryFilter) {
  const words = filter.text.toLowerCase().split(/\s+/).filter(Boolean);
  const kept = memories.filter((memory) => {
    const content = memory.content.toLowerCase();
    if (!words.every((word) => content.includes(word))) return false;
    const level =
      filter.level === "any" ||
      (filter.level === "user" ? memory.projectId === null : memory.projectId === filter.level);
    const source =
      filter.source === "any" ||
      (filter.source === "you"
        ? memory.source === "user"
        : memory.source === "model" && memory.accepted === (filter.source === "model"));
    return level && source;
  });
  return [
    ...kept.filter((memory) => !memory.accepted),
    ...kept.filter((memory) => memory.accepted),
  ];
}

/** Refreshes every list of memories after a change. */
export function useMemoriesChanged() {
  const client = useQueryClient();
  return () => client.invalidateQueries({ queryKey: keys.memories });
}
