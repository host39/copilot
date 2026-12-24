// Memories (`/memories`): short facts for every chat of the user or for one persona's, and the
// proposals of models that wait for the user.

import {
  type ChatMemoryResponse,
  type CreateMemoryRequest,
  chatMemoryListBodySchema,
  type MemoryListQuery,
  type MemoryResponse,
  memoryBodySchema,
  memoryListBodySchema,
  type UpdateMemoryRequest,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /memories`, newest first, narrowed by `query`. */
export async function fetchMemories(
  query: MemoryListQuery = {},
  signal?: AbortSignal
): Promise<MemoryResponse[]> {
  return (await apiFetch(API.memories, memoryListBodySchema, { query, signal })).items;
}

/** `POST /memories`. */
export async function createMemory(body: CreateMemoryRequest): Promise<MemoryResponse> {
  return (await apiFetch(API.memories, memoryBodySchema, { method: "POST", body })).data;
}

/** `PATCH /memories/{id}`: its text, whether it is used, or accepting a proposal. */
export async function updateMemory(
  memoryId: string,
  body: UpdateMemoryRequest
): Promise<MemoryResponse> {
  return (await apiFetch(API.memory(memoryId), memoryBodySchema, { method: "PATCH", body })).data;
}

/** `DELETE /memories/{id}`, which also refuses a proposal. */
export async function deleteMemory(memoryId: string): Promise<void> {
  await apiRequest(API.memory(memoryId), { method: "DELETE" });
}

/** `GET /chats/{id}/memories`: the memories that apply to a chat. */
export async function fetchChatMemories(
  chatId: string,
  signal?: AbortSignal
): Promise<ChatMemoryResponse[]> {
  return (await apiFetch(API.chatMemories(chatId), chatMemoryListBodySchema, { signal })).items;
}

/** `PUT /chats/{id}/memories/{memoryId}`: turns a memory on or off for one chat. */
export async function setChatMemory(
  chatId: string,
  memoryId: string,
  enabled: boolean
): Promise<ChatMemoryResponse[]> {
  return (
    await apiFetch(API.chatMemory(chatId, memoryId), chatMemoryListBodySchema, {
      method: "PUT",
      body: { enabled },
    })
  ).items;
}
