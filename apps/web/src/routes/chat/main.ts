// The main thread of an assistant: it has no settings of its own, so its screen shows the
// assistant's and changes those.

import type {
  ChatResponse,
  ModelResponse,
  PersonaResponse,
  UpdateChatRequest,
  UpdatePersonaRequest,
} from "@copilot/contracts";
import { startModel } from "@web/components/ModelPicker/models";

/** Whether `chat` is the main thread of its assistant, whose id it then has. */
export function isMain(chat: Pick<ChatResponse, "id" | "personaId">): boolean {
  return chat.id === chat.personaId;
}

/** The main thread as it answers: with the assistant's model, reasoning, and tools. */
export function mainView(
  chat: ChatResponse,
  persona: Pick<PersonaResponse, "defaultModelId" | "reasoning"> | undefined,
  models: ModelResponse[] | undefined
): ChatResponse {
  return {
    ...chat,
    modelId: persona?.defaultModelId ?? startModel(models ?? [])?.id ?? null,
    reasoning: persona?.reasoning ?? null,
  };
}

/** What a change of the main thread's settings changes on its assistant. */
export function mainChange(
  persona: Pick<PersonaResponse, "toolServerIds">,
  body: UpdateChatRequest
): UpdatePersonaRequest {
  const change: UpdatePersonaRequest = {};
  if (body.modelId !== undefined) change.defaultModelId = body.modelId;
  if (body.reasoning !== undefined) change.reasoning = body.reasoning;
  if (body.builtinTools) change.builtinTools = body.builtinTools;
  if (body.toolOverrides && body.toolOverrides.length > 0) {
    const servers = new Set(persona.toolServerIds);
    for (const { serverId, enabled } of body.toolOverrides) {
      if (enabled) servers.add(serverId);
      else servers.delete(serverId);
    }
    change.toolServerIds = [...servers];
  }
  return change;
}
