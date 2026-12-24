// What an answer drew on: the memories it was given, the files and chats a search found, and the
// specialists it asked. Read from the answer's details and its tool results.

import type { ToolResult, ViewMessage } from "@web/routes/chat/stream";
import { z } from "zod";

export type UsedChat = { id: string; title: string };
export type Used = { memories: string[]; files: string[]; chats: UsedChat[] };

const filesSchema = z.object({ passages: z.array(z.object({ file: z.string() })) });
const chatsSchema = z.object({
  messages: z.array(z.object({ chat: z.string(), chat_id: z.string() })),
});
const specialistSchema = z.object({ specialist: z.string(), chat_id: z.string() });

/** The JSON a built-in tool answered with, or `null` (a failure, or a result cut short). */
function answered(result: ToolResult | undefined): unknown {
  const text = result?.status === "ok" ? result.content.find((item) => item.type === "text") : null;
  if (text?.type !== "text") return null;
  try {
    return JSON.parse(text.text);
  } catch {
    return null;
  }
}

/** The files and chats one built-in tool's answer names. */
function found(tool: string, value: unknown): { files?: string[]; chats?: UsedChat[] } {
  switch (tool) {
    case "search_files":
    case "read_pages":
      return { files: filesSchema.safeParse(value).data?.passages.map(({ file }) => file) };
    case "search_chats":
      return {
        chats: chatsSchema
          .safeParse(value)
          .data?.messages.map((item) => ({ id: item.chat_id, title: item.chat || "New Thread" })),
      };
    case "ask_specialist":
    case "specialist_answer": {
      const asked = specialistSchema.safeParse(value).data;
      return { chats: asked ? [{ id: asked.chat_id, title: asked.specialist }] : [] };
    }
    default:
      return {};
  }
}

/** What the answers of one turn used, each thing once; files they cite are in their sources. */
export function usedIn(answers: ViewMessage[], results: ReadonlyMap<string, ToolResult>): Used {
  const all = answers.flatMap((answer) =>
    answer.parts.flatMap((part) =>
      // Only the built-in tools: a tool server may use the same names for something else.
      part.type === "toolCall" && part.serverId === null
        ? [found(part.toolName, answered(results.get(part.callId)))]
        : []
    )
  );
  const cited = new Set(
    answers.flatMap((answer) => answer.details?.sources ?? []).map((source) => source.name)
  );
  const chats = new Map(all.flatMap((item) => item.chats ?? []).map((chat) => [chat.id, chat]));
  return {
    memories: [...new Set(answers.flatMap((answer) => answer.details?.memories ?? []))],
    files: [...new Set(all.flatMap((item) => item.files ?? []))].filter((name) => !cited.has(name)),
    chats: [...chats.values()],
  };
}

export function usedNothing(used: Used): boolean {
  return used.memories.length + used.files.length + used.chats.length === 0;
}
