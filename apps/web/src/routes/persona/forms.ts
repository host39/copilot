// The forms of assistants and agents: create, name and icon, and the side panel's settings. Each mirrors core's
// rules (`Persona`), so most mistakes show before sending, and sends only what changed.

import type {
  BuiltinTool,
  PersonaResponse,
  ReasoningLevel,
  UpdatePersonaRequest,
} from "@copilot/contracts";
import { roleSchema } from "@web/components/Persona/roles";
import { z } from "zod";

/** Core's `NAME_MAX_CHARS`. */
export const NAME_MAX_CHARS = 100;
/** Core's `ICON_MAX_CHARS`: one emoji, ZWJ sequences included. */
const ICON_MAX_CHARS = 10;

const name = z
  .string()
  .trim()
  .min(1, "Name is required.")
  .refine((value) => !/\p{Cc}/u.test(value), "Name must be a single line.")
  .refine(
    (value) => [...value].length <= NAME_MAX_CHARS,
    `Name must be at most ${NAME_MAX_CHARS} characters.`
  );

/**
 * Whether `value` is empty or one emoji, by core's test: a short run of characters without
 * whitespace or control characters and with at least one non-ASCII character.
 */
export function isIcon(value: string): boolean {
  const icon = value.trim();
  if (icon === "") return true;
  return (
    [...icon].length <= ICON_MAX_CHARS &&
    !/[\s\p{Cc}]/u.test(icon) &&
    // biome-ignore lint/suspicious/noControlCharactersInRegex: the ASCII range is the point
    /[^\u0000-\u007f]/.test(icon)
  );
}

const icon = z.string().trim().refine(isIcon, "Choose one emoji as the icon.");

/** New Assistant and New Agent; an empty model is the usual default. */
export const newPersonaSchema = z
  .object({ name, icon, instructions: z.string().trim(), defaultModelId: z.string() })
  .transform(({ defaultModelId, ...persona }) => ({
    ...persona,
    ...(defaultModelId ? { defaultModelId } : {}),
  }))
  .and(
    roleSchema.transform(({ parentId, ...role }) => ({
      ...role,
      ...(parentId ? { parentId } : {}),
    }))
  );

/** The rename form: only the fields that changed. */
export function identitySchema(persona: PersonaResponse) {
  return z.object({ name, icon }).transform((input) => {
    const body: UpdatePersonaRequest = {};
    if (input.name !== persona.name) body.name = input.name;
    if (input.icon !== persona.icon) body.icon = input.icon;
    return body;
  });
}

/** The instructions form; core trims them. */
export function instructionsBody(persona: PersonaResponse, text: string): UpdatePersonaRequest {
  const instructions = text.trim();
  return instructions === persona.instructions ? {} : { instructions };
}

/** The default model and reasoning; `null` clears either. */
export function modelBody(
  persona: PersonaResponse,
  modelId: string | null,
  reasoning: ReasoningLevel | null
): UpdatePersonaRequest {
  const body: UpdatePersonaRequest = {};
  if (modelId !== persona.defaultModelId) body.defaultModelId = modelId;
  if (reasoning !== persona.reasoning) body.reasoning = reasoning;
  return body;
}

function same(left: readonly string[], right: readonly string[]): boolean {
  return left.length === right.length && left.every((value) => right.includes(value));
}

/** The tool servers and built-in tools every chat of the persona uses. */
export function toolsBody(
  persona: PersonaResponse,
  serverIds: string[],
  builtin: BuiltinTool[]
): UpdatePersonaRequest {
  const body: UpdatePersonaRequest = {};
  if (!same(serverIds, persona.toolServerIds)) body.toolServerIds = serverIds;
  if (!same(builtin, persona.builtinTools)) body.builtinTools = builtin;
  return body;
}

/** The page heading: the icon, then the name. */
export function personaLabel(persona: Pick<PersonaResponse, "icon" | "name">): string {
  return persona.icon ? `${persona.icon} ${persona.name}` : persona.name;
}
