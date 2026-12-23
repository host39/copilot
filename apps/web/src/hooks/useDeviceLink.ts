import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { log } from "@web/logging";
import { useEffect } from "react";

/**
 * Lets the server use this device's tool servers, its programs and plugins, while the signed-in
 * shell is mounted. The link's code loads on demand.
 */
export function useDeviceLink(): void {
  const client = useQueryClient();
  useEffect(() => {
    const controller = new AbortController();
    const refresh = () => void client.invalidateQueries({ queryKey: keys.toolServers });
    import("@web/devices/link")
      .then(({ runDeviceLink }) => runDeviceLink(controller.signal, refresh))
      .catch((error: unknown) => {
        log("error", "web.devices.link.failed", { reason: String(error) });
      });
    return () => controller.abort();
  }, [client]);
}
