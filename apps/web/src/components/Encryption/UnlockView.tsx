import type { AppEncryption, UnlockWayKind } from "@copilot/contracts";
import { useMutation } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { unlock } from "@web/api/routes/encryption";
import { type ExportKeys, takeExportKeys } from "@web/auth/export-keys";
import { useUser } from "@web/auth/session";
import { AuthCard } from "@web/components/Auth/AuthCard";
import { SubmitButton } from "@web/components/Auth/SubmitButton";
import { secretFor, unlockSignedIn, WAY_LABELS } from "@web/components/Encryption/ways";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextField } from "@web/components/Form/TextField";
import { DefaultLoading } from "@web/components/Suspense/DefaultLoading";
import { useRefreshEncryption } from "@web/hooks/useEncryption";
import { type ReactNode, useEffect, useRef, useState } from "react";

/** Asks for the key of an encrypted account, which this device does not have yet. */
export function UnlockView({
  encryption,
  children,
}: {
  encryption: AppEncryption;
  /** Other ways on, below the form. */
  children: ReactNode;
}) {
  const { username } = useUser();
  const refresh = useRefreshEncryption();
  const kinds = encryption.ways.filter((way) => !way.stale).map((way) => way.kind);
  const [chosen, setChosen] = useState<UnlockWayKind>();
  const kind = chosen ?? kinds[0] ?? "recovery_key";
  const open = useMutation({
    mutationFn: async (entered: string) => unlock(kind, await secretFor(kind, username, entered)),
    onSuccess: refresh,
  });

  // The password that signed in just now may be all it takes.
  const signedIn = useMutation({
    mutationFn: (keys: ExportKeys) => unlockSignedIn(keys),
    onSettled: refresh,
  });
  const tried = useRef(false);
  const { mutate } = signedIn;
  const byPassword = encryption.ways.some((way) => way.kind === "password");
  useEffect(() => {
    if (tried.current) return;
    tried.current = true;
    const keys = takeExportKeys();
    if (keys && byPassword) mutate(keys);
  }, [mutate, byPassword]);
  if (signedIn.isPending) return <DefaultLoading />;

  return (
    <AuthCard
      title="Unlock Your Account"
      description="Your account is encrypted. This device needs its key."
    >
      <form
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          const entered = String(new FormData(event.currentTarget).get("secret") ?? "");
          if (entered.trim()) open.mutate(entered);
        }}
      >
        <FormAlert>{open.error ? describeError(open.error).message : null}</FormAlert>
        {kinds.length > 1 ? (
          <Select
            label="Unlock With"
            value={kind}
            onChange={(event) => {
              setChosen(kinds.find((known) => known === event.target.value));
              open.reset();
            }}
          >
            {kinds.map((known) => (
              <option key={known} value={known}>
                {WAY_LABELS[known]}
              </option>
            ))}
          </Select>
        ) : null}
        <TextField
          key={kind}
          label={WAY_LABELS[kind]}
          name="secret"
          type={kind === "recovery_key" ? "text" : "password"}
          autoComplete={kind === "password" ? "current-password" : "off"}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          required
        />
        <SubmitButton busy={open.isPending} wait={0}>
          Unlock
        </SubmitButton>
      </form>
      <div className="mt-2">{children}</div>
    </AuthCard>
  );
}
