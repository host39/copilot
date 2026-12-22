// The AI connections of the server's providers file, read-only (administrators). Answers say
// whether a key is set and name the custom headers, never what they are.

import { type ProviderResponse, providerListBodySchema } from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /providers`: the connections with their models, in the file's order. */
export async function fetchProviders(signal?: AbortSignal): Promise<ProviderResponse[]> {
  return (await apiFetch(API.providers, providerListBodySchema, { signal })).items;
}
