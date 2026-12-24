import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchPersona } from "@web/api/routes/personas";
import { StartChat } from "@web/components/Chat/StartChat";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { QueryState } from "@web/components/Settings/QueryState";
import path, { link } from "@web/routes/path";
import { personaLabel } from "@web/routes/persona/forms";
import { LuArrowLeft } from "react-icons/lu";
import { Link, useParams } from "react-router-dom";

/** New Thread: the first message starts it, so empty threads never exist. */
export default function NewThreadPage() {
  const { personaId = "" } = useParams();
  const persona = useQuery({
    queryKey: keys.persona(personaId),
    queryFn: ({ signal }) => fetchPersona(personaId, signal),
  });
  return (
    <section className="flex h-full flex-col">
      <PageTitle page="New Thread" />
      <QueryState query={persona} back={{ to: path.home, label: "Your Assistant" }}>
        {persona.data ? (
          <>
            <div className="flex flex-1 flex-col items-center justify-end gap-2 p-4 pb-8 text-center sm:max-h-[40%]">
              <h1 className="text-2xl font-semibold">New Thread</h1>
              <p className="max-w-md text-sm text-muted">
                {`Only what you write here is talked about. ${persona.data.name} still knows its memories and notes.`}
              </p>
              <Link to={link.persona(personaId)} className="text-link flex items-center gap-1.5">
                <LuArrowLeft aria-hidden />
                {personaLabel(persona.data)}
              </Link>
            </div>
            <div className="chat-column pb-[max(0.5rem,env(safe-area-inset-bottom))]">
              <StartChat
                key={personaId}
                persona={persona.data}
                placeholder={`Message ${persona.data.name}`}
              />
            </div>
          </>
        ) : null}
      </QueryState>
    </section>
  );
}
