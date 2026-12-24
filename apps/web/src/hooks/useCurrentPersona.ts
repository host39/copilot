import { useQuery } from "@tanstack/react-query";
import { fetchChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { firstAssistant } from "@web/components/Persona/roles";
import { usePersonas } from "@web/hooks/usePersonas";
import path from "@web/routes/path";
import { matchPath } from "react-router-dom";

/** Whom the page at `pathname` is about: the assistant or agent it names, or its thread's. */
export function useCurrentPersona(pathname: string): string | null {
  const first = firstAssistant(usePersonas().data ?? []);
  const chatId = matchPath(path.chat, pathname)?.params.chatId ?? "";
  const chat = useQuery({
    queryKey: keys.chat(chatId),
    queryFn: ({ signal }) => fetchChat(chatId, signal),
    enabled: chatId !== "",
  });
  const named = matchPath(`${path.persona}/*`, pathname)?.params.personaId;
  if (pathname === path.home) return first?.id ?? null;
  return named ?? chat.data?.personaId ?? null;
}
