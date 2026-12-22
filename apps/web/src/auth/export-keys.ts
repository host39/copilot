/**
 * What the password of the last sign-in gives beside the session, for unlocking an encrypted
 * account: it follows from the password, never goes to the server, and is forgotten with the page.
 * `next` belongs to the server's new setup.
 */
export type ExportKeys = { current: string; next?: string };

let kept: ExportKeys | undefined;

/** Hands the keys of the last sign-in over, once. */
export function takeExportKeys(): ExportKeys | undefined {
  const taken = kept;
  kept = undefined;
  return taken;
}

export function keepExportKeys(keys: ExportKeys): void {
  kept = keys;
}
