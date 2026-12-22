// What the connection form sends (`ConnectionRequest`). The app checks it with the rules of the
// server's providers file.

import type {
  ConnectionRequest,
  ConnectionResponse,
  Preset,
  ProviderApi,
  ProviderKind,
} from "@copilot/contracts";
import { type HeaderRow, headerMap } from "@web/routes/settings/headers";

export type ConnectionForm = {
  name: string;
  preset: Preset;
  kind: ProviderKind;
  api: ProviderApi;
  baseUrl: string;
  apiKey: string;
  /** Forget the stored key. */
  withoutKey: boolean;
  rows: readonly HeaderRow[];
  /** One model id per line. */
  models: string;
};

/** Ollama runs where the person says; every other preset knows its address. */
export function hasAddress(preset: Preset): boolean {
  return preset === "custom" || preset === "ollama";
}

function lines(text: string): string[] {
  const ids = text.split("\n").map((line) => line.trim());
  return [...new Set(ids.filter((line) => line !== ""))];
}

/** The body for `form`, which changes the connection `saved` if there is one. */
export function toRequest(form: ConnectionForm, saved?: ConnectionResponse): ConnectionRequest {
  const stored = new Set(saved?.provider.headerNames);
  const headers = Object.entries(headerMap(form.rows)).map(([name, value]) => [
    name,
    value === "" && stored.has(name) ? null : value,
  ]);
  const apiKey = form.apiKey.trim();
  const baseUrl = form.baseUrl.trim();
  return {
    name: form.name.trim(),
    preset: form.preset,
    ...(form.preset === "custom" ? { kind: form.kind } : {}),
    ...(form.preset === "custom" && form.kind === "openai" ? { api: form.api } : {}),
    ...(hasAddress(form.preset) && baseUrl ? { baseUrl } : {}),
    ...(apiKey ? { apiKey } : form.withoutKey ? { apiKey: null } : {}),
    headers: Object.fromEntries(headers),
    models: lines(form.models),
  };
}
