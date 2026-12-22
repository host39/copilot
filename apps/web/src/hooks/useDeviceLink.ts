import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { canRunPrograms } from "@web/devices/programs";
import { log } from "@web/logging";
import { useEffect } from "react";

/**
 * Lets the server use this computer's tool servers while the signed-in shell is mounted (the Linux
 * app only; the link's code loads on demand there).
 */
export function useDeviceLink(): void {
  const client = useQueryClient();
  useEffect(() => {
    if (!canRunPrograms()) return;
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
