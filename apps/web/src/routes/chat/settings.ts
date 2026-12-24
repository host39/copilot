// The chat screen's settings, apart from streaming: rename, the model notice, whether tools are on
// (which turns reasoning off on some connections), the overflow menu's actions, and the
// instructions drawer.

import type {
  ChatResponse,
  Features,
  MessageResponse,
  ModelResponse,
  PersonaResponse,
} from "@copilot/contracts";
import { builtinOn } from "@web/components/Chat/tools";
import { isMain } from "@web/routes/chat/main";
import type { ViewMessage } from "@web/routes/chat/stream";
import { z } from "zod";

/** Core's `NAME_MAX_CHARS`, which also bounds a chat's title. */
const TITLE_MAX_CHARS = 100;

/** A new title, by core's rules (`Chat::with_title`). */
export const titleSchema = z
  .string()
  .trim()
  .min(1, "Title is required.")
  .refine((value) => !/\p{Cc}/u.test(value), "Title must be a single line.")
  .refine(
    (value) => [...value].length <= TITLE_MAX_CHARS,
    `Title must be at most ${TITLE_MAX_CHARS} characters.`
  );

/** What the composer says when the chat cannot answer with its model, or `null`. */
export function modelNotice(
  chat: Pick<ChatResponse, "modelId">,
  models: ModelResponse[] | undefined
): string | null {
  if (chat.modelId === null) return "Choose a model to continue.";
  if (models && !models.some((model) => model.id === chat.modelId)) {
    return "This model is turned off or no longer listed. Choose another one to continue.";
  }
  return null;
}

/**
 * Whether tools were turned on for the chat's next turn: the persona's servers with the chat's
 * overrides applied, or a built-in tool other than Files, which is on unless turned off.
 */
export function toolsOn(
  chat: Pick<ChatResponse, "toolOverrides" | "builtinTools">,
  persona: Pick<PersonaResponse, "toolServerIds" | "builtinTools"> | null | undefined
): boolean {
  const servers = new Set(persona?.toolServerIds ?? []);
  for (const item of chat.toolOverrides) {
    if (item.enabled) servers.add(item.serverId);
    else servers.delete(item.serverId);
  }
  const builtin = builtinOn(chat.builtinTools, persona);
  return servers.size > 0 || builtin.some((tool) => tool !== "files");
}

export type MenuAction =
  | "rename"
  | "persona"
  | "instructions"
  | "memories"
  | "access"
  | "fork"
  | "usage"
  | "pin"
  | "schedule"
  | "save-instructions"
  | "close"
  | "reopen"
  | "delete";

/**
 * The overflow menu's actions: every thread offers its assistant's or agent's settings, Schedule
 * This Prompt, and Fork Thread; Save Instructions while it has some; Close Thread, or
 * Restore Thread on a closed one; Memories and Access to Other
 * Threads while the server has them on. A main thread has its settings on the assistant.
 * Phones also get `usage`, for which their header has no room.
 */
export function menuActions(
  chat: Pick<ChatResponse, "id" | "personaId" | "instructions" | "closedAt">,
  features: Pick<Features, "memory" | "retrieval">,
  phone = false
): MenuAction[] {
  const usage = phone ? (["usage"] as const) : [];
  if (isMain(chat)) return ["persona", "schedule", ...usage, "delete"];
  return [
    "rename",
    "persona",
    "instructions",
    "pin",
    ...(features.memory ? (["memories"] as const) : []),
    ...(features.retrieval ? (["access"] as const) : []),
    "schedule",
    "fork",
    ...usage,
    ...(chat.instructions.trim() ? (["save-instructions"] as const) : []),
    chat.closedAt ? "reopen" : "close",
    "delete",
  ];
}

/** `addition` after `current`, separated by a blank line ("Copy Instructions From"). */
export function insertInstructions(current: string, addition: string): string {
  const before = current.trimEnd();
  const text = addition.trim();
  if (!text) return current;
  return before ? `${before}\n\n${text}` : text;
}

/** The tool results of a chat by call id, for the history's tool calls. */
export function toolResults(messages: Pick<ViewMessage, "parts">[]) {
  const results = new Map<
    string,
    Extract<MessageResponse["parts"][number], { type: "toolResult" }>
  >();
  for (const message of messages) {
    for (const part of message.parts) {
      if (part.type === "toolResult") results.set(part.callId, part);
    }
  }
  return results;
}

/**
 * The context meter: the last answer's input tokens against the model's context window, or `null`
 * while either is unknown.
 */
export function contextUse(
  messages: Pick<MessageResponse, "role" | "usage">[],
  model: Pick<ModelResponse, "contextWindow"> | undefined
): { used: number; window: number; percent: number } | null {
  const window = model?.contextWindow ?? null;
  const last = [...messages]
    .reverse()
    .find((message) => message.role === "assistant" && message.usage?.inputTokens != null);
  const used = last?.usage?.inputTokens ?? null;
  if (window === null || window <= 0 || used === null) return null;
  return { used, window, percent: Math.round((used / window) * 100) };
}
