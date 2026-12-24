import type { ProjectResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSpecialists } from "@web/api/routes/specialists";
import { useFeatures } from "@web/hooks/useFeatures";

/** The projects with a role: the user's assistants, agents, and experts. */
export function useRoles() {
  const { specialists } = useFeatures();
  return useQuery({
    queryKey: keys.specialists,
    queryFn: ({ signal }) => fetchSpecialists(signal),
    enabled: specialists,
  });
}

/** The user's assistants, which are projects with that role, apart from the other projects. */
export function useAssistants(all: ProjectResponse[]): {
  assistants: ProjectResponse[];
  projects: ProjectResponse[];
} {
  const roles = useRoles().data ?? [];
  const named = new Set(
    roles.filter((role) => role.tier === "assistant").map((role) => role.projectId)
  );
  return {
    assistants: all.filter((item) => named.has(item.id)),
    projects: all.filter((item) => !named.has(item.id)),
  };
}
