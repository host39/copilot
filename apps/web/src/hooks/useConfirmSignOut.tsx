import { useQueryClient } from "@tanstack/react-query";
import { useSignOut } from "@web/auth/session";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { encryptionQuery } from "@web/hooks/useEncryption";
import { type ReactNode, useState } from "react";

/**
 * Signing out deletes what this device keeps of an encrypted account, so it asks first while the
 * server does not have everything yet.
 */
export function useConfirmSignOut(): { signOut: () => void; dialog: ReactNode } {
  const client = useQueryClient();
  const leave = useSignOut();
  const [unsent, setUnsent] = useState(0);
  const [busy, setBusy] = useState(false);

  const signOut = async () => {
    const now = await client
      .fetchQuery({ ...encryptionQuery, staleTime: 0 })
      .catch(() => undefined);
    if (now?.unsent) setUnsent(now.unsent);
    else await leave();
  };
  const dialog = unsent > 0 && (
    <ConfirmDialog
      open
      title="Sign Out and Lose Changes?"
      confirm="Sign Out"
      busy={busy}
      onConfirm={() => {
        setBusy(true);
        void leave();
      }}
      onCancel={() => setUnsent(0)}
    >
      <p>
        {`The server does not have everything from this device yet (${unsent.toLocaleString()} left to send). What is missing is lost when you sign out.`}
      </p>
    </ConfirmDialog>
  );
  return { signOut: () => void signOut(), dialog };
}
