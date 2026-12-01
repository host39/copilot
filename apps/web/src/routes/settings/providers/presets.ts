// The provider presets a user picks from (the spec's Providers and Models table), and the form
// that turns a pick plus what the user typed into `POST /providers`.

import type {
  CreateProviderRequest,
  Preset,
  ProviderKind,
  ProviderResponse,
  RefreshResponse,
} from "@copilot/contracts";
import { describeError } from "@web/api/errors";
import { createProvider, refreshProvider } from "@web/api/routes/providers";
import { checkTags } from "@web/components/Tags/tags";
import { isHttp } from "@web/forms";
import { plural } from "@web/routes/settings/format";
import {
  type HeaderRow,
  headerMap,
  providerReserved,
  rowsProblem,
} from "@web/routes/settings/headers";
import { z } from "zod";

export type Choice = {
  id: string;
  label: string;
  kind: ProviderKind;
  preset: Preset;
  /** What the form asks for: a key (hosted providers), an address (Ollama), or both (own server). */
  asks: "key" | "url" | "both";
  /** The address field's example. */
  urlHint?: string;
  /**
   * The "Use my own server" variant of a hosted provider: the `custom` preset of its kind, at an
   * address the user enters (LiteLLM, vLLM, or another gateway that speaks the same API).
   */
  own?: Choice;
};

/**
 * A key for hosted providers, an address for Ollama, both for an own server. Which OpenAI API a
 * connection uses is not asked: the OpenAI preset uses the Responses API, and the server asks an
 * own OpenAI-compatible server whether it has that API.
 */
export const CHOICES: readonly Choice[] = [
  {
    id: "openai",
    label: "OpenAI",
    kind: "openai",
    preset: "openai",
    asks: "key",
    own: {
      id: "openai-own",
      label: "OpenAI",
      kind: "openai",
      preset: "custom",
      asks: "both",
      urlHint: "https://llm.example.com/v1",
    },
  },
  {
    id: "anthropic",
    label: "Anthropic",
    kind: "anthropic",
    preset: "anthropic",
    asks: "key",
    own: {
      id: "anthropic-own",
      label: "Anthropic",
      kind: "anthropic",
      preset: "custom",
      asks: "both",
      urlHint: "https://gateway.example.com",
    },
  },
  { id: "gemini", label: "Gemini", kind: "openai", preset: "gemini", asks: "key" },
  { id: "openrouter", label: "OpenRouter", kind: "openai", preset: "openrouter", asks: "key" },
  {
    id: "ollama",
    label: "Ollama",
    kind: "openai",
    preset: "ollama",
    asks: "url",
    urlHint: "http://localhost:11434/v1",
  },
];

/** Every choice a connection can be made from: the presets and their own-server variants. */
const ALL: readonly Choice[] = CHOICES.flatMap((item) => (item.own ? [item, item.own] : [item]));

/** The choice of an existing connection's kind and preset (an unknown preset reads as an own server of its kind). */
export function choice(kind: ProviderKind, preset: Preset): Choice {
  return (
    ALL.find((item) => item.kind === kind && item.preset === preset) ??
    (ALL.find((item) => item.kind === kind && item.preset === "custom") as Choice)
  );
}

/** The radio a choice belongs to: a hosted provider for its own-server variant. */
export function hosted(pick: Choice): Choice {
  return CHOICES.find((item) => item.id === pick.id || item.own?.id === pick.id) ?? pick;
}

/** The preset as the settings show it: "OpenAI", or "OpenAI (own server)" for `custom`. */
export function presetLabel(kind: ProviderKind, preset: Preset): string {
  const label = choice(kind, preset).label;
  return preset === "custom" ? `${label} (own server)` : label;
}

/** Hint of the custom header editor of a provider connection. */
export const HEADERS_HINT =
  "Sent with every request to this provider, for example CF-Access-Client-Id and CF-Access-Client-Secret for a server behind Cloudflare Access. Stored encrypted; values are never shown again.";

/** What a connection's LiteLLM tags do (its page and the add form). */
export const TAGS_HINT =
  "Sent as x-litellm-tags with every answer request unless a chat sets its own.";

/** Why custom header rows of a provider connection are refused, with the server's messages. */
export function providerHeadersProblem(rows: readonly HeaderRow[]): string | undefined {
  return rowsProblem(rows, providerReserved);
}

