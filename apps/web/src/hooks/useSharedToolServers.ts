import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSharedToolServers } from "@web/api/routes/sharing";
import { isAdmin, useSession } from "@web/auth/session";
import { useEncrypted } from "@web/hooks/useEncryption";

/**
 * The tool servers shared with the caller, for the menus that pick servers. Administrators see
 * every shared server in their own list already, so only regular users ask. An encrypted account
 * cannot use them.
 */
export function useSharedToolServers() {
  const session = useSession();
  const encrypted = useEncrypted();
  return useQuery({
    queryKey: keys.sharedToolServers,
    queryFn: ({ signal }) => fetchSharedToolServers(signal),
    enabled: session.status === "signed-in" && !isAdmin(session.user) && !encrypted,
  });
}
