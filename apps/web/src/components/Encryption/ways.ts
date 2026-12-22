import type { UnlockWayKind } from "@copilot/contracts";
import { addWay, unlock } from "@web/api/routes/encryption";
import { exportKey } from "@web/api/routes/password";
import type { ExportKeys } from "@web/auth/export-keys";

export const WAY_LABELS: Record<UnlockWayKind, string> = {
  password: "Sign-In Password",
  passphrase: "Passphrase",
  recovery_key: "Recovery Key",
};

/** What the app gets for what the person entered: never the password of the sign-in. */
export function secretFor(kind: UnlockWayKind, username: string, entered: string): Promise<string> {
  if (kind === "password") return exportKey({ username, password: entered });
  return Promise.resolve(entered);
}

/** Unlocks with the password that signed in just now, also after the server renewed its setup. */
export async function unlockSignedIn(keys: ExportKeys): Promise<void> {
  await unlock("password", keys.current);
  if (keys.next) await addWay("password", keys.next);
}

/** Whether somebody wrote `key` down: they enter its last characters. */
export function knowsKey(key: string, entered: string): boolean {
  const plain = (text: string) => text.replace(/[^0-9a-z]/gi, "").toUpperCase();
  const end = plain(entered);
  return end.length >= 4 && plain(key).endsWith(end);
}
