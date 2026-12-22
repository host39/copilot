import type { ProjectResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchMemories } from "@web/api/routes/memories";
import { Badge } from "@web/components/Badge/Badge";
import { FormAlert } from "@web/components/Form/FormAlert";
import MemoryForm from "@web/components/Memory/MemoryForm";
import { filterMemories, memorySource } from "@web/components/Memory/memories";
import { ProjectTile, TileLines } from "@web/components/Project/ProjectTile";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** The project's own memories; Settings, Memory changes them. */
export default function ProjectMemories({ project }: { project: ProjectResponse }) {
  const query = { projectId: project.id };
  const memories = useQuery({
    queryKey: keys.memoryList(query),
    queryFn: ({ signal }) => fetchMemories(query, signal),
  });
  const list = filterMemories(memories.data ?? [], { text: "", level: project.id, source: "any" });
  return (
    <ProjectTile
      title="Project Memories"
      action="Add"
      dialog="Add Memory"
      form={(close) => <MemoryForm projectId={project.id} onDone={close} />}
    >
      <FormAlert>{memories.error ? describeError(memories.error).message : null}</FormAlert>
      <TileLines
        empty={memories.isPending ? "Loading..." : "Facts only this project's chats know."}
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
          to={`${path.memory}?${new URLSearchParams({ project: project.id })}`}
          className="text-link mt-1.5 inline-block"
        >
          Manage Memories
        </Link>
      ) : null}
    </ProjectTile>
  );
}
