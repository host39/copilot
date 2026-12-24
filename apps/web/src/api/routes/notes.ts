// Notes (`/notes`): what models kept of older messages, when they summarized them.

import {
  type NoteListQuery,
  type NoteResponse,
  noteBodySchema,
  notePageBodySchema,
  type PageResponse,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /notes`: one page, newest first, narrowed by `query`. */
export async function fetchNotes(
  query: NoteListQuery = {},
  signal?: AbortSignal
): Promise<PageResponse<NoteResponse>> {
  return apiFetch(API.notes, notePageBodySchema, { query, signal });
}

/** `PATCH /notes/{id}`: the user's words instead of the model's. */
export async function correctNote(noteId: string, content: string): Promise<NoteResponse> {
  return (await apiFetch(API.note(noteId), noteBodySchema, { method: "PATCH", body: { content } }))
    .data;
}

/** `DELETE /notes/{id}`. */
export async function deleteNote(noteId: string): Promise<void> {
  await apiRequest(API.note(noteId), { method: "DELETE" });
}
