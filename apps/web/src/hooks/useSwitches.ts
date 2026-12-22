import type { UpdateSettingsRequest } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSettings, updateSettings } from "@web/api/routes/settings";

/** The user's own settings with their loading state, for the pages that change them. */
export function useSettingsQuery() {
  return useQuery({
    queryKey: keys.settings,
    queryFn: ({ signal }) => fetchSettings(signal),
  });
}

/** Changes the user's switches; what the server saved replaces the cached settings. */
export function useSwitches() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateSettingsRequest) => updateSettings(body),
    onSuccess: (saved) => client.setQueryData(keys.settings, saved),
  });
}
