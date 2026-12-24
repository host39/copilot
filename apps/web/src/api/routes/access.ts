// Which other chats a model may read from a chat, or from an assistant's or agent's chats
// (`/chats/{id}/access` and `/personas/{id}/access`).

import { type ChatAccess, chatAccessBodySchema } from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";
import { keys } from "@web/api/routes/keys";

/** Whose access: one chat's, or that of every chat of an assistant or agent. */
export type AccessOwner = { chatId: string } | { personaId: string };

const route = (owner: AccessOwner) =>
  "chatId" in owner ? API.chatAccess(owner.chatId) : API.personaAccess(owner.personaId);

export const accessKey = (owner: AccessOwner) =>
  "chatId" in owner ? keys.chatAccess(owner.chatId) : keys.personaAccess(owner.personaId);

export async function fetchAccess(owner: AccessOwner, signal?: AbortSignal): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { signal })).data;
}

export async function saveAccess(owner: AccessOwner, body: ChatAccess): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { method: "PUT", body })).data;
}

/** Back to the assistant's or agent's choice for a chat, or to the default for an assistant or agent. */
export async function resetAccess(owner: AccessOwner): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { method: "DELETE" })).data;
}
