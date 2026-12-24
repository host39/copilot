import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchPersona } from "@web/api/routes/personas";
import { QueryState } from "@web/components/Settings/QueryState";
import { ChatView } from "@web/routes/chat/page";
import path from "@web/routes/path";
import { PersonaDetails } from "@web/routes/persona/details";
import { useParams } from "react-router-dom";

function Assistant({ id }: { id: string }) {
  const persona = useQuery({
    queryKey: keys.persona(id),
    queryFn: ({ signal }) => fetchPersona(id, signal),
  });
  if (persona.data?.privileged) return <ChatView chatId={id} main />;
  if (persona.data) return <PersonaDetails id={id} />;
  return (
    <section className="screen">
      <QueryState query={persona} back={{ to: path.home, label: "Your Assistant" }}>
        {null}
      </QueryState>
    </section>
  );
}

/**
 * `/assistants/:personaId`: an assistant with privileges opens on its main thread, and everyone
 * else, having none, on the list of threads.
 */
export default function AssistantPage() {
  const { personaId = "" } = useParams();
  return <Assistant key={personaId} id={personaId} />;
}
