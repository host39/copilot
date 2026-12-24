// How other screens open the new chat screen with an assistant or agent in its draft.

/** The search parameter that chooses who answers the new chat (the sidebar's `+`). */
export const PERSONA_PARAM = "persona";

/** The new chat screen with `personaId` (`/?persona=<id>`). */
export function newChatLink(personaId: string): string {
  return `/?${new URLSearchParams({ [PERSONA_PARAM]: personaId })}`;
}
