import type { PersonaResponse } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { updatePersona } from "@web/api/routes/personas";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { PersonaTile } from "@web/components/Persona/PersonaTile";
import { RoleFields } from "@web/components/Persona/RoleFields";
import { agentsOf, roleLabel, roleOf, roleSchema } from "@web/components/Persona/roles";
import { usePersonas } from "@web/hooks/usePersonas";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { useState } from "react";
import { Link } from "react-router-dom";

function RoleForm({ persona, onDone }: { persona: PersonaResponse; onDone: () => void }) {
  const client = useQueryClient();
  const [value, setValue] = useState(() => roleOf(persona));
  const [typed, setTyped] = useState(false);
  const form = useSubmit(
    roleSchema,
    (body) => updatePersona(persona.id, body),
    () => {
      void client.invalidateQueries({ queryKey: keys.personas });
      onDone();
    }
  );
  useModalBusy(form.busy);
  useModalDirty(typed && !form.busy);
  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.submit(value);
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <RoleFields
        choosesKind
        value={value}
        onChange={(next) => {
          setTyped(true);
          setValue(next);
        }}
        errors={form.errors}
        personaId={persona.id}
      />
      <div className="flex justify-end">
        <Button type="submit" busy={form.busy}>
          Save
        </Button>
      </div>
    </form>
  );
}

/** Whether it is an assistant or an agent, what it is for, and an assistant's own agents. */
export default function PersonaRole({ persona }: { persona: PersonaResponse }) {
  const all = usePersonas().data ?? [];
  const agents = agentsOf(all, persona.id);
  return (
    <PersonaTile title="Role" form={(close) => <RoleForm persona={persona} onDone={close} />}>
      <div className="space-y-2">
        <Badge tone="accent">{roleLabel(persona, all)}</Badge>
        {persona.privileged ? (
          <p>It may ask your other assistants and agents.</p>
        ) : persona.purpose ? (
          <p className="break-words">{persona.purpose}</p>
        ) : (
          <p className="text-muted">No purpose yet. An assistant picks who to ask by it.</p>
        )}
        {agents.length > 0 ? (
          <p className="break-words text-muted">
            {"Its Agents "}
            {agents.map((agent, index) => (
              <span key={agent.id}>
                {index > 0 ? ", " : ""}
                <Link to={link.persona(agent.id)} className="text-link">
                  {agent.name}
                </Link>
              </span>
            ))}
          </p>
        ) : null}
      </div>
    </PersonaTile>
  );
}
