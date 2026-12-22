// Which other chats a model may read from a chat, or from a project's chats
// (`/chats/{id}/access` and `/projects/{id}/access`).

import { type ChatAccess, chatAccessBodySchema } from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";
import { keys } from "@web/api/routes/keys";

/** Whose access: one chat's, or that of every chat of a project. */
export type AccessOwner = { chatId: string } | { projectId: string };

const route = (owner: AccessOwner) =>
  "chatId" in owner ? API.chatAccess(owner.chatId) : API.projectAccess(owner.projectId);

export const accessKey = (owner: AccessOwner) =>
  "chatId" in owner ? keys.chatAccess(owner.chatId) : keys.projectAccess(owner.projectId);

export async function fetchAccess(owner: AccessOwner, signal?: AbortSignal): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { signal })).data;
}

export async function saveAccess(owner: AccessOwner, body: ChatAccess): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { method: "PUT", body })).data;
}

/** Back to the project's choice for a chat, or to the default for a project. */
export async function resetAccess(owner: AccessOwner): Promise<ChatAccess> {
  return (await apiFetch(route(owner), chatAccessBodySchema, { method: "DELETE" })).data;
}
