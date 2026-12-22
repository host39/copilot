import type { UpdateSettingsRequest } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSettings, updateSettings } from "@web/api/routes/settings";
import { useFeatures } from "@web/hooks/useFeatures";

/** The user's own settings with their loading state, for the pages that change them. */
export function useSettingsQuery() {
  return useQuery({
    queryKey: keys.settings,
    queryFn: ({ signal }) => fetchSettings(signal),
  });
}

/** Whether the server reads documents and the user has theirs read. */
export function useReadsDocuments(): boolean {
  const { rag } = useFeatures();
  const settings = useQuery({
    queryKey: keys.settings,
    queryFn: ({ signal }) => fetchSettings(signal),
    enabled: rag,
  });
  return rag && settings.data?.documents === true;
}

/** Changes the user's switches; what the server saved replaces the cached settings. */
export function useSwitches() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateSettingsRequest) => updateSettings(body),
    onSuccess: (saved) => client.setQueryData(keys.settings, saved),
  });
}
