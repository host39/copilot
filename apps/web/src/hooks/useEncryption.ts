import type { AppEncryption } from "@copilot/contracts";
import { queryOptions, useQuery, useQueryClient } from "@tanstack/react-query";
import { fetchEncryption } from "@web/api/routes/encryption";
import { keys } from "@web/api/routes/keys";
import { isAdmin, useUser } from "@web/auth/session";
import { isNative } from "@web/config";
import { useCallback } from "react";

const MOVING_MS = 1_500;
/** Another device may have changed the encryption. */
const WATCH_MS = 30_000;

/** Whether a device is busy with the encryption, so the state changes by itself. */
export function isMoving(encryption: AppEncryption): boolean {
  return ["loading", "turning_on", "turning_off"].includes(encryption.state);
}

export const encryptionQuery = queryOptions({
  queryKey: keys.encryption,
  queryFn: ({ signal }) => fetchEncryption(signal),
  refetchInterval: ({ state }) => {
    if (!isNative() || !state.data) return false;
    return isMoving(state.data) ? MOVING_MS : WATCH_MS;
  },
});

export function useEncryption() {
  return useQuery(encryptionQuery);
}

/** Whether the account is encrypted, and so runs on this device. */
export function useEncrypted(): boolean {
  return useEncryption().data?.state === "on";
}

/**
 * Whether the person administers what answers the app. An encrypted account has only itself on
 * its device, also an administrator's: nothing to share, and none of the operator's connections.
 */
export function useManages(): boolean {
  const admin = isAdmin(useUser());
  return !useEncrypted() && admin;
}

/** Asks how the encryption stands again. */
export function useRefreshEncryption(): () => Promise<void> {
  const client = useQueryClient();
  return useCallback(() => client.invalidateQueries({ queryKey: keys.encryption }), [client]);
}
