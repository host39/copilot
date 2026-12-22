import type { ProjectResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { accessKey, fetchAccess } from "@web/api/routes/access";
import AccessForm, { ACCESS_LABELS } from "@web/components/Access/AccessForm";
import { ProjectTile } from "@web/components/Project/ProjectTile";
import { plural } from "@web/routes/settings/format";

/** Which other chats the project's chats may read; a chat can choose for itself. */
export default function ProjectAccess({ project }: { project: ProjectResponse }) {
  const owner = { projectId: project.id };
  const access = useQuery({
    queryKey: accessKey(owner),
    queryFn: ({ signal }) => fetchAccess(owner, signal),
  });
  const data = access.data;
  return (
    <ProjectTile
      title="Access to Other Chats"
      form={(close) => <AccessForm owner={owner} inProject onDone={close} />}
    >
      <p className="text-muted">
        {data === undefined
          ? access.isError
            ? "Not known right now."
            : "Loading..."
          : data.mode === "selected"
            ? plural(data.chatIds.length, "Selected Chat")
            : ACCESS_LABELS[data.mode]}
      </p>
    </ProjectTile>
  );
}
