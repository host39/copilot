// Assistants and agents (`/personas`). Their files are in `files.ts`.

import {
  type ChatResponse,
  type CreatePersonaRequest,
  chatBodySchema,
  type PersonaDetailsResponse,
  type PersonaResponse,
  personaBodySchema,
  personaDetailsBodySchema,
  personaListBodySchema,
  type UpdatePersonaRequest,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /personas`: most recently updated first. */
export async function fetchPersonas(signal?: AbortSignal): Promise<PersonaResponse[]> {
  return (await apiFetch(API.personas, personaListBodySchema, { signal })).items;
}

/** `GET /personas/{id}`: the persona with its capacity bar. */
export async function fetchPersona(
  personaId: string,
  signal?: AbortSignal
): Promise<PersonaDetailsResponse> {
  return (await apiFetch(API.persona(personaId), personaDetailsBodySchema, { signal })).data;
}

/** `GET /personas/{id}/thread`: the assistant's main thread, made on first use. */
export async function fetchMainThread(
  personaId: string,
  signal?: AbortSignal
): Promise<ChatResponse> {
  return (await apiFetch(API.personaThread(personaId), chatBodySchema, { signal })).data;
}

/** `POST /personas`. */
export async function createPersona(body: CreatePersonaRequest): Promise<PersonaResponse> {
  return (await apiFetch(API.personas, personaBodySchema, { method: "POST", body })).data;
}

/** `PATCH /personas/{id}`: changes only the fields `body` carries; `null` clears one. */
export async function updatePersona(
  personaId: string,
  body: UpdatePersonaRequest
): Promise<PersonaResponse> {
  return (await apiFetch(API.persona(personaId), personaBodySchema, { method: "PATCH", body }))
    .data;
}

/** `DELETE /personas/{id}`: it goes with its chats, files, and schedules. */
export async function deletePersona(personaId: string): Promise<void> {
  await apiRequest(API.persona(personaId), { method: "DELETE" });
}
