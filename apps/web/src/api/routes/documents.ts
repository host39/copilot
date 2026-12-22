// Documents the server reads (`FEATURE_RAG`): how far each is, the passages answers cite, and the
// embedding model.

import {
  type EmbeddingResponse,
  embeddingBodySchema,
  type FileResponse,
  fileBodySchema,
  type PassageResponse,
  passageBodySchema,
} from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /files/{id}/reading`. */
export async function fetchReading(fileId: string, signal?: AbortSignal): Promise<FileResponse> {
  return (await apiFetch(API.fileReading(fileId), fileBodySchema, { signal })).data;
}

/** `POST /files/{id}/reading`: reads a document that could not be read again. */
export async function readAgain(fileId: string): Promise<FileResponse> {
  return (await apiFetch(API.fileReading(fileId), fileBodySchema, { method: "POST" })).data;
}

/** `POST /files/{id}/scan`: has a model read the scanned pages, however many there are. */
export async function readScans(fileId: string): Promise<FileResponse> {
  return (await apiFetch(API.fileScan(fileId), fileBodySchema, { method: "POST" })).data;
}

/** `GET /files/{id}/passages/{part}`. */
export async function fetchPassage(
  fileId: string,
  part: number,
  signal?: AbortSignal
): Promise<PassageResponse> {
  return (await apiFetch(API.filePassage(fileId, part), passageBodySchema, { signal })).data;
}

/** `GET /embedding` (administrators). */
export async function fetchEmbedding(signal?: AbortSignal): Promise<EmbeddingResponse> {
  return (await apiFetch(API.embedding, embeddingBodySchema, { signal })).data;
}

/** `POST /embedding/confirm`: the model gets the documents' text from now on. */
export async function confirmEmbedding(): Promise<EmbeddingResponse> {
  return (await apiFetch(API.embeddingConfirm, embeddingBodySchema, { method: "POST" })).data;
}
