import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchPersonas } from "@web/api/routes/personas";

/** The user's assistants and agents, most recently updated first. */
export function usePersonas(enabled = true) {
  return useQuery({
    queryKey: keys.personaList,
    queryFn: ({ signal }) => fetchPersonas(signal),
    enabled,
  });
}