/** Longest connection name the server accepts (`NAME_MAX_CHARS`). */
export const NAME_MAX_CHARS = 100;

const chars = (value: string) => Array.from(value).length;

/** Optional text: blank reads as left out. */
const optional = z
  .string()
  .trim()
  .transform((value) => value || undefined);

/**
 * The add-provider form for `pick`: a name (the preset's label when blank), the address (required
 * for an own server, optional for Ollama, not asked for hosted providers), the key (required for
 * hosted providers unless `keyStored`: the first-run setup edits a saved connection whose key a
 * blank field keeps), custom headers (blank rows left out), and LiteLLM tags (an own server's
 * form asks for them). It parses to the `POST /providers` body; the server picks the OpenAI API.
 */
export function providerSchema(pick: Choice, keyStored = false) {
  return z
    .object({
      name: z
        .string()
        .trim()
        .refine((value) => chars(value) <= NAME_MAX_CHARS, "Use at most 100 characters."),
      baseUrl: optional.refine(
        (value) => value === undefined || isHttp(value),
        "Enter a full http:// or https:// address."
      ),
      apiKey: optional,
      rows: z.array(z.custom<HeaderRow>()).default([]),
      tags: z.array(z.string()).default([]),
    })
    .superRefine((input, context) => {
      const problem = providerHeadersProblem(input.rows);
      if (problem) context.addIssue({ code: "custom", path: ["headers"], message: problem });
      const tags = checkTags(input.tags).problem;
      if (tags) context.addIssue({ code: "custom", path: ["tags"], message: tags });
      if (pick.asks === "both" && input.baseUrl === undefined) {
        context.addIssue({
          code: "custom",
          path: ["baseUrl"],
          message: "Enter the server address.",
        });
      }
      if (pick.asks === "key" && input.apiKey === undefined && !keyStored) {
        context.addIssue({
          code: "custom",
          path: ["apiKey"],
          message: `Paste your ${pick.label} API key.`,
        });
      }
    })
    .transform((input): CreateProviderRequest => {
      const headers = headerMap(input.rows);
      return {
        kind: pick.kind,
        preset: pick.preset,
        name: input.name || pick.label,
        ...(pick.asks !== "key" && input.baseUrl ? { baseUrl: input.baseUrl } : {}),
        ...(pick.asks !== "url" && input.apiKey ? { apiKey: input.apiKey } : {}),
        ...(Object.keys(headers).length > 0 ? { headers } : {}),
        ...(input.tags.length > 0 ? { tags: checkTags(input.tags).tags ?? input.tags } : {}),
      };
    });
}

/** A new connection and its first test: what the refresh found, or why it failed. */
export type Connected = {
  provider: ProviderResponse;
  refresh?: RefreshResponse;
  /** Why listing the models failed (a rejected key, an unreachable server). */
  problem?: string;
};

/** What the add-provider screen hands the connection's page (`location.state`). */
export type ConnectState = Pick<Connected, "refresh" | "problem">;

/**
 * Saves a connection, then tests it by listing its models (`POST /providers/{id}/refresh`). A
 * failed test keeps the connection, so the user can fix the key or address instead of starting
 * over.
 */
export async function connect(body: CreateProviderRequest): Promise<Connected> {
  const provider = await createProvider(body);
  try {
    return { provider, refresh: await refreshProvider(provider.id) };
  } catch (error) {
    return { provider, problem: describeError(error).message };
  }
}

/** What a refresh found, in words ("Found 12 models. All are enabled."). */
export function refreshSummary(report: RefreshResponse): string {
  const listed = report.added + report.updated;
  const parts = [`Found ${plural(listed, "model")}`];
  if (report.added > 0 && report.updated > 0) parts.push(`${report.added} new`);
  if (report.unavailable > 0) parts.push(`${report.unavailable} no longer listed`);
  const found = `${parts.join(", ")}.`;
  if (report.enabled > 0 && report.enabled === listed) {
    return `${found} ${listed === 1 ? "It is" : "All are"} enabled.`;
  }
  if (report.enabled > 0) return `${found} ${plural(report.enabled, "new model")} enabled.`;
  if (report.added > 0) return `${found} Choose the ones to enable.`;
  return found;
}
