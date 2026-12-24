import type { PersonaResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchMemories } from "@web/api/routes/memories";
import { Badge } from "@web/components/Badge/Badge";
import { FormAlert } from "@web/components/Form/FormAlert";
import MemoryForm from "@web/components/Memory/MemoryForm";
import { filterMemories, memorySource } from "@web/components/Memory/memories";
import { PersonaTile, TileLines } from "@web/components/Persona/PersonaTile";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** The assistant's or agent's own memories; Settings, Memory changes them. */
export default function PersonaMemories({ persona }: { persona: PersonaResponse }) {
  const query = { personaId: persona.id };
  const memories = useQuery({
    queryKey: keys.memoryList(query),
    queryFn: ({ signal }) => fetchMemories(query, signal),
  });
  const list = filterMemories(memories.data ?? [], { text: "", level: persona.id, source: "any" });
  return (
    <PersonaTile
      title="Memories"
      action="Add"
      dialog="Add Memory"
      form={(close) => <MemoryForm personaId={persona.id} onDone={close} />}
    >
      <FormAlert>{memories.error ? describeError(memories.error).message : null}</FormAlert>
      <TileLines
        empty={memories.isPending ? "Loading..." : "Facts only its threads know."}
        items={list.map((memory) => {
          const source = memorySource(memory);
          return {
            key: memory.id,
            name: memory.content,
            mark: <Badge tone={source.tone}>{source.label}</Badge>,
          };
        })}
      />
      {list.length > 0 ? (
        <Link
          to={`${path.memory}?${new URLSearchParams({ persona: persona.id })}`}
          className="text-link mt-1.5 inline-block"
        >
          Manage Memories
        </Link>
      ) : null}
    </PersonaTile>
  );
}
