import type { Preset, ProviderKind } from "@copilot/contracts";

const LABELS: Record<Exclude<Preset, "custom">, string> = {
  openai: "OpenAI",
  anthropic: "Anthropic",
  gemini: "Gemini",
  openrouter: "OpenRouter",
  ollama: "Ollama",
};

/** The preset as the settings show it: "OpenAI", or "OpenAI (own server)" for `custom`. */
export function presetLabel(kind: ProviderKind, preset: Preset): string {
  return preset === "custom" ? `${LABELS[kind]} (own server)` : LABELS[preset];
}
