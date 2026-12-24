import type { PersonaResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { accessKey, fetchAccess } from "@web/api/routes/access";
import AccessForm, { ACCESS_LABELS } from "@web/components/Access/AccessForm";
import { PersonaTile } from "@web/components/Persona/PersonaTile";
import { plural } from "@web/routes/settings/format";

/** Which other chats an assistant's or agent's chats may read; a chat can choose for itself. */
export default function PersonaAccess({ persona }: { persona: PersonaResponse }) {
  const owner = { personaId: persona.id };
  const access = useQuery({
    queryKey: accessKey(owner),
    queryFn: ({ signal }) => fetchAccess(owner, signal),
  });
  const data = access.data;
  return (
    <PersonaTile
      title="Access to Other Threads"
      form={(close) => <AccessForm owner={owner} onDone={close} />}
    >
      <p className="text-muted">
        {data === undefined
          ? access.isError
            ? "Not known right now."
            : "Loading..."
          : data.mode === "selected"
            ? plural(data.chatIds.length, "Selected Thread")
            : ACCESS_LABELS[data.mode]}
      </p>
    </PersonaTile>
  );
}
