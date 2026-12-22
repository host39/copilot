import type { UnlockWayKind } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { addWay, newRecoveryKey, replaceKey, turnOn } from "@web/api/routes/encryption";
import { useUser } from "@web/auth/session";
import { copyText } from "@web/clipboard";
import Button from "@web/components/Button/Button";
import { useModalBusy } from "@web/components/Dialog/Modal";
import { knowsKey, secretFor } from "@web/components/Encryption/ways";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { type ReactNode, useState } from "react";
import { LuCheck, LuCopy } from "react-icons/lu";

/** What changes for the person when they encrypt the account. */
export function Costs() {
  return (
    <ul className="list-disc space-y-1 pl-5">
      <li>Your account no longer opens on the web, only in the apps for Linux and Android.</li>
      <li>
        You bring your own AI connections. The AI provider still reads what you send it, as it does
        now.
      </li>
      <li>
        Tool servers that an administrator shares, and programs on the server, no longer work for
        you.
      </li>
      <li>Schedules run only while the app is open on one of your devices.</li>
      <li className="font-medium">
        If you lose every way to unlock your account, everything in it is gone. Nobody can bring it
        back.
      </li>
    </ul>
  );
}

type FormProps = { onDone: (message?: string) => void };

/** A new recovery key, which only counts once the person has it somewhere else. */
function useRecoveryKey(): { key?: string; known: boolean; fields: ReactNode } {
  const made = useQuery({
    queryKey: ["new-recovery-key"],
    queryFn: newRecoveryKey,
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: 0,
  });
  const [end, setEnd] = useState("");
  const [copied, setCopied] = useState(false);
  const key = made.data;
  const fields = (
    <>
      <FormAlert>{made.error ? describeError(made.error).message : null}</FormAlert>
      <div className="space-y-2">
        <p className="field-label">Recovery Key</p>
        <p className="text-sm text-muted">
          Write this key down and keep it away from your devices. It unlocks your account when
          nothing else does, and it is not shown again.
        </p>
        {key ? (
          <>
            <p className="break-words rounded-md bg-surface px-3 py-2.5 font-mono text-sm select-all">
              {key}
            </p>
            <Button variant="secondary" onClick={async () => setCopied(await copyText(key))}>
              {copied ? <LuCheck aria-hidden /> : <LuCopy aria-hidden />}
              {copied ? "Copied" : "Copy Key"}
            </Button>
          </>
        ) : null}
      </div>
      <TextField
        label="Last 4 Characters of the Key"
        hint="From what you wrote down."
        autoComplete="off"
        autoCapitalize="characters"
        spellCheck={false}
        value={end}
        onChange={(event) => setEnd(event.target.value)}
      />
    </>
  );
  return { key, known: key !== undefined && knowsKey(key, end), fields };
}

/** Turns encryption on, or encrypts everything again with a new key. */
export function KeyForm({ replacing = false, onDone }: FormProps & { replacing?: boolean }) {
  const { username } = useUser();
  const recovery = useRecoveryKey();
  const [accepted, setAccepted] = useState(false);
  const save = useMutation({
    mutationFn: async ({ password, passphrase }: { password: string; passphrase: string }) => {
      const body = {
        recoveryKey: recovery.key ?? "",
        ...(password ? { exportKey: await secretFor("password", username, password) } : {}),
        ...(passphrase ? { passphrase } : {}),
      };
      await (replacing ? replaceKey(body) : turnOn(body));
    },
    onSuccess: () => onDone(),
  });
  useModalBusy(save.isPending);

  return (
    <form
      noValidate
      className="space-y-5"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        save.mutate({
          password: String(data.get("password") ?? ""),
          passphrase: String(data.get("passphrase") ?? ""),
        });
      }}
    >
      <div className="text-sm">
        {replacing ? (
          <p>
            Your other devices ask for a way to unlock again. The old recovery key and passphrase
            stop working.
          </p>
        ) : (
          <Costs />
        )}
      </div>
      {recovery.fields}
      <TextField
        label="Sign-In Password (Optional)"
        name="password"
        type="password"
        autoComplete="current-password"
        hint="Signing in on a new device then unlocks your account too."
      />
      <TextField
        label="Passphrase (Optional)"
        name="passphrase"
        type="password"
        autoComplete="new-password"
        hint="Another secret, only for unlocking."
      />
      <label className="flex items-start gap-2.5 text-sm">
        <input
          type="checkbox"
          className="mt-0.5 size-4 shrink-0"
          checked={accepted}
          onChange={(event) => setAccepted(event.target.checked)}
        />
        I know that everything is gone if I lose every way to unlock my account.
      </label>
      <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
      <div className="flex justify-end">
        <Button type="submit" busy={save.isPending} disabled={!recovery.known || !accepted}>
          {replacing ? "Replace the Key" : "Turn On Encryption"}
        </Button>
      </div>
    </form>
  );
}

export function RecoveryForm({ onDone }: FormProps) {
  const recovery = useRecoveryKey();
  const save = useMutation({
    mutationFn: () => addWay("recovery_key", recovery.key ?? ""),
    onSuccess: () => onDone("Recovery key replaced."),
  });
  useModalBusy(save.isPending);
  return (
    <form
      noValidate
      className="space-y-5"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <p className="text-sm">The old recovery key stops working.</p>
      {recovery.fields}
      <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
      <div className="flex justify-end">
        <Button type="submit" busy={save.isPending} disabled={!recovery.known}>
          Use This Key
        </Button>
      </div>
    </form>
  );
}

export function SecretForm({
  kind,
  onDone,
}: FormProps & { kind: Exclude<UnlockWayKind, "recovery_key"> }) {
  const { username } = useUser();
  const [entered, setEntered] = useState("");
  const password = kind === "password";
  const save = useMutation({
    mutationFn: async () => addWay(kind, await secretFor(kind, username, entered)),
    onSuccess: () => onDone("Way to unlock saved."),
  });
  useModalBusy(save.isPending);
  return (
    <form
      noValidate
      className="space-y-5"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <TextField
        label={password ? "Sign-In Password" : "New Passphrase"}
        type="password"
        autoComplete={password ? "current-password" : "new-password"}
        value={entered}
        onChange={(event) => setEntered(event.target.value)}
        data-autofocus
      />
      <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
      <div className="flex justify-end">
        <Button type="submit" busy={save.isPending} disabled={entered === ""}>
          Save
        </Button>
      </div>
    </form>
  );
}
