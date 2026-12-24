// How other screens open the new schedule form with a target or a chat to prefill it.

import path from "@web/routes/path";

/** The search parameter that makes the new schedule run for an assistant or agent (its page). */
export const PERSONA_PARAM = "persona";
/** The search parameter that prefills the form from a chat ("Schedule this prompt..."). */
export const CHAT_PARAM = "chat";

/** The new schedule form, for an assistant or agent, or prefilled from a chat. */
export function newScheduleLink(from: { personaId?: string; chatId?: string } = {}): string {
  const params = new URLSearchParams();
  if (from.personaId) params.set(PERSONA_PARAM, from.personaId);
  if (from.chatId) params.set(CHAT_PARAM, from.chatId);
  const query = params.toString();
  return query ? `${path.scheduleNew}?${query}` : path.scheduleNew;
}
