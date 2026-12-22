import type { AppEncryption, AppEncryptionState } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { takeExportKeys } from "@web/api/routes/auth";
import { believeOff, RELEASES, stayOn, takeOver, turnOff } from "@web/api/routes/encryption";
import { useSignOut } from "@web/auth/session";
import { AuthCard } from "@web/components/Auth/AuthCard";
import Button from "@web/components/Button/Button";
import { UnlockView } from "@web/components/Encryption/UnlockView";
import { ErrorView } from "@web/components/Error/ErrorView";
import { FormAlert } from "@web/components/Form/FormAlert";
import { DefaultLoading } from "@web/components/Suspense/DefaultLoading";
import { isNative } from "@web/config";
import { useEncryption, useRefreshEncryption } from "@web/hooks/useEncryption";
import { Fragment, type ReactNode, useEffect, useRef } from "react";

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
  if (!isNative()) return <InTheApps />;
  if (state === "locked") {
    return (
      <UnlockView encryption={encryption.data}>
        <SignOutButton />
      </UnlockView>
    );
  }
  if (state === "unproven") return <Unproven />;
  return <Moving encryption={encryption.data} />;
}

function SignOutButton() {
  const signOut = useSignOut();
  return (
    <Button variant="secondary" className="w-full" onClick={() => void signOut()}>
      Sign Out
    </Button>
  );
}

/** The web app has no key and must not get one: whoever runs the server also serves this page. */
function InTheApps() {
  return (
    <AuthCard
      title="Your Account Is Encrypted"
      description="Only your own devices can read it, so it does not open on the web. Use Copilot for Linux or Android, connect it to this server, and sign in there."
    >
      <div className="flex flex-col gap-2">
        <a href={RELEASES} target="_blank" rel="noreferrer" className="button-link min-h-9">
          Get the Apps
        </a>
        <SignOutButton />
      </div>
    </AuthCard>
  );
}

function Unproven() {
  const refresh = useRefreshEncryption();
  const accept = useMutation({ mutationFn: believeOff, onSuccess: refresh });
  return (
    <AuthCard
      title="Encryption Seems to Be Off"
      server={false}
      description="Your account was encrypted. The server now says that it is not, and cannot prove that you turned encryption off. Go on only if you did so on another device. From then on, the server can read what you write."
    >
      <div className="flex flex-col gap-2">
        <FormAlert>{accept.error ? describeError(accept.error).message : null}</FormAlert>
        <Button variant="danger" busy={accept.isPending} onClick={() => accept.mutate()}>
          I Turned It Off
        </Button>
        <SignOutButton />
      </div>
    </AuthCard>
  );
}

const MOVING = {
  loading: {
    title: "Loading Your Account",
    text: "This device fetches your chats and everything else once, and decrypts them.",
  },
  turning_on: {
    title: "Encrypting Your Account",
    text: "This device encrypts everything you have. You can close the app: it goes on at the next start.",
  },
  turning_off: {
    title: "Turning Encryption Off",
    text: "This device gives everything back to the server. You can close the app: it goes on at the next start.",
  },
} as const;

function Moving({ encryption }: { encryption: AppEncryption }) {
  const state = encryption.state as keyof typeof MOVING;
  const { title, text } = MOVING[state];
  const refresh = useRefreshEncryption();
  const change = useMutation({
    mutationFn: (run: () => Promise<void>) => run(),
    onSuccess: refresh,
  });
  const { elsewhere, unsent, problem } = encryption;
  return (
    <AuthCard
      title={title}
      server={false}
      description={
        elsewhere
          ? "Another device is doing this. If that device is gone, go on from here. Nothing is lost."
          : text
      }
    >
      <div className="flex flex-col gap-2">
        <FormAlert>{change.error ? describeError(change.error).message : problem}</FormAlert>
        {unsent > 0 ? (
          <p role="status" className="text-sm text-muted">
            {`${unsent.toLocaleString()} left to send`}
          </p>
        ) : null}
        {elsewhere ? (
          <Button disabled={change.isPending} onClick={() => change.mutate(takeOver)}>
            Go On From Here
          </Button>
        ) : null}
        {state === "loading" ? (
          <SignOutButton />
        ) : (
          <Button
            variant="secondary"
            disabled={change.isPending}
            onClick={() => change.mutate(state === "turning_on" ? turnOff : stayOn)}
          >
            {state === "turning_on" ? "Cancel" : "Stay Encrypted"}
          </Button>
        )}
      </div>
    </AuthCard>
  );
}
