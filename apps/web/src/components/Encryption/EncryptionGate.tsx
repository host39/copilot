import type { AppEncryptionState } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { takeExportKeys } from "@web/auth/export-keys";
import { SignOutButton } from "@web/components/Auth/SignOutButton";
import { ErrorView } from "@web/components/Error/ErrorView";
import { DefaultLoading } from "@web/components/Suspense/DefaultLoading";
import { useEncryption } from "@web/hooks/useEncryption";
import { Fragment, lazy, type ReactNode, Suspense, useEffect, useRef } from "react";

const ClosedView = lazy(() => import("@web/components/Encryption/ClosedView"));

function isOpen(state: AppEncryptionState | undefined): boolean {
  return state === "on" || state === "off";
}

/**
 * Shows the signed-in app only while the account can be read here. Turning encryption on or off
 * moves the account between the server and this device, so everything is then asked anew.
 */
export function EncryptionGate({ children }: { children: ReactNode }) {
  const client = useQueryClient();
  const encryption = useEncryption();
  const state = encryption.data?.state;
  const last = useRef<AppEncryptionState>(undefined);

  useEffect(() => {
    if (!isOpen(state)) return;
    // Only an account that is locked needs them.
    takeExportKeys();
    if (last.current && last.current !== state) {
      void client.resetQueries({
        predicate: ({ queryKey }) => queryKey[0] !== "encryption" && queryKey[0] !== "auth",
      });
    }
    last.current = state;
  }, [client, state]);

  if (!encryption.data) {
    if (!encryption.isError) return <DefaultLoading />;
    return (
      <ErrorView
        title="Your Account Did Not Open"
        description={describeError(encryption.error).message}
        details={<SignOutButton />}
        onRetry={() => void encryption.refetch()}
      />
    );
  }
  if (isOpen(state)) return <Fragment key={state}>{children}</Fragment>;
  return (
    <Suspense fallback={<DefaultLoading />}>
      <ClosedView encryption={encryption.data} />
    </Suspense>
  );
}
