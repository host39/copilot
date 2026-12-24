import type { ChatSummaryResponse } from "@copilot/contracts";
import { resultText } from "@web/components/Chat/ToolCard";
import type { ToolCall, ToolResult, ViewMessage } from "@web/routes/chat/stream";
import { z } from "zod";

export type Results = ReadonlyMap<string, ToolResult>;

const offeredSchema = z.object({ thread: z.object({ id: z.uuid(), name: z.string() }) });
const startsSchema = z.object({ starts: z.string() });

/** What the built-in tool `name` answered, or `null` when `call` is another tool's or failed. */
function answered<T>(
  name: string,
  schema: z.ZodType<T>,
  call: ToolCall,
  result: ToolResult | undefined
): T | null {
  if (call.serverId !== null || call.toolName !== name || result?.status !== "ok") return null;
  try {
    return schema.safeParse(JSON.parse(resultText(result))).data ?? null;
  } catch {
    return null;
  }
}

/** The thread whose card a `show_thread` call asks for. */
export function offeredThread(call: ToolCall, result: ToolResult | undefined) {
  return answered("show_thread", offeredSchema, call, result)?.thread ?? null;
}

/** The names of the threads that answers in `messages` started. */
export function startedNames(messages: Pick<ViewMessage, "parts">[], results: Results) {
  const names = new Set<string>();
  for (const part of messages.flatMap((message) => message.parts)) {
    if (part.type !== "toolCall") continue;
    const name = answered("start_thread", startsSchema, part, results.get(part.callId))?.starts;
    if (name) names.add(name);
  }
  return names;
}

/** Whether Undo still stands on the card of `thread`: the assistant started it, and it is unused. */
export function undoable(
  thread: Pick<ChatSummaryResponse, "title" | "createdAt" | "updatedAt" | "closedAt">,
  started: ReadonlySet<string>
): boolean {
  const unused = thread.updatedAt === thread.createdAt && !thread.closedAt;
  return started.has(thread.title) && unused;
}
