import { firstAssistant } from "@web/components/Persona/roles";
import { QueryState } from "@web/components/Settings/QueryState";
import { usePersonas } from "@web/hooks/usePersonas";
import { ChatView } from "@web/routes/chat/page";

/** The default screen: the first assistant's main thread. */
export default function HomePage() {
  const personas = usePersonas();
  const first = firstAssistant(personas.data ?? []);
  if (first) return <ChatView key={first.id} chatId={first.id} main />;
  return (
    <section className="screen">
      <QueryState query={personas}>{null}</QueryState>
    </section>
  );
}
