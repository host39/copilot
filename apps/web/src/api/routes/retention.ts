// What the caller wants removed after a time or above a size (`/retention`).

import {
  type RetentionPreviewResponse,
  type RetentionResponse,
  type RetentionRules,
  retentionBodySchema,
  retentionPreviewBodySchema,
} from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /retention`. */
export async function fetchRetention(signal?: AbortSignal): Promise<RetentionResponse> {
  return (await apiFetch(API.retention, retentionBodySchema, { signal })).data;
}

/** `PUT /retention`: replaces every rule. Stricter ones remove nothing for a week. */
export async function saveRetention(body: RetentionRules): Promise<RetentionResponse> {
  return (await apiFetch(API.retention, retentionBodySchema, { method: "PUT", body })).data;
}

/** `POST /retention/preview`: what `body` would remove now, and what all chats take. */
export async function previewRetention(
  body: RetentionRules,
  signal?: AbortSignal
): Promise<RetentionPreviewResponse> {
  const options = { method: "POST", body, signal } as const;
  return (await apiFetch(API.retentionPreview, retentionPreviewBodySchema, options)).data;
}
